//! What players report of an NPC. Any signed-in player may report (rate-limited); the staff
//! reads the reports and marks them handled.

use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    Extension, Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::{
    auth::Caller,
    db::{self, reports},
    error::{NpcError, Result},
    state::AppState,
};

#[derive(Debug, Deserialize)]
pub struct NewReport {
    pub reason: String,
    #[serde(default)]
    pub note: String,
}

/// A player reports an NPC (`POST /api/npcs/{id}/report`, outside the admin API: any token
/// of the realm). Not what was said: the staff reads the NPC's journal.
pub async fn report(
    State(st): State<AppState>,
    headers: HeaderMap,
    Path(npc): Path<Uuid>,
    Json(b): Json<NewReport>,
) -> Result<(StatusCode, Json<Value>)> {
    let player = st.auth.caller(&headers).await?;
    if !reports::REASONS.contains(&b.reason.as_str()) {
        return Err(NpcError::BadRequest(format!("reason is one of: {}", reports::REASONS.join(", "))));
    }
    let note: String =
        b.note.trim().chars().filter(|c| !c.is_control() || *c == '\n').take(reports::MAX_NOTE).collect();
    db::npcs::require(st.mgr.pool(), npc).await?;
    let Some(r) = reports::add(st.mgr.pool(), npc, player.id, &b.reason, &note).await? else {
        return Err(NpcError::Conflict("already reported, or too many reports this hour".into()));
    };
    st.mgr.events().info(npc, "player_report", format!("reported: {}", b.reason), Some(json!({ "report": r.id })));
    Ok((StatusCode::CREATED, Json(json!({ "id": r.id }))))
}

#[derive(Debug, Deserialize)]
pub struct ListQuery {
    #[serde(default)]
    pub open: bool,
    pub npc: Option<Uuid>,
    pub limit: Option<i64>,
}

pub async fn list(State(st): State<AppState>, Query(q): Query<ListQuery>) -> Result<Json<Value>> {
    Ok(Json(json!({ "items": reports::list(st.mgr.pool(), q.open, q.npc, q.limit.unwrap_or(50)).await? })))
}

pub async fn handle(
    State(st): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<i64>,
) -> Result<StatusCode> {
    // A moderator reads and handles reports: that is their work.
    if !caller.is_staff() {
        return Err(NpcError::Forbidden("moderation role required".into()));
    }
    if !reports::handle(st.mgr.pool(), id, &caller.label()).await? {
        return Err(NpcError::NotFound(format!("open report {id}")));
    }
    Ok(StatusCode::NO_CONTENT)
}
