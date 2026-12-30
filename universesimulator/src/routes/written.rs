//! Missions people write by hand (ADR 0032): a few steps (`steps`), for the story or for the credits of who offers it.

use std::collections::{BTreeSet, HashMap};

use axum::{extract::{Path, State}, http::StatusCode, Extension, Json};
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::{Duration, OffsetDateTime};
use tracing::info;
use uuid::Uuid;

use super::{issuers, steps};
use crate::auth::Caller;
use crate::clients::{NewMission, INSUFFICIENT_FUNDS_CODES};
use crate::db::written::{self, Step, Written};
use crate::error::{AppError, Result};
use crate::simulation::publisher::giver_of;
use crate::state::AppState;

const LONGEST_TITLE: usize = 120;
const LONGEST_TEXT: usize = 2000;
/// A month.
const LONGEST_H: i32 = 24 * 30;
const MOST_PLAYERS: i32 = 100;

/// A text people wrote, in the languages of the game.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Words {
    pub en: String,
    pub fr: String,
}

impl Words {
    fn check(&self, longest: usize) -> Result<serde_json::Value> {
        for text in [&self.en, &self.fr] {
            if text.trim().is_empty() || text.chars().count() > longest {
                return Err(AppError::BadRequest(format!("a text has 1 to {longest} characters, in each language")));
            }
        }
        Ok(json!({ "en": self.en.trim(), "fr": self.fr.trim() }))
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewWritten {
    /// Who offers it: a power, a village or a company of the world. Its own purse pays.
    pub issuer_id: Uuid,
    /// What players have to do, in this order.
    pub steps: Vec<Step>,
    pub title: Words,
    pub text: Words,
    /// Players who may take it.
    pub players: i32,
    /// Hours it stays on offer.
    pub hours: i32,
    /// Paid by who offers it, shared by those who take it; 0: for the story.
    #[serde(default)]
    pub credits: i64,
}

pub async fn write(State(st): State<AppState>, Extension(c): Extension<Caller>, Json(body): Json<NewWritten>) -> Result<(StatusCode, Json<Written>)> {
    c.require_narration()?;
    let (title, text) = (body.title.check(LONGEST_TITLE)?, body.text.check(LONGEST_TEXT)?);
    if !(1..=MOST_PLAYERS).contains(&body.players) || !(1..=LONGEST_H).contains(&body.hours) || !(0..=issuers::MOST_CREDITS).contains(&body.credits) {
        return Err(AppError::BadRequest(format!("1 to {MOST_PLAYERS} players, 1 to {LONGEST_H} hours, 0 to {} credits", issuers::MOST_CREDITS)));
    }
    let (issuer, power) = issuers::known(&st, body.issuer_id).await?;
    let kind = match issuer.nature.as_str() {
        "power" => power.kind.as_str(),
        "company" => "corporation",
        other => other,
    };
    let village_id = body.steps.last().map(Step::village).ok_or_else(|| AppError::BadRequest("a mission has at least one step".into()))?;
    let category = steps::category(&body.steps);
    let (objectives, takes) = steps::objectives(&st, &body.steps, &json!({ "name": issuer.name, "kind": kind })).await?;
    let made = st
        .clients
        .mission
        .create(&NewMission {
            title: body.title.en.trim().into(),
            description: body.text.en.trim().into(),
            title_i18n: Some(title),
            description_i18n: Some(text),
            kind: "scenario",
            category,
            issuer_type: if issuer.issuer_type == "corporation" { "corporation" } else { "politics" },
            issuer_id: issuer.id,
            rewards: if body.credits > 0 { vec![json!({ "type": "credits", "currency": power.currency, "amount": body.credits })] } else { vec![] },
            escrow: (body.credits > 0).then(|| json!({ "payerType": issuer.issuer_type, "payerId": issuer.id })),
            script_id: format!("usim:written:{}", Uuid::new_v4()),
            objectives,
            auto_complete: true,
            giver: giver_of(&power.name, category),
            zones: vec![],
            max_assignees: body.players,
            assignment_deadline_hours: None,
            expires_in_hours: Some(body.hours),
        })
        .await
        .map_err(|e| match e.upstream_code() {
            Some(code) if INSUFFICIENT_FUNDS_CODES.contains(&code) => AppError::conflict("ISSUER_TOO_POOR", format!("{} cannot pay this mission", issuer.name)),
            _ => e,
        })?;
    let written = Written {
        mission_id: made.id,
        village_id,
        steps: sqlx::types::Json(body.steps),
        title_en: body.title.en.trim().into(),
        title_fr: body.title.fr.trim().into(),
        credits: body.credits,
        issuer_id: issuer.id,
        issuer_type: issuer.issuer_type,
        issuer_name: issuer.name,
        written_at: OffsetDateTime::now_utc(),
        expires_at: OffsetDateTime::now_utc() + Duration::hours(body.hours.into()),
    };
    if let Err(e) = written::insert(&st.pool, &written, &takes, &c.label()).await {
        // Nobody could take back one that is not written down.
        st.clients.mission.cancel(made.id).await?;
        return Err(e);
    }
    info!(mission = %made.id, steps = written.steps.len(), credits = body.credits, by = %c.label(), "mission written");
    Ok((StatusCode::CREATED, Json(written)))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Told {
    #[serde(flatten)]
    pub written: Written,
    /// Somebody took it.
    pub taken: bool,
}

/// Those still on offer, or that somebody is doing; the others are closed on the way.
async fn still_on(st: &AppState) -> Result<Vec<Told>> {
    let written = written::on_offer(&st.pool).await?;
    let Some(oldest) = written.iter().map(|w| w.written_at).min() else { return Ok(vec![]) };
    // The two clocks may not agree to the minute.
    let since = Some(oldest - Duration::hours(1));
    let mut open: HashMap<Uuid, bool> = HashMap::new();
    let offering: BTreeSet<(&str, Uuid)> = written.iter().map(|w| (w.issuer_type.as_str(), w.issuer_id)).collect();
    for (issuer_type, issuer_id) in offering {
        for status in ["available", "active"] {
            let found = st.clients.mission.list(issuer_type, issuer_id, status, since).await?;
            open.extend(found.into_iter().map(|m| (m.id, m.status != "available")));
        }
    }
    let (on, over): (Vec<_>, Vec<_>) = written.into_iter().partition(|w| open.contains_key(&w.mission_id));
    if !over.is_empty() {
        written::close(&st.pool, &over.iter().map(|w| w.mission_id).collect::<Vec<_>>()).await?;
    }
    Ok(on.into_iter().map(|w| Told { taken: open[&w.mission_id], written: w }).collect())
}

/// At each step: frees the goods that the missions done or gone counted on.
pub async fn settle(st: &AppState) -> Result<()> {
    still_on(st).await.map(drop)
}

pub async fn list(State(st): State<AppState>) -> Result<Json<serde_json::Value>> {
    Ok(Json(json!({ "missions": still_on(&st).await? })))
}

/// Takes it back; what was put aside returns to who offered it.
pub async fn withdraw(State(st): State<AppState>, Extension(c): Extension<Caller>, Path(id): Path<Uuid>) -> Result<StatusCode> {
    c.require_narration()?;
    written::get(&st.pool, id).await?.ok_or_else(|| AppError::NotFound(format!("written mission {id}")))?;
    st.clients.mission.cancel(id).await?;
    written::delete(&st.pool, id).await?;
    info!(mission = %id, by = %c.label(), "written mission withdrawn");
    Ok(StatusCode::NO_CONTENT)
}
