//! Population engine admin API: settings (live), the clock and the daily history. Reads need a
//! moderation role, writes need `admin`.

use axum::{extract::{Path, Query, State}, http::StatusCode, Extension, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::auth::Caller;
use crate::db::population as db;
use crate::error::{AppError, Result};
use crate::population::Settings;
use crate::state::AppState;

pub async fn state(State(st): State<AppState>) -> Result<Json<Value>> {
    Ok(Json(json!({ "state": db::state(&st.pool).await?, "defaults": Settings::known_keys().map(|k| (k, Settings::default().get(k))).collect::<std::collections::BTreeMap<_, _>>() })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StateUpdate {
    pub enabled: Option<bool>,
    pub seed: Option<i64>,
}

pub async fn update_state(State(st): State<AppState>, Extension(c): Extension<Caller>, Json(body): Json<StateUpdate>) -> Result<Json<Value>> {
    c.require_admin()?;
    if let Some(enabled) = body.enabled {
        db::set_enabled(&st.pool, enabled).await?;
    }
    if let Some(seed) = body.seed {
        db::set_seed(&st.pool, seed).await?;
    }
    Ok(Json(json!({ "state": db::state(&st.pool).await? })))
}

pub async fn list_settings(State(st): State<AppState>) -> Result<Json<Value>> {
    Ok(Json(json!({ "items": db::list_settings(&st.pool).await? })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SettingBody {
    /// `default`, `type` or `village`.
    pub scope: String,
    /// The village type or the village id; empty for `default`.
    #[serde(default)]
    pub scope_key: String,
    pub key: String,
    /// `null` removes the override (the layer below applies again).
    pub value: Option<f64>,
}

pub async fn put_setting(State(st): State<AppState>, Extension(c): Extension<Caller>, Json(body): Json<SettingBody>) -> Result<StatusCode> {
    c.require_admin()?;
    if !Settings::is_known(&body.key) {
        return Err(AppError::BadRequest(format!("unknown setting {}", body.key)));
    }
    match body.scope.as_str() {
        "default" if body.scope_key.is_empty() => {}
        "type" if !body.scope_key.is_empty() => {}
        "village" if body.scope_key.parse::<Uuid>().is_ok() => {}
        _ => return Err(AppError::BadRequest("scope must be default (no key), type (village type) or village (uuid)".into())),
    }
    match body.value {
        Some(v) if v.is_finite() => db::put_setting(&st.pool, &body.scope, &body.scope_key, &body.key, v).await?,
        Some(_) => return Err(AppError::BadRequest("value must be a finite number".into())),
        None => {
            db::delete_setting(&st.pool, &body.scope, &body.scope_key, &body.key).await?;
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryQuery {
    pub village: Option<Uuid>,
    pub limit: Option<i64>,
}

pub async fn history(State(st): State<AppState>, Query(q): Query<HistoryQuery>) -> Result<Json<Value>> {
    Ok(Json(json!({ "items": db::history(&st.pool, q.village, q.limit.unwrap_or(500)).await? })))
}

#[derive(Debug, Deserialize)]
pub struct EconomyQuery {
    pub village: Option<Uuid>,
}

/// What the crowd of each village earned and spent (`crowd_economy`): totals, and how its last step went. `powers`: the
/// same for each power, where every credit it paid out is accounted for.
pub async fn economy(State(st): State<AppState>, Query(q): Query<EconomyQuery>) -> Result<Json<Value>> {
    Ok(Json(json!({ "items": db::list_economy(&st.pool, q.village).await?, "powers": db::power_books(&st.pool).await? })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotablesQuery {
    pub village: Option<Uuid>,
    pub alive: Option<bool>,
    pub limit: Option<i64>,
}

pub async fn notables(State(st): State<AppState>, Query(q): Query<NotablesQuery>) -> Result<Json<Value>> {
    Ok(Json(json!({ "items": db::list_notables(&st.pool, q.village, q.alive.unwrap_or(true), q.limit.unwrap_or(500)).await? })))
}

/// What the game reads to draw a village's crowd: the numbers and the seed, never a list of people.
pub async fn village_facts(State(st): State<AppState>, axum::extract::Path(id): axum::extract::Path<Uuid>) -> Result<Json<db::VillageFacts>> {
    let village = crate::db::world::get_village(&st.pool, id).await?.ok_or_else(|| AppError::NotFound(format!("village {id}")))?;
    Ok(Json(db::village_facts(&st.pool, &village).await?))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PresenceBody {
    pub villages: Vec<PresenceItem>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PresenceItem {
    pub village_id: Uuid,
    pub players: i32,
}

/// The game server says where players are. Replaces the previous list.
pub async fn put_presence(State(st): State<AppState>, Extension(c): Extension<Caller>, Json(body): Json<PresenceBody>) -> Result<Json<Value>> {
    c.require_role(crate::auth::ROLE_WRITE)?;
    if body.villages.len() > 5000 || body.villages.iter().any(|v| v.players < 0) {
        return Err(AppError::BadRequest("at most 5000 villages, players >= 0".into()));
    }
    let list: Vec<(Uuid, i32)> = body.villages.iter().map(|v| (v.village_id, v.players)).collect();
    Ok(Json(json!({ "saved": db::set_presence(&st.pool, &list).await? })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct KeptBody {
    pub villages: Vec<KeptVillage>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct KeptVillage {
    pub village_id: Uuid,
    pub citizens: Vec<i64>,
}

/// The NPC client says which citizens count for players: the monthly transfers spare them. Replaces the previous list.
pub async fn put_kept(State(st): State<AppState>, Extension(c): Extension<Caller>, Json(body): Json<KeptBody>) -> Result<Json<Value>> {
    c.require_role(crate::auth::ROLE_WRITE)?;
    if body.villages.len() > 5000 || body.villages.iter().any(|v| v.citizens.len() > db::MAX_KEPT || v.citizens.iter().any(|n| *n < 0)) {
        return Err(AppError::BadRequest(format!("at most 5000 villages and {} citizens each, numbers >= 0", db::MAX_KEPT)));
    }
    let list: Vec<(Uuid, i64)> = body.villages.iter().flat_map(|v| v.citizens.iter().map(|n| (v.village_id, *n))).collect();
    Ok(Json(json!({ "saved": db::set_kept(&st.pool, &list).await? })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbodimentQuery {
    pub village: Option<Uuid>,
}

/// The characters the game should have a body for (holders of a post), and how far each one is.
pub async fn embodiments(State(st): State<AppState>, Query(q): Query<EmbodimentQuery>) -> Result<Json<Value>> {
    Ok(Json(json!({ "items": db::embodiments(&st.pool, q.village).await? })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EmbodimentBody {
    /// `requested`, `arriving`, `embodied` or `released`.
    pub state: String,
    pub npc_id: Option<Uuid>,
    /// The village the NPC actually landed in (Horizon chooses it; the notable is matched after the arrival).
    pub arrival_village_id: Option<Uuid>,
}

pub async fn put_embodiment(State(st): State<AppState>, Extension(c): Extension<Caller>, axum::extract::Path(id): axum::extract::Path<Uuid>, Json(body): Json<EmbodimentBody>) -> Result<Json<db::Embodiment>> {
    c.require_role(crate::auth::ROLE_WRITE)?;
    if !["requested", "arriving", "embodied", "released"].contains(&body.state.as_str()) {
        return Err(AppError::BadRequest("state must be requested, arriving, embodied or released".into()));
    }
    Ok(Json(db::set_embodiment(&st.pool, id, &body.state, body.npc_id, body.arrival_village_id).await?.ok_or_else(|| AppError::NotFound(format!("embodiment {id}")))?))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PostsQuery {
    pub village: Option<Uuid>,
}

pub async fn posts(State(st): State<AppState>, Query(q): Query<PostsQuery>) -> Result<Json<Value>> {
    Ok(Json(json!({ "items": db::list_posts(&st.pool, q.village).await? })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PostBody {
    /// The notable to name; `null` leaves the post vacant (the village's rule fills it after the delay).
    pub notable_id: Option<Uuid>,
}

/// Names a village's post-holder by hand, whatever the post's filling rule (a trade is given, not only drawn).
pub async fn put_post(State(st): State<AppState>, Extension(c): Extension<Caller>, Path((village, post)): Path<(Uuid, String)>, Json(body): Json<PostBody>) -> Result<Json<Value>> {
    c.require_admin()?;
    if !crate::population::posts::is_post(&post) {
        return Err(AppError::BadRequest(format!("unknown post {post}")));
    }
    let v = crate::db::world::get_village(&st.pool, village).await?.ok_or_else(|| AppError::NotFound(format!("village {village}")))?;
    let years = db::state(&st.pool).await?.years;
    if let Some(n) = body.notable_id {
        let (home, born, died) = db::notable_facts(&st.pool, n).await?.ok_or_else(|| AppError::NotFound(format!("notable {n}")))?;
        if home != village || died.is_some() {
            return Err(AppError::BadRequest("the notable must be alive and live in this village".into()));
        }
        let s = db::load_settings(&st.pool).await?.for_village(village, v.village_type.as_deref());
        if years - born < s.get("child_years") {
            return Err(AppError::BadRequest("a child cannot hold a post".into()));
        }
    }
    db::set_post_holder(&st.pool, village, &post, body.notable_id, years).await?;
    Ok(Json(json!({ "items": db::list_posts(&st.pool, Some(village)).await? })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResetBody {
    /// Inhabitants given to every village before the start; absent: the villages keep theirs.
    pub per_village: Option<i64>,
    /// Only this village starts over (the others keep their cohorts, notables and clock); absent: all of them.
    pub village_id: Option<Uuid>,
    /// Starting over loses the cohorts, the notables and what they own: it must be said.
    pub confirm: bool,
}

/// Starts the population over at a given size per village: the tiers of a performance test.
pub async fn reset(State(st): State<AppState>, Extension(c): Extension<Caller>, Json(body): Json<ResetBody>) -> Result<Json<Value>> {
    c.require_admin()?;
    if !body.confirm {
        return Err(AppError::BadRequest("confirm must be true: this empties the cohorts and the notables".into()));
    }
    if body.per_village.is_some_and(|n| !(1..=10_000_000).contains(&n)) {
        return Err(AppError::BadRequest("perVillage must be between 1 and 10 000 000".into()));
    }
    if let Some(v) = body.village_id {
        crate::db::world::get_village(&st.pool, v).await?.ok_or_else(|| AppError::NotFound(format!("village {v}")))?;
    }
    db::reset(&st.pool, body.per_village, body.village_id).await?;
    Ok(Json(json!({ "state": db::state(&st.pool).await? })))
}
