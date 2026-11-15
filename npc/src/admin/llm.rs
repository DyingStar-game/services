//! `/api/admin/llm` et `/api/admin/npcs/{id}/memories` : état, coupe-circuit et
//! mémoire du harnais LLM (voir `docs/NPC_LLM_HARNESS.md`).
//!
//! Les lectures demandent un rôle de modération, les écritures `admin`.

use axum::{
    Extension, Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    auth::Caller,
    db,
    error::{NpcError, Result},
    state::AppState,
};

/// État du harnais : configuration (sans clé), coupe-circuit et compteurs.
pub async fn status(State(st): State<AppState>) -> Json<Value> {
    let cfg = &st.mgr.svc.config.llm;
    let Some(rt) = &st.mgr.svc.llm else {
        // LLM_ENABLED=false (ou backend inutilisable) : aucune action LLM n'existe.
        return Json(json!({
            "configured": false,
            "active": false,
            "reason": "LLM_ENABLED n'est pas true, ou le backend est inutilisable",
            "baseUrl": cfg.base_url,
            "model": cfg.default_model,
        }));
    };
    Json(json!({
        "configured": true,
        "active": !rt.is_paused(),
        "paused": rt.is_paused(),
        "baseUrl": rt.settings.base_url,
        "model": rt.settings.default_model,
        "timeoutMs": rt.settings.timeout.as_millis() as u64,
        "memory": rt.memory.is_some(),
        "stats": rt.stats.snapshot(),
    }))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SwitchBody {
    /// `false` coupe le LLM de tous les PNJ à chaud (ils redeviennent scriptés) ;
    /// `true` le rétablit. Remis à `true` au redémarrage du service.
    pub enabled: bool,
}

pub async fn set_switch(
    State(st): State<AppState>,
    Extension(caller): Extension<Caller>,
    Json(b): Json<SwitchBody>,
) -> Result<Json<Value>> {
    caller.require_admin()?;
    let Some(rt) = &st.mgr.svc.llm else {
        return Err(NpcError::Conflict(
            "LLM_ENABLED n'est pas true : le service n'a pas de backend LLM à couper ni à rétablir".into(),
        ));
    };
    rt.set_paused(!b.enabled);
    st.mgr.events().global(
        "llm_switch",
        format!("LLM {} par {}", if b.enabled { "rétabli" } else { "coupé" }, caller.label()),
        Some(json!({ "enabled": b.enabled })),
    );
    Ok(status(State(st)).await)
}

#[derive(Debug, Deserialize)]
pub struct ListQuery {
    pub limit: Option<i64>,
}

pub async fn list_memories(
    State(st): State<AppState>,
    Path(id): Path<Uuid>,
    Query(q): Query<ListQuery>,
) -> Result<Json<Value>> {
    db::npcs::require(st.mgr.pool(), id).await?;
    let (items, total) = db::memories::list(st.mgr.pool(), id, q.limit.unwrap_or(100)).await?;
    Ok(Json(json!({ "items": items, "total": total })))
}

pub async fn delete_memory(
    State(st): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path((id, memory_id)): Path<(Uuid, i64)>,
) -> Result<StatusCode> {
    caller.require_admin()?;
    if !db::memories::delete(st.mgr.pool(), id, memory_id).await? {
        return Err(NpcError::NotFound(format!("memory {memory_id}")));
    }
    st.mgr.events().info(id, "llm_memory_deleted", format!("souvenir {memory_id} supprimé par {}", caller.label()), None);
    Ok(StatusCode::NO_CONTENT)
}

pub async fn clear_memories(
    State(st): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>> {
    caller.require_admin()?;
    db::npcs::require(st.mgr.pool(), id).await?;
    let deleted = db::memories::clear(st.mgr.pool(), id).await?;
    st.mgr.events().info(
        id,
        "llm_memory_cleared",
        format!("mémoire effacée par {} ({deleted} notes)", caller.label()),
        Some(json!({ "deleted": deleted })),
    );
    Ok(Json(json!({ "deleted": deleted })))
}
