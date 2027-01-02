//! What the villages live through (ADR 0027), and what people plan for them (ADR 0028).

use axum::{extract::{Path, Query, State}, http::StatusCode, Extension, Json};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use time::OffsetDateTime;
use uuid::Uuid;

use super::reads::federation;
use crate::auth::Caller;
use crate::db::{scenarios::{self as scenarios_db, Scenario, Step}, world::get_village};
use crate::error::{AppError, Result};
use tracing::info;
use crate::db::{catalog, machines as machines_db};
use crate::events::{self, dust_walls, plan::{self, Wanted}, scenarios, Event, Family, Text, SOURCES};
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
    pub stoppable: bool,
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
                allowed: c.may_narrate(),
                ahead: seconds(p.ahead_h),
                apart: seconds(p.apart_h),
                farthest: plan::FARTHEST_DAYS * 86_400,
                stoppable: p.stoppable,
                village_hour: p.village_hour,
                effect: p.effect,
            }),
        })
        .collect();
    Ok(Json(Told { kinds, events }))
}

async fn plan_in(st: &AppState, by: &Caller, village: Uuid, name: Option<&str>, wanted: &[Wanted]) -> Result<Vec<Event>> {
    let here = get_village(&st.pool, village).await?.ok_or_else(|| AppError::NotFound(format!("village {village}")))?;
    let fed = federation(st, Some(here.federation_id)).await?;
    plan::plan(st, &fed, by, village, name, wanted, OffsetDateTime::now_utc().unix_timestamp()).await
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewEvent {
    pub village_id: Uuid,
    pub kind: String,
    pub from: Option<i64>,
}

pub async fn plan(State(st): State<AppState>, Extension(c): Extension<Caller>, Json(body): Json<NewEvent>) -> Result<(StatusCode, Json<Event>)> {
    let made = plan_in(&st, &c, body.village_id, None, &[Wanted { kind: body.kind, from: body.from }]).await?;
    let event = made.into_iter().next().ok_or_else(|| AppError::BadRequest("nothing to plan".into()))?;
    Ok((StatusCode::CREATED, Json(event)))
}

pub async fn cancel(State(st): State<AppState>, Extension(c): Extension<Caller>, Path(id): Path<Uuid>) -> Result<StatusCode> {
    plan::cancel_event(&st, &c, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewDustWall {
    /// Where it is to pass, in the frame of the body.
    pub position: Position,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Position {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

/// A wall of dust anywhere on the planet of the villages, not only over one of them.
pub async fn call_dust_wall(State(st): State<AppState>, Extension(c): Extension<Caller>, Json(body): Json<NewDustWall>) -> Result<StatusCode> {
    c.require_narration()?;
    let fed = catalog::list_federations(&st.pool).await?.into_iter().next().ok_or_else(|| AppError::NotFound("federation".into()))?;
    let Position { x, y, z } = body.position;
    dust_walls::call(&st, &fed, [x, y, z], OffsetDateTime::now_utc().unix_timestamp()).await?;
    info!(x, y, z, by = %c.label(), "dust wall called");
    Ok(StatusCode::CREATED)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MachinesQuery {
    pub village: Option<Uuid>,
    pub id: Option<Uuid>,
}

pub async fn machines(State(st): State<AppState>, Query(q): Query<MachinesQuery>) -> Result<Json<Value>> {
    Ok(Json(json!({ "machines": machines_db::seen(&st.pool, q.village, q.id).await? })))
}

/// The machine someone chose breaks down, and not one the simulator draws. As any breakdown: one at a
/// time in a village, and the next tick offers its repair.
pub async fn break_down(State(st): State<AppState>, Extension(c): Extension<Caller>, Path(id): Path<Uuid>) -> Result<StatusCode> {
    c.require_narration()?;
    let machine = machines_db::seen(&st.pool, None, Some(id)).await?.pop().ok_or_else(|| AppError::NotFound(format!("machine {id}")))?;
    if machines_db::seen(&st.pool, Some(machine.village_id), None).await?.iter().any(|m| m.broken) {
        return Err(AppError::conflict("EVENT_IMPOSSIBLE", "a machine of this village is broken already"));
    }
    machines_db::break_machine(&st.pool, id).await?;
    info!(machine = %id, by = %c.label(), "machine broken");
    Ok(StatusCode::CREATED)
}

/// Several events under one name.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewRun {
    pub village_id: Uuid,
    pub name: String,
    pub events: Vec<Wanted>,
}

pub async fn play(State(st): State<AppState>, Extension(c): Extension<Caller>, Json(body): Json<NewRun>) -> Result<(StatusCode, Json<Vec<Event>>)> {
    if body.events.is_empty() || body.events.len() > scenarios::MOST_STEPS || body.name.trim().is_empty() {
        return Err(AppError::BadRequest(format!("a name and 1 to {} events", scenarios::MOST_STEPS)));
    }
    Ok((StatusCode::CREATED, Json(plan_in(&st, &c, body.village_id, Some(body.name.trim()), &body.events).await?)))
}

pub async fn stop(State(st): State<AppState>, Extension(c): Extension<Caller>, Path(id): Path<Uuid>) -> Result<StatusCode> {
    plan::cancel_run(&st, &c, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewScenario {
    pub name: String,
    pub steps: Vec<Step>,
}

pub async fn list_scenarios(State(st): State<AppState>) -> Result<Json<Value>> {
    Ok(Json(json!({ "scenarios": scenarios_db::list(&st.pool).await? })))
}

pub async fn create_scenario(State(st): State<AppState>, Extension(c): Extension<Caller>, Json(body): Json<NewScenario>) -> Result<(StatusCode, Json<Scenario>)> {
    Ok((StatusCode::CREATED, Json(scenarios::create(&st, &c, &body.name, &body.steps).await?)))
}

pub async fn change_scenario(State(st): State<AppState>, Extension(c): Extension<Caller>, Path(id): Path<Uuid>, Json(body): Json<NewScenario>) -> Result<Json<Scenario>> {
    Ok(Json(scenarios::change(&st, &c, id, &body.name, &body.steps).await?))
}

pub async fn delete_scenario(State(st): State<AppState>, Extension(c): Extension<Caller>, Path(id): Path<Uuid>) -> Result<StatusCode> {
    scenarios::delete(&st, &c, id).await?;
    Ok(StatusCode::NO_CONTENT)
}
