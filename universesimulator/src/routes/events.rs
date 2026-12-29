//! What the villages live through (ADR 0027), and what people plan for them (ADR 0028).

use axum::{extract::{Path, Query, State}, http::StatusCode, Extension, Json};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use super::reads::federation;
use crate::auth::Caller;
use crate::error::Result;
use crate::events::{self, plan, Event, Family, Text, SOURCES};
use crate::state::AppState;

#[derive(Debug, Deserialize)]
pub struct EventsQuery {
    pub federation: Option<Uuid>,
    pub village: Option<Uuid>,
    pub days: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct Told {
    pub kinds: Vec<KindTold>,
    pub events: Vec<Event>,
}

/// A kind, as told to one person.
#[derive(Debug, Serialize)]
pub struct KindTold {
    pub id: &'static str,
    pub family: Family,
    pub name: Text,
    pub foreseen: bool,
    pub plan: Option<PlanTold>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanTold {
    /// Whether this person may.
    pub allowed: bool,
    /// Seconds.
    pub ahead: i64,
    pub apart: i64,
    pub farthest: i64,
    pub village_hour: Option<f64>,
    pub effect: Text,
}

fn seconds(hours: f64) -> i64 {
    (hours * 3600.0).round() as i64
}

pub async fn list(State(st): State<AppState>, Extension(c): Extension<Caller>, Query(q): Query<EventsQuery>) -> Result<Json<Told>> {
    let fed = federation(&st, q.federation).await?;
    let days = q.days.unwrap_or(7).clamp(1, plan::FARTHEST_DAYS);
    let events = events::tell(&st, &fed, q.village, OffsetDateTime::now_utc().unix_timestamp(), days).await?;
    let kinds = SOURCES
        .iter()
        .map(|s| s.kind())
        .map(|k| KindTold {
            id: k.id,
            family: k.family,
            name: k.name,
            foreseen: k.foreseen,
            plan: k.plan.map(|p| PlanTold {
                allowed: c.has(p.right),
                ahead: seconds(p.ahead_h),
                apart: seconds(p.apart_h),
                farthest: plan::FARTHEST_DAYS * 86_400,
                village_hour: p.village_hour,
                effect: p.effect,
            }),
        })
        .collect();
    Ok(Json(Told { kinds, events }))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewEvent {
    pub village_id: Uuid,
    pub kind: String,
    /// Unix seconds; absent: as soon as it may be.
    pub from: Option<i64>,
}

pub async fn plan(State(st): State<AppState>, Extension(c): Extension<Caller>, Json(body): Json<NewEvent>) -> Result<(StatusCode, Json<Event>)> {
    let village = crate::db::world::get_village(&st.pool, body.village_id).await?.ok_or_else(|| crate::error::AppError::NotFound(format!("village {}", body.village_id)))?;
    let fed = federation(&st, Some(village.federation_id)).await?;
    let now = OffsetDateTime::now_utc().unix_timestamp();
    Ok((StatusCode::CREATED, Json(plan::plan(&st, &fed, &c, village.id, &body.kind, body.from, now).await?)))
}

pub async fn cancel(State(st): State<AppState>, Extension(c): Extension<Caller>, Path(id): Path<Uuid>) -> Result<StatusCode> {
    plan::cancel(&st, &c, id).await?;
    Ok(StatusCode::NO_CONTENT)
}
