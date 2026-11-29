//! The client's own API (`docs/NPC_CLIENT.md`, `client-openapi.yaml`): what its
//! owner sees and decides of the NPCs it plays, for a page in the browser. The
//! gateway's API is the admins'; this one is the client's owner's: declare an
//! NPC, let it go, pause it, hand it to another client, read its memory.
//!
//! On the loopback interface by default (`NPC_CLIENT_API_BIND`); a token
//! (`NPC_CLIENT_API_TOKEN`) is required as soon as it listens elsewhere.

use std::{net::SocketAddr, sync::Arc};

use axum::{
    Json, Router,
    extract::{Path, Query, Request, State},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::Response,
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};
use tracing::{info, warn};
use uuid::Uuid;

use super::{ClientConfig, brain::Shared, definition::Definition, manage, store::Package};
use crate::{
    error::{NpcError, Result},
    gateway::control::RosterNpc,
    npc::provision::Declaration,
};

/// Where the API listens, and the token it asks for.
#[derive(Clone)]
pub struct ApiConfig {
    pub bind: SocketAddr,
    pub token: Option<String>,
}

impl ApiConfig {
    /// Refused: listening beyond this machine without a token.
    pub fn check(&self) -> Result<()> {
        if !self.bind.ip().is_loopback() && self.token.as_deref().is_none_or(|t| t.len() < 16) {
            return Err(NpcError::Config(format!(
                "the client API listens on {}: NPC_CLIENT_API_TOKEN (16+ characters) is required beyond this machine",
                self.bind
            )));
        }
        Ok(())
    }
}

#[derive(Clone)]
struct Api {
    cfg: Arc<ClientConfig>,
    shared: Arc<Shared>,
    defs: Arc<Vec<Definition>>,
    token: Option<Arc<str>>,
}

/// Serve the API until the client stops. A port already taken leaves the
/// client playing, without its API.
pub async fn serve(api: ApiConfig, cfg: Arc<ClientConfig>, shared: Arc<Shared>, defs: Arc<Vec<Definition>>) {
    let state = Api { cfg, shared, defs, token: api.token.map(Arc::from) };
    let listener = match tokio::net::TcpListener::bind(api.bind).await {
        Ok(l) => l,
        Err(e) => {
            warn!(bind = %api.bind, error = %e, "client API not started");
            return;
        }
    };
    info!(bind = %api.bind, "client API listening");
    if let Err(e) = axum::serve(listener, router(state)).await {
        warn!(error = %e, "client API stopped");
    }
}

fn router(state: Api) -> Router {
    Router::new()
        .route("/api/status", get(status))
        .route("/api/definitions", get(definitions))
        .route("/api/npcs", get(list).post(declare))
        .route("/api/npcs/{id}", get(one).delete(release))
        .route("/api/npcs/{id}/pause", post(pause))
        .route("/api/npcs/{id}/resume", post(resume))
        .route("/api/npcs/{id}/export", post(export))
        .route("/api/npcs/{id}/memories", get(memories).delete(forget_all))
        .route("/api/npcs/{id}/memories/{memory_id}", axum::routing::delete(forget))
        .route("/api/import", post(import))
        .layer(middleware::from_fn_with_state(state.clone(), auth))
        .with_state(state)
}

/// Constant time, so the token does not leak through timing.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

async fn auth(State(api): State<Api>, req: Request, next: Next) -> std::result::Result<Response, StatusCode> {
    if let Some(token) = &api.token {
        let given = req
            .headers()
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .unwrap_or_default();
        if !same(given.as_bytes(), token.as_bytes()) {
            return Err(StatusCode::UNAUTHORIZED);
        }
    }
    Ok(next.run(req).await)
}

fn roster(api: &Api) -> (Vec<RosterNpc>, u32) {
    api.shared.board.roster.lock().unwrap().clone()
}

/// One of its NPCs, or 404.
fn mine(api: &Api, id: Uuid) -> Result<RosterNpc> {
    roster(api).0.into_iter().find(|n| n.id == id).ok_or_else(|| NpcError::NotFound(format!("NPC {id} of this client")))
}

