//! Moving a player or an NPC that is in the game: ordered by an admin, carried out by the game server.

use axum::{extract::{Path, State}, http::StatusCode, Extension, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use tracing::info;
use uuid::Uuid;

use crate::auth::{Caller, ROLE_DELIVER};
use crate::db::moves;
use crate::error::{AppError, Result};
use crate::state::AppState;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Destination {
    pub planet: String,
    /// Direction from the planet's centre; the game server finds the ground there.
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

pub async fn order(State(st): State<AppState>, Extension(c): Extension<Caller>, Path(player): Path<Uuid>, Json(to): Json<Destination>) -> Result<StatusCode> {
    c.require_admin()?;
    let length = (to.x * to.x + to.y * to.y + to.z * to.z).sqrt();
    if to.planet.is_empty() || to.planet.len() > 64 || !length.is_finite() || length < 1e-6 {
        return Err(AppError::BadRequest("a planet and a direction from its centre are needed".into()));
    }
    let m = moves::Move { player_id: player, planet: to.planet, x: to.x / length, y: to.y / length, z: to.z / length };
    moves::order(&st.pool, &m, &c.label()).await?;
    info!(player = %player, by = %c.label(), "player move ordered");
    Ok(StatusCode::ACCEPTED)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Held {
    pub players: Vec<Uuid>,
}

/// The game server says whom it holds, and takes the orders that concern them.
pub async fn take(State(st): State<AppState>, Extension(c): Extension<Caller>, Json(body): Json<Held>) -> Result<Json<Value>> {
    c.require_role(ROLE_DELIVER)?;
    Ok(Json(json!({ "items": moves::take(&st.pool, &body.players).await? })))
}
