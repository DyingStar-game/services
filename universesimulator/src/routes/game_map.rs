//! The game's world on the admin map: reported by the game servers, read by an admin.

use axum::{extract::State, http::StatusCode, Extension, Json};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::auth::{Caller, ROLE_DELIVER};
use crate::db::game_map;
use crate::error::{AppError, Result};
use crate::state::AppState;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub server: game_map::GameServer,
    pub caves: Vec<game_map::Cave>,
}

pub async fn report(State(st): State<AppState>, Extension(c): Extension<Caller>, Json(body): Json<Report>) -> Result<StatusCode> {
    c.require_role(ROLE_DELIVER)?;
    if body.server.name.is_empty() || body.server.name.len() > 128 {
        return Err(AppError::BadRequest("a server says its name".into()));
    }
    game_map::save(&st.pool, &body.server, &body.caves).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn read(State(st): State<AppState>, Extension(c): Extension<Caller>) -> Result<Json<Value>> {
    c.require_admin()?;
    Ok(Json(json!({ "servers": game_map::servers(&st.pool).await?, "caves": game_map::caves(&st.pool).await? })))
}