async fn view(api: &Api, npc: &RosterNpc) -> Result<Value> {
    let store = &api.shared.store;
    let declared = store.declared().await?.into_iter().find(|(id, _)| *id == npc.id).map(|(_, d)| d);
    let named = api
        .defs
        .iter()
        .find(|d| d.npc.as_deref().is_some_and(|x| x == npc.id.to_string() || x == npc.name))
        .map(|d| d.name.clone());
    let role = store.assignment(npc.id).await?.map(|a| json!({ "role": a.role, "village": a.village, "slot": a.slot }));
    let state = api.shared.board.lives.lock().unwrap().get(&npc.id).cloned();
    let summary = state.as_ref().and_then(|s| crate::mind::promise::summary(s));
    Ok(json!({
        "id": npc.id,
        "name": npc.name,
        "mayPlay": npc.may_play,
        "playing": api.shared.board.playing.lock().unwrap().contains(&npc.id),
        "paused": store.paused().await?.contains(&npc.id),
        "definition": named.or(declared),
        "role": role,
        "status": state.as_ref().map(|s| s.status()),
        "goal": summary.as_ref().and_then(|s| s.goal.clone()),
        "doing": summary.as_ref().and_then(|s| s.doing.clone()),
    }))
}

async fn status(State(api): State<Api>) -> Result<Json<Value>> {
    let (npcs, max) = roster(&api);
    Ok(Json(json!({
        "gateway": {
            "urls": api.cfg.gateway_urls,
            "reachable": !api.shared.board.unreachable.load(std::sync::atomic::Ordering::Relaxed),
        },
        "npcs": { "held": npcs.len(), "max": max, "playing": api.shared.board.playing.lock().unwrap().len() },
        "paused": api.shared.store.paused().await?.len(),
        "definitions": api.defs.len(),
        "roles": api.shared.roles.is_some(),
        "population": api.cfg.population,
        "model": api.cfg.llm.enabled.then(|| api.cfg.llm.default_model.clone()),
    })))
}

async fn definitions(State(api): State<Api>) -> Json<Value> {
    let items: Vec<Value> = api
        .defs
        .iter()
        .map(|d| {
            json!({
                "name": d.name,
                "npc": d.npc,
                "count": d.npc.is_none().then(|| d.count.unwrap_or(1)),
                "mind": d.mind,
                "dialogues": d.dialogues,
                "actionProfile": d.action_profile,
            })
        })
        .collect();
    Json(json!({ "items": items }))
}

async fn list(State(api): State<Api>) -> Result<Json<Value>> {
    let (npcs, max) = roster(&api);
    let mut items = Vec::with_capacity(npcs.len());
    for n in &npcs {
        items.push(view(&api, n).await?);
    }
    Ok(Json(json!({ "items": items, "max": max })))
}

