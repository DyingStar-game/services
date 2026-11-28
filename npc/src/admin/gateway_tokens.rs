//! `/api/admin/gateway-tokens`: who may play NPCs through the gateway, and how
//! many. Reads need a moderation role, writes `admin`.

use axum::{
    Extension, Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{auth::Caller, db::gateway_tokens as tokens, error::Result, state::AppState};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Create {
    pub label: String,
    #[serde(default)]
    pub max_npcs: i32,
    #[serde(default)]
    pub vehicles: bool,
    /// The project's own client, which plays every NPC no other token holds;
    /// one at most. The service then runs none.
    #[serde(default)]
    pub house: bool,
    /// The game's services its NPCs may use: `{"social": "read" | "write", …}`.
    #[serde(default)]
    pub services: crate::gateway::services::Grants,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Patch {
    pub max_npcs: Option<i32>,
    pub vehicles: Option<bool>,
    pub services: Option<crate::gateway::services::Grants>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Attach {
    pub ids: Vec<Uuid>,
}

fn trace(st: &AppState, caller: &Caller, what: &str, data: Value) {
    st.mgr.events().global("gateway_token", format!("{what} by {}", caller.label()), Some(data));
}

async fn close_all(st: &AppState, id: Uuid) -> Result<()> {
    let t = tokens::get(st.mgr.pool(), id).await?;
    for npc in tokens::played_by(st.mgr.pool(), &t).await? {
        st.remotes.close(npc);
    }
    Ok(())
}

fn check_services(s: &crate::gateway::services::Grants) -> Result<()> {
    match s.keys().find(|k| !crate::gateway::services::SERVICES.contains(&k.as_str())) {
        Some(k) => Err(crate::error::NpcError::BadRequest(format!(
            "unknown service '{k}' (one of: {})",
            crate::gateway::services::SERVICES.join(", ")
        ))),
        None => Ok(()),
    }
}

pub async fn list(State(st): State<AppState>) -> Result<Json<Value>> {
    let mut items = Vec::new();
    for t in tokens::all(st.mgr.pool()).await? {
        let npcs = tokens::played_by(st.mgr.pool(), &t).await?;
        let connected = npcs.iter().filter(|n| st.remotes.get(**n).is_some()).count();
        let mut v = serde_json::to_value(&t)?;
        v["npcs"] = json!(npcs);
        v["connected"] = json!(connected);
        items.push(v);
    }
    Ok(Json(json!({ "items": items })))
}

/// The key is shown this once.
pub async fn create(
    State(st): State<AppState>,
    Extension(caller): Extension<Caller>,
    Json(b): Json<Create>,
) -> Result<(StatusCode, Json<Value>)> {
    caller.require_admin()?;
    let (t, key) = if b.house {
        tokens::create_house(st.mgr.pool(), &caller.label()).await?
    } else {
        check_services(&b.services)?;
        tokens::create(st.mgr.pool(), &b.label, b.max_npcs, b.vehicles, &b.services, &caller.label()).await?
    };
    trace(
        &st,
        &caller,
        "created",
        json!({ "token": t.id, "label": t.label, "maxNpcs": t.max_npcs, "vehicles": t.vehicles, "house": t.house }),
    );
    if t.house {
        // The service stops running its NPCs.
        st.mgr.poke();
    }
    Ok((StatusCode::CREATED, Json(json!({ "token": t, "key": key }))))
}

pub async fn patch(
    State(st): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<Uuid>,
    Json(b): Json<Patch>,
) -> Result<Json<Value>> {
    caller.require_admin()?;
    if let Some(s) = &b.services {
        check_services(s)?;
    }
    let t = tokens::update(st.mgr.pool(), id, b.max_npcs, b.vehicles, b.services.as_ref()).await?;
    if b.vehicles.is_some() || b.services.is_some() {
        // The grant is read when a channel opens.
        close_all(&st, id).await?;
    }
    trace(&st, &caller, "changed", json!({ "token": id, "maxNpcs": t.max_npcs, "vehicles": t.vehicles }));
    Ok(Json(json!({ "token": t })))
}

pub async fn rotate(
    State(st): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>> {
    caller.require_admin()?;
    let key = tokens::rotate(st.mgr.pool(), id).await?;
    close_all(&st, id).await?;
    trace(&st, &caller, "key rotated", json!({ "token": id }));
    Ok(Json(json!({ "key": key })))
}

pub async fn delete(
    State(st): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode> {
    caller.require_admin()?;
    let t = tokens::get(st.mgr.pool(), id).await?;
    let npcs = tokens::played_by(st.mgr.pool(), &t).await?;
    tokens::delete(st.mgr.pool(), id).await?;
    npcs.iter().for_each(|n| st.remotes.close(*n));
    trace(&st, &caller, "deleted", json!({ "token": id, "npcs": npcs }));
    st.mgr.poke();
    Ok(StatusCode::NO_CONTENT)
}

pub async fn attach(
    State(st): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<Uuid>,
    Json(b): Json<Attach>,
) -> Result<Json<Value>> {
    caller.require_admin()?;
    tokens::attach(st.mgr.pool(), id, &b.ids).await?;
    trace(&st, &caller, "NPCs attached", json!({ "token": id, "npcs": b.ids }));
    // The service stops running them.
    st.mgr.poke();
    Ok(Json(json!({ "npcs": tokens::npcs(st.mgr.pool(), id).await? })))
}

pub async fn detach(
    State(st): State<AppState>,
    Extension(caller): Extension<Caller>,
    Path((id, npc)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode> {
    caller.require_admin()?;
    tokens::detach(st.mgr.pool(), id, npc).await?;
    st.remotes.close(npc);
    trace(&st, &caller, "NPC detached", json!({ "token": id, "npc": npc }));
    st.mgr.poke();
    Ok(StatusCode::NO_CONTENT)
}
