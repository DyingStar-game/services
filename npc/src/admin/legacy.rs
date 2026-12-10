//! The service of `develop`'s knowledge of its NPCs (`db::legacy`), for the
//! cluster client to take over once, then dropped. Only the cluster's token
//! (its key, `Authorization: Bearer npcgw_…`) may read or drop it: a one-time
//! hand-over at the migration, not a data service.

use axum::{extract::State, http::HeaderMap, http::StatusCode, Json};
use serde_json::Value;
use tracing::info;

use crate::{
    db,
    error::{NpcError, Result},
    state::AppState,
};

async fn cluster(st: &AppState, headers: &HeaderMap) -> Result<()> {
    let key = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .ok_or_else(|| NpcError::Unauthorized("a gateway key".into()))?;
    match db::gateway_tokens::by_key(st.mgr.pool(), key).await? {
        Some(t) if t.provisioned => Ok(()),
        Some(_) => Err(NpcError::Forbidden("the cluster client's only".into())),
        None => Err(NpcError::Unauthorized("unknown key".into())),
    }
}

/// What is left to take over; 204 when nothing is.
pub async fn read(State(st): State<AppState>, headers: HeaderMap) -> Result<(StatusCode, Json<Value>)> {
    cluster(&st, &headers).await?;
    Ok(match db::legacy::read(st.mgr.pool()).await? {
        Some(v) => (StatusCode::OK, Json(v)),
        None => (StatusCode::NO_CONTENT, Json(Value::Null)),
    })
}

/// Taken over: dropped.
pub async fn done(State(st): State<AppState>, headers: HeaderMap) -> Result<StatusCode> {
    cluster(&st, &headers).await?;
    db::legacy::drop_all(st.mgr.pool()).await?;
    info!("the service's former knowledge of its NPCs was taken over by the cluster client, and dropped");
    Ok(StatusCode::NO_CONTENT)
}