async fn one(State(api): State<Api>, Path(id): Path<Uuid>) -> Result<Json<Value>> {
    let npc = mine(&api, id)?;
    let mut v = view(&api, &npc).await?;
    let store = &api.shared.store;
    let state = api.shared.board.lives.lock().unwrap().get(&id).cloned();
    v["needs"] = json!(store.needs(id).await?);
    v["promises"] = json!(store.promises(id).await?);
    v["mind"] = json!(state.as_ref().and_then(|s| crate::mind::promise::summary(s)));
    v["knowledge"] = json!(state.as_ref().and_then(|s| crate::mind::knowledge::of(s)));
    Ok(Json(v))
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DeclareBody {
    #[serde(default)]
    first_name: Option<String>,
    #[serde(default)]
    last_name: Option<String>,
    #[serde(default)]
    planet: Option<String>,
    /// The definition it is played with; absent: a role, with role templates.
    #[serde(default)]
    definition: Option<String>,
}

fn known_definition(api: &Api, name: Option<&str>) -> Result<()> {
    match name {
        Some(d) if !api.defs.iter().any(|x| x.npc.is_none() && x.name == d) => {
            Err(NpcError::BadRequest(format!("no definition '{d}' without `npc` in this client")))
        }
        _ => Ok(()),
    }
}

/// A new NPC for this client's token.
async fn declare(State(api): State<Api>, Json(b): Json<DeclareBody>) -> Result<(StatusCode, Json<Value>)> {
    known_definition(&api, b.definition.as_deref())?;
    let mut m = manage::Manager::open(&api.cfg).await?;
    let npc = m.declare(Declaration { first_name: b.first_name, last_name: b.last_name, planet: b.planet }).await?;
    if let Some(d) = &b.definition {
        api.shared.store.declare(npc.id, d).await?;
    }
    api.shared.board.roster.lock().unwrap().0.push(npc.clone());
    api.shared.board.wake.notify_one();
    info!(npc = %npc.name, id = %npc.id, "declared from the client API");
    Ok((StatusCode::CREATED, Json(view(&api, &npc).await?)))
}

/// Let it go for good: the gateway deletes it, the client forgets it.
async fn release(State(api): State<Api>, Path(id): Path<Uuid>) -> Result<StatusCode> {
    mine(&api, id)?;
    manage::Manager::open(&api.cfg).await?.release(id).await?;
    api.shared.store.drop_npc(id).await?;
    api.shared.board.roster.lock().unwrap().0.retain(|n| n.id != id);
    api.shared.board.wake.notify_one();
    Ok(StatusCode::NO_CONTENT)
}

async fn set_paused(api: Api, id: Uuid, paused: bool) -> Result<Json<Value>> {
    let npc = mine(&api, id)?;
    api.shared.store.set_paused(id, paused).await?;
    api.shared.board.wake.notify_one();
    Ok(Json(view(&api, &npc).await?))
}

/// Out of game until resumed (its owner's choice; the gateway is not told).
async fn pause(State(api): State<Api>, Path(id): Path<Uuid>) -> Result<Json<Value>> {
    set_paused(api, id, true).await
}

async fn resume(State(api): State<Api>, Path(id): Path<Uuid>) -> Result<Json<Value>> {
    set_paused(api, id, false).await
}

/// The package another client imports (its transfer code inside, 15 min).
async fn export(State(api): State<Api>, Path(id): Path<Uuid>) -> Result<Json<Package>> {
    mine(&api, id)?;
    Ok(Json(super::export_package(&api.cfg, &api.shared.store, id).await?))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ImportBody {
    package: Package,
    #[serde(default)]
    definition: Option<String>,
}

/// Take an NPC another client exported.
async fn import(State(api): State<Api>, Json(b): Json<ImportBody>) -> Result<(StatusCode, Json<Value>)> {
    known_definition(&api, b.definition.as_deref())?;
    let npc = super::import_package(&api.cfg, &api.shared.store, &b.package, b.definition.as_deref()).await?;
    api.shared.board.roster.lock().unwrap().0.push(npc.clone());
    api.shared.board.wake.notify_one();
    Ok((StatusCode::CREATED, Json(view(&api, &npc).await?)))
}

#[derive(Debug, Default, Deserialize)]
struct MemoryQuery {
    filter: Option<String>,
    page: Option<String>,
}

async fn memories(State(api): State<Api>, Path(id): Path<Uuid>, Query(q): Query<MemoryQuery>) -> Result<Json<Value>> {
    mine(&api, id)?;
    let (items, next) = api.shared.store.list(id, q.filter.as_deref(), q.page.as_deref()).await?;
    Ok(Json(json!({ "items": items, "nextPage": next })))
}

async fn forget(State(api): State<Api>, Path((id, memory_id)): Path<(Uuid, String)>) -> Result<StatusCode> {
    mine(&api, id)?;
    match api.shared.store.forget(id, Some(&memory_id)).await? {
        0 => Err(NpcError::NotFound(format!("memory {memory_id}"))),
        _ => Ok(StatusCode::NO_CONTENT),
    }
}

async fn forget_all(State(api): State<Api>, Path(id): Path<Uuid>) -> Result<Json<Value>> {
    mine(&api, id)?;
    Ok(Json(json!({ "forgotten": api.shared.store.forget(id, None).await? })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beyond_this_machine_a_token_is_required() {
        let at = |b: &str, t: Option<&str>| ApiConfig { bind: b.parse().unwrap(), token: t.map(str::to_string) }.check();
        assert!(at("127.0.0.1:9500", None).is_ok());
        assert!(at("[::1]:9500", None).is_ok());
        assert!(at("0.0.0.0:9500", None).is_err());
        assert!(at("0.0.0.0:9500", Some("court")).is_err(), "too short");
        assert!(at("0.0.0.0:9500", Some("un-jeton-assez-long")).is_ok());
        assert!(same(b"abc", b"abc") && !same(b"abc", b"abd") && !same(b"abc", b"ab"));
    }
}
