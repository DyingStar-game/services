//! Missions people write by hand (ADR 0032): go to a village, for the story or for the treasury's credits.

use axum::{extract::{Path, State}, http::StatusCode, Extension, Json};
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::{Duration, OffsetDateTime};
use tracing::info;
use uuid::Uuid;

use super::reads::federation;
use crate::auth::Caller;
use crate::clients::{MissionSummary, NewMission, INSUFFICIENT_FUNDS_CODES};
use crate::db::{catalog, world, written::{self, Written}};
use crate::error::{AppError, Result};
use crate::simulation::publisher::{giver_of, village_poi};
use crate::state::AppState;

const LONGEST_TITLE: usize = 120;
const LONGEST_TEXT: usize = 2000;
/// A month.
const LONGEST_H: i32 = 24 * 30;
const MOST_PLAYERS: i32 = 100;
/// What one mission may take from the treasury.
const MOST_CREDITS: i64 = 100_000;
const CATEGORY: &str = "exploration";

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
    /// Where players have to go.
    pub village_id: Uuid,
    pub title: Words,
    pub text: Words,
    /// Players who may take it.
    pub players: i32,
    /// Hours it stays on offer.
    pub hours: i32,
    /// Paid by the treasury, shared by those who take it; 0: for the story.
    #[serde(default)]
    pub credits: i64,
}

pub async fn write(State(st): State<AppState>, Extension(c): Extension<Caller>, Json(body): Json<NewWritten>) -> Result<(StatusCode, Json<Written>)> {
    c.require_narration()?;
    let (title, text) = (body.title.check(LONGEST_TITLE)?, body.text.check(LONGEST_TEXT)?);
    if !(1..=MOST_PLAYERS).contains(&body.players) || !(1..=LONGEST_H).contains(&body.hours) || !(0..=MOST_CREDITS).contains(&body.credits) {
        return Err(AppError::BadRequest(format!("1 to {MOST_PLAYERS} players, 1 to {LONGEST_H} hours, 0 to {MOST_CREDITS} credits")));
    }
    let village = world::get_village(&st.pool, body.village_id).await?.ok_or_else(|| AppError::NotFound(format!("village {}", body.village_id)))?;
    let fed = federation(&st, Some(village.federation_id)).await?;
    let poi = village_poi(&st, &fed, village.id).await?.ok_or_else(|| AppError::conflict("VILLAGE_NOT_PLACED", "the game does not know where this village is"))?;
    let made = st
        .clients
        .mission
        .create(&NewMission {
            title: body.title.en.trim().into(),
            description: body.text.en.trim().into(),
            title_i18n: Some(title),
            description_i18n: Some(text),
            kind: "scenario",
            category: CATEGORY,
            issuer_type: "politics",
            issuer_id: fed.political_entity_id,
            rewards: if body.credits > 0 { vec![json!({ "type": "credits", "currency": fed.currency, "amount": body.credits })] } else { vec![] },
            escrow: (body.credits > 0).then(|| json!({ "payerType": "politics", "payerId": fed.political_entity_id })),
            script_id: format!("usim:written:{}", Uuid::new_v4()),
            objectives: vec![json!({
                "type": "visit",
                "title": format!("Go to {}", village.name),
                "titleI18n": { "en": format!("Go to {}", village.name), "fr": format!("Allez \u{e0} {}", village.name) },
                "locationTo": { "name": village.name, "scene": fed.planet_internal_name, "village": village.name, "villageId": village.id, "poiUuid": poi },
                "params": { "zone": { "kind": "poi", "poiId": poi } },
                "payload": { "source": "universesimulator", "issuer": { "name": fed.name, "kind": fed.kind } },
            })],
            auto_complete: true,
            giver: giver_of(&fed.name, CATEGORY),
            zones: vec![],
            max_assignees: body.players,
            assignment_deadline_hours: None,
            expires_in_hours: Some(body.hours),
        })
        .await
        .map_err(|e| match e.upstream_code() {
            Some(code) if INSUFFICIENT_FUNDS_CODES.contains(&code) => AppError::conflict("TREASURY_TOO_LOW", "the treasury cannot pay this mission"),
            _ => e,
        })?;
    let written = Written {
        mission_id: made.id,
        village_id: village.id,
        title_en: body.title.en.trim().into(),
        title_fr: body.title.fr.trim().into(),
        credits: body.credits,
        written_at: OffsetDateTime::now_utc(),
        expires_at: OffsetDateTime::now_utc() + Duration::hours(body.hours.into()),
    };
    if let Err(e) = written::insert(&st.pool, &written, &c.label()).await {
        // Nobody could take back one that is not written down.
        st.clients.mission.cancel(made.id).await?;
        return Err(e);
    }
    info!(mission = %made.id, village = %village.code, credits = body.credits, by = %c.label(), "mission written");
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

/// Those still on offer, or that somebody is doing.
pub async fn list(State(st): State<AppState>) -> Result<Json<serde_json::Value>> {
    let written = written::on_offer(&st.pool).await?;
    let mut missions = vec![];
    if let Some(oldest) = written.iter().map(|w| w.written_at).min() {
        // The two clocks may not agree to the minute.
        let since = Some(oldest - Duration::hours(1));
        let mut open: Vec<MissionSummary> = vec![];
        for fed in catalog::list_federations(&st.pool).await? {
            for status in ["available", "active"] {
                open.extend(st.clients.mission.list("politics", fed.political_entity_id, status, since).await?);
            }
        }
        missions.extend(written.into_iter().filter_map(|w| {
            let taken = open.iter().find(|m| m.id == w.mission_id)?.status != "available";
            Some(Told { written: w, taken })
        }));
    }
    Ok(Json(json!({ "missions": missions })))
}

/// Takes it back; what the treasury had put aside returns to it.
pub async fn withdraw(State(st): State<AppState>, Extension(c): Extension<Caller>, Path(id): Path<Uuid>) -> Result<StatusCode> {
    let written = written::get(&st.pool, id).await?.ok_or_else(|| AppError::NotFound(format!("written mission {id}")))?;
    c.require_narration()?;
    st.clients.mission.cancel(id).await?;
    written::delete(&st.pool, id).await?;
    info!(mission = %id, by = %c.label(), "written mission withdrawn");
    Ok(StatusCode::NO_CONTENT)
}
