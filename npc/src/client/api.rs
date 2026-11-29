//! The client's own API (`docs/NPC_CLIENT.md`, `client-openapi.yaml`): what its
//! owner sees and decides of the NPCs it plays, for a page in the browser. The
//! gateway's API is the admins'; this one is the client's owner's: declare an
//! NPC, let it go, pause it, hand it to another client, read its memory.
//!
//! On the loopback interface by default (`NPC_CLIENT_API_BIND`); a token
//! (`NPC_CLIENT_API_TOKEN`) is required as soon as it listens elsewhere.

mod mcp;

use std::{collections::HashMap, net::SocketAddr, sync::Arc};

use axum::{
    extract::{Path, Query, Request, State},
    http::{header, StatusCode},
    middleware::{self, Next},
    response::Response,
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use tracing::{info, warn};
use uuid::Uuid;

use super::{brain::Shared, definition::Definition, manage, store::Package, ClientConfig};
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

impl Api {
    /// The definitions it plays with now.
    fn defs(&self) -> Arc<Vec<Definition>> {
        Arc::clone(&self.shared.board.defs.read().unwrap())
    }
}

#[derive(Clone)]
struct Api {
    cfg: Arc<ClientConfig>,
    shared: Arc<Shared>,
    token: Option<Arc<str>>,
    /// Listening on this machine only: requests must say so (`local_only`).
    loopback: bool,
    /// The live view's tickets: a browser's event stream cannot send a header, so the page
    /// asks for a ticket (with its token) and gives it in the stream's address. Used once,
    /// within `TICKET_TTL`: the token itself never appears in an address.
    tickets: Tickets,
}

/// How long a live view's ticket may wait to be used.
const TICKET_TTL: std::time::Duration = std::time::Duration::from_secs(30);
/// Tickets kept at most (unused ones are dropped once expired).
const TICKETS_MAX: usize = 64;

#[derive(Clone, Default)]
struct Tickets(Arc<std::sync::Mutex<HashMap<String, std::time::Instant>>>);

impl Tickets {
    /// A new ticket, random (two v4 UUIDs: 244 random bits).
    fn issue(&self) -> String {
        let ticket = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        let now = std::time::Instant::now();
        let mut kept = self.0.lock().unwrap();
        kept.retain(|_, at| now.duration_since(*at) < TICKET_TTL);
        if kept.len() >= TICKETS_MAX {
            // The oldest goes: a page asking in a loop cannot grow the list.
            if let Some(oldest) = kept.iter().min_by_key(|(_, at)| **at).map(|(k, _)| k.clone()) {
                kept.remove(&oldest);
            }
        }
        kept.insert(ticket.clone(), now);
        ticket
    }

    /// The ticket was issued, has not expired, and is now used.
    fn redeem(&self, ticket: &str) -> bool {
        let issued = self.0.lock().unwrap().remove(ticket);
        issued.is_some_and(|at| at.elapsed() < TICKET_TTL)
    }
}

/// Serve the API until the client stops. A port already taken leaves the
/// client playing, without its API.
pub async fn serve(api: ApiConfig, cfg: Arc<ClientConfig>, shared: Arc<Shared>) {
    let state = Api {
        cfg,
        shared,
        token: api.token.map(Arc::from),
        loopback: api.bind.ip().is_loopback(),
        tickets: Tickets::default(),
    };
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

/// The studio's page (`npc/studio`, built into `studio/dist`): served as is,
/// every other path gets `index.html`. Built without it, the client serves a
/// line saying how to build it.
#[derive(rust_embed::Embed)]
#[folder = "studio/dist"]
#[allow_missing = true]
struct Page;

async fn page(uri: axum::http::Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let file = Page::get(path).map(|f| (f, path)).or_else(|| Page::get("index.html").map(|f| (f, "index.html")));
    match file {
        Some((f, name)) => Response::builder()
            .header(header::CONTENT_TYPE, f.metadata.mimetype())
            .header(
                header::CACHE_CONTROL,
                if name == "index.html" { "no-cache" } else { "public, max-age=31536000, immutable" },
            )
            .body(axum::body::Body::from(f.data.into_owned()))
            .unwrap_or_default(),
        None => Response::builder()
            .status(StatusCode::NOT_FOUND)
            .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
            .body(axum::body::Body::from(
                "Studio absent de ce client : `npm ci && npm run build` dans npc/studio, puis recompiler.",
            ))
            .unwrap_or_default(),
    }
}

// ─── First run ───────────────────────────────────────────────────────────────

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetupBody {
    gateway_url: String,
    key: String,
    /// A gateway on a self-signed certificate (development).
    #[serde(default)]
    insecure: bool,
    /// Kept in `npc-client.env` for the next starts; else for this run only.
    #[serde(default = "yes")]
    remember: bool,
}

fn yes() -> bool {
    true
}

/// Where the player's gateway and key are kept, beside the client's `config/`.
pub const SETTINGS_FILE: &str = "npc-client.env";

/// What the first run was given: the gateway, the key.
#[derive(Debug, Clone)]
pub struct Reached {
    pub gateway_url: String,
    pub key: String,
    pub insecure: bool,
    /// Kept in the settings file.
    pub remembered: bool,
}

/// The first run: no gateway yet. The studio asks for its address and the
/// player's key, checks them on the gateway and keeps them in `settings`
/// (`npc-client.env`); then this returns and the client starts. Same address
/// and protection as the API.
pub async fn setup(api: ApiConfig, settings: std::path::PathBuf) -> Result<Reached> {
    let (done, finished) = tokio::sync::oneshot::channel::<Reached>();
    let done = Arc::new(std::sync::Mutex::new(Some(done)));
    let loopback = api.bind.ip().is_loopback();
    let router = Router::new()
        .route("/api/status", get(|| async { Json(json!({ "setup": true })) }))
        .route(
            "/api/setup",
            post(move |Json(b): Json<SetupBody>| {
                let (done, settings) = (Arc::clone(&done), settings.clone());
                async move {
                    let url = b.gateway_url.trim().to_string();
                    let key = b.key.trim().to_string();
                    if !(url.starts_with("https://") || url.starts_with("wss://") || url.starts_with("ws://"))
                        || key.is_empty()
                    {
                        return Err(NpcError::BadRequest("an address (https://…, wss://…) and a key".into()));
                    }
                    let cfg = ClientConfig::reaching(vec![url.clone()], key.clone(), b.insecure);
                    let m = manage::Manager::open(&cfg).await?;
                    if b.remember {
                        let line = |k: &str, v: &str| format!("{k}={}\n", v.replace('\n', ""));
                        let text = line("NPC_GATEWAY_URL", &url)
                            + &line("NPC_GATEWAY_KEY", &key)
                            + &if b.insecure { line("NPC_GATEWAY_INSECURE", "1") } else { String::new() };
                        write_private(&settings, &text)?;
                    }
                    info!(npcs = m.npcs.len(), max = m.max, remembered = b.remember, "gateway reached");
                    if let Some(d) = done.lock().unwrap().take() {
                        let _ = d.send(Reached { gateway_url: url, key, insecure: b.insecure, remembered: b.remember });
                    }
                    Ok::<_, NpcError>(Json(json!({ "npcs": m.npcs.len(), "max": m.max })))
                }
            }),
        )
        .fallback(page)
        .layer(middleware::from_fn(move |req: Request, next: Next| async move {
            if loopback && !local_only(&req) {
                return Err(StatusCode::FORBIDDEN);
            }
            Ok(next.run(req).await)
        }));
    let listener =
        tokio::net::TcpListener::bind(api.bind).await.map_err(|e| NpcError::Config(format!("{}: {e}", api.bind)))?;
    info!(bind = %api.bind, "first run: waiting for the gateway's address and a key in the studio");
    let reached = Arc::new(std::sync::Mutex::new(None));
    let slot = Arc::clone(&reached);
    axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            if let Ok(r) = finished.await {
                *slot.lock().unwrap() = Some(r);
            }
            // The answer reaches the page before the port is let go.
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        })
        .await
        .map_err(|e| NpcError::Config(e.to_string()))?;
    let r = reached.lock().unwrap().take();
    r.ok_or_else(|| NpcError::Config("the first run stopped before a gateway was given".into()))
}

/// Settings readable by their owner only (they hold the key).
fn write_private(path: &std::path::Path, text: &str) -> Result<()> {
    std::fs::write(path, text)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

fn router(state: Api) -> Router {
    let api =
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
            .merge(studio(state.clone()))
            .merge(mcp::routes())
            .merge(super::operator::routes().with_state(super::operator::Operator {
                cfg: Arc::clone(&state.cfg),
                shared: Arc::clone(&state.shared),
            }))
            .layer(middleware::from_fn_with_state(state.clone(), auth))
            .with_state(state);
    // The page asks for nothing; the API behind it does.
    api.fallback(page)
}

/// Constant time, so the token does not leak through timing.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// On this machine, a request must be for this machine (`Host`) and, from a
/// browser, from the studio's own page (`Origin`): a web page cannot drive the
/// client by pointing a name of its own at 127.0.0.1 (DNS rebinding), nor send
/// it requests from elsewhere.
fn local_only(req: &Request) -> bool {
    let local = |host: &str| {
        let name = match host.strip_prefix('[') {
            Some(v6) => v6.split(']').next().unwrap_or_default(),
            None => host.split(':').next().unwrap_or_default(),
        };
        matches!(name, "localhost" | "127.0.0.1" | "::1")
    };
    let host = req.headers().get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or_default();
    if !local(host) {
        return false;
    }
    match req.headers().get(header::ORIGIN).and_then(|o| o.to_str().ok()) {
        None => true,
        Some(origin) => origin.strip_prefix("http://").or_else(|| origin.strip_prefix("https://")).is_some_and(local),
    }
}

async fn auth(State(api): State<Api>, req: Request, next: Next) -> std::result::Result<Response, StatusCode> {
    if api.loopback && !local_only(&req) {
        return Err(StatusCode::FORBIDDEN);
    }
    if let Some(token) = &api.token {
        // A browser's event stream cannot send a header: the live view gives a
        // ticket, asked for with the token, in its address.
        let ticket = (req.uri().path() == "/api/live")
            .then(|| req.uri().query())
            .flatten()
            .and_then(|q| q.split('&').find_map(|kv| kv.strip_prefix("ticket=")));
        if ticket.is_some_and(|t| api.tickets.redeem(t)) {
            return Ok(next.run(req).await);
        }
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
    let defs = api.defs();
    let declared_map: HashMap<Uuid, String> = declared.iter().map(|k| (npc.id, k.clone())).collect();
    let played = super::definition_for(&defs, npc, &declared_map);
    let role = store.assignment(npc.id).await?.map(|a| json!({ "role": a.role, "village": a.village, "slot": a.slot }));
    let state = api.shared.board.lives.lock().unwrap().get(&npc.id).cloned();
    let summary = state.as_ref().and_then(|s| crate::mind::promise::summary(s));
    Ok(json!({
        "id": npc.id,
        "name": npc.name,
        "mayPlay": npc.may_play,
        "playing": api.shared.board.playing.lock().unwrap().contains(&npc.id),
        "paused": store.paused().await?.contains(&npc.id),
        "definition": played.map(|d| d.key().to_string()).or(declared),
        "definitionName": played.map(|d| d.name.clone()),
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
        "definitions": api.defs().len(),
        "roles": api.shared.roles.is_some(),
        "population": api.cfg.population,
        "model": api.cfg.llm.enabled.then(|| api.cfg.llm.default_model.clone()),
        "remembered": std::path::Path::new(SETTINGS_FILE).exists(),
    })))
}

async fn definitions(State(api): State<Api>) -> Json<Value> {
    let items: Vec<Value> = api
        .defs()
        .iter()
        .map(|d| {
            json!({
                "key": d.key(),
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

/// The key of the definition named (by its key, or its name in game), one without `npc`.
fn known_definition(api: &Api, name: Option<&str>) -> Result<Option<String>> {
    let Some(d) = name else { return Ok(None) };
    api.defs()
        .iter()
        .find(|x| x.npc.is_none() && (x.key() == d || x.name == d))
        .map(|x| Some(x.key().to_string()))
        .ok_or_else(|| NpcError::BadRequest(format!("no definition '{d}' without `npc` in this client")))
}

/// A new NPC for this client's token.
async fn declare(State(api): State<Api>, Json(b): Json<DeclareBody>) -> Result<(StatusCode, Json<Value>)> {
    let definition = known_definition(&api, b.definition.as_deref())?;
    let mut m = manage::Manager::open(&api.cfg).await?;
    let npc = m.declare(Declaration { first_name: b.first_name, last_name: b.last_name, planet: b.planet }).await?;
    if let Some(d) = &definition {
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
    let definition = known_definition(&api, b.definition.as_deref())?;
    let npc = super::import_package(&api.cfg, &api.shared.store, &b.package, definition.as_deref()).await?;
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
        let at =
            |b: &str, t: Option<&str>| ApiConfig { bind: b.parse().unwrap(), token: t.map(str::to_string) }.check();
        assert!(at("127.0.0.1:9500", None).is_ok());
        assert!(at("[::1]:9500", None).is_ok());
        assert!(at("0.0.0.0:9500", None).is_err());
        assert!(at("0.0.0.0:9500", Some("court")).is_err(), "too short");
        assert!(at("0.0.0.0:9500", Some("un-jeton-assez-long")).is_ok());
        assert!(same(b"abc", b"abc") && !same(b"abc", b"abd") && !same(b"abc", b"ab"));
    }

    #[test]
    fn a_live_ticket_is_used_once_and_only_if_issued() {
        let tickets = Tickets::default();
        let t = tickets.issue();
        assert_eq!(t.len(), 64);
        assert!(!tickets.redeem("made-up"));
        assert!(tickets.redeem(&t));
        assert!(!tickets.redeem(&t), "used once");
        for _ in 0..(TICKETS_MAX + 10) {
            tickets.issue();
        }
        assert!(tickets.0.lock().unwrap().len() <= TICKETS_MAX);
    }

    #[test]
    fn on_this_machine_only_requests_for_it_from_its_page() {
        let req = |host: &str, origin: Option<&str>| {
            let mut b = Request::builder().uri("/api/status").header(header::HOST, host);
            if let Some(o) = origin {
                b = b.header(header::ORIGIN, o);
            }
            b.body(axum::body::Body::empty()).unwrap()
        };
        assert!(local_only(&req("127.0.0.1:9500", None)), "curl, an assistant");
        assert!(local_only(&req("localhost:9500", Some("http://localhost:9500"))), "the studio");
        assert!(local_only(&req("[::1]:9500", Some("http://[::1]:9500"))));
        assert!(local_only(&req("localhost:5173", Some("http://localhost:5173"))), "the studio in development");
        assert!(!local_only(&req("evil.example:9500", None)), "a name pointed at 127.0.0.1");
        assert!(!local_only(&req("127.0.0.1:9500", Some("https://evil.example"))), "another site's page");
        assert!(!local_only(&req("127.0.0.1.evil.example", None)));
    }
}

// ─── The studio: behaviours (`client::content`) ──────────────────────────────

fn studio(_: Api) -> Router<Api> {
    Router::new()
        .route("/api/content/{kind}", get(content_list))
        .route("/api/content/{kind}/import", post(content_import))
        .route("/api/content/{kind}/{name}", get(content_get).put(content_save).delete(content_delete))
        .route("/api/content/{kind}/{name}/history", get(content_history))
        .route("/api/content/{kind}/{name}/restore", post(content_restore))
        .route("/api/content/{kind}/{name}/export", get(content_export))
        .route("/api/dialogues/try", post(dialogue_try))
        .route("/api/minds/try", post(mind_try))
        .route("/api/minds/catalog", get(mind_catalog))
        .route("/api/definitions/catalog", get(definition_catalog))
        .route("/api/live", get(live))
        .route("/api/live/ticket", post(live_ticket))
        .route("/api/settings/forget", post(forget_settings))
}

use super::content::{self, Kind};

/// Who names `name` (a dialogue or a mind): the definitions and minds in play.
fn used_by(api: &Api, kind: Kind, name: &str) -> Vec<String> {
    let mut by: Vec<String> = Vec::new();
    match kind {
        Kind::Dialogue => {
            by.extend(
                api.defs()
                    .iter()
                    .filter(|d| d.dialogues.iter().any(|x| x == name))
                    .map(|d| format!("definition {}", d.name)),
            );
            by.extend(
                api.shared
                    .minds
                    .read()
                    .unwrap()
                    .iter()
                    .filter(|(_, m)| m.dialogues.iter().any(|x| x == name))
                    .map(|(n, _)| format!("mind {n}")),
            );
        }
        Kind::Mind => {
            by.extend(
                api.defs().iter().filter(|d| d.mind.as_deref() == Some(name)).map(|d| format!("definition {}", d.name)),
            );
            if api.shared.roles.is_some() && ["villager", "storekeeper"].contains(&name) {
                by.push(format!("role {name}"));
            }
        }
        Kind::Definition | Kind::Template => {}
    }
    by
}

/// What a behaviour names must be there: a definition's mind and dialogues, a mind's dialogues.
fn references(api: &Api, kind: Kind, yaml: &str) -> Result<()> {
    let (mind, dialogues) = match kind {
        Kind::Definition => {
            let d = Definition::parse(yaml)?;
            (d.mind, d.dialogues)
        }
        Kind::Mind => (None, crate::mind::Mind::parse(yaml)?.dialogues),
        // A template holds its own mind and dialogues.
        Kind::Dialogue | Kind::Template => return Ok(()),
    };
    if let Some(m) = mind.filter(|m| !api.shared.minds.read().unwrap().contains_key(m)) {
        return Err(NpcError::BadRequest(format!("no mind '{m}' in this client")));
    }
    let all = api.shared.dialogues.read().unwrap();
    match dialogues.iter().find(|d| !all.contains_key(*d)) {
        Some(d) => Err(NpcError::BadRequest(format!("no dialogue '{d}' in this client"))),
        None => Ok(()),
    }
}

async fn content_list(State(api): State<Api>, Path(kind): Path<String>) -> Result<Json<Value>> {
    let kind = Kind::parse(&kind)?;
    let own = api.shared.store.latest(kind.key()).await?;
    let templates = content::templates(&api.cfg, kind);
    let mut names: Vec<String> =
        templates.iter().map(|(n, _)| n.clone()).chain(own.iter().map(|v| v.name.clone())).collect();
    names.sort();
    names.dedup();
    let items: Vec<Value> = names
        .into_iter()
        .map(|n| {
            let mine = own.iter().find(|v| v.name == n);
            let template = templates.iter().any(|(t, _)| *t == n);
            let deleted = mine.is_some_and(|v| v.yaml.is_none());
            json!({
                "name": n,
                "template": template,
                "own": mine.filter(|_| !deleted).map(|v| json!({ "version": v.version, "at": v.at.format(&time::format_description::well_known::Rfc3339).ok() })),
                "usedBy": used_by(&api, kind, &n),
            })
        })
        .filter(|v| v["template"] == json!(true) || !v["own"].is_null())
        .collect();
    Ok(Json(json!({ "kind": kind, "items": items })))
}

#[derive(Debug, Default, Deserialize)]
struct VersionQuery {
    version: Option<i64>,
}

/// Its text (and, for a dialogue, its form for the canvas): the owner's
/// version, else its template.
async fn content_get(
    State(api): State<Api>,
    Path((kind, name)): Path<(String, String)>,
    Query(q): Query<VersionQuery>,
) -> Result<Json<Value>> {
    let kind = Kind::parse(&kind)?;
    let own = api.shared.store.version(kind.key(), &name, q.version).await?.filter(|v| v.yaml.is_some());
    let template = content::templates(&api.cfg, kind).into_iter().find(|(n, _)| *n == name).map(|(_, y)| y);
    let (yaml, version, from) = match (&own, &template) {
        (Some(v), _) => (v.yaml.clone().unwrap_or_default(), Some(v.version), "own"),
        (None, Some(t)) if q.version.is_none() => (t.clone(), None, "template"),
        _ => return Err(NpcError::NotFound(format!("{} '{name}'", kind.key()))),
    };
    // The form the studio edits: a dialogue as the client writes it; a mind or
    // a definition as its YAML tree.
    let form = match kind {
        Kind::Dialogue => serde_yaml::from_str::<crate::dialogue::DialogueFile>(&yaml).ok().map(|f| json!(f)),
        _ => serde_yaml::from_str::<Value>(&yaml).ok(),
    };
    Ok(Json(
        json!({ "kind": kind, "name": name, "from": from, "version": version, "template": template.is_some(), "yaml": yaml, "form": form }),
    ))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SaveBody {
    /// The text…
    #[serde(default)]
    yaml: Option<String>,
    /// …or its form, as the studio edits it.
    #[serde(default)]
    form: Option<Value>,
    #[serde(default)]
    note: Option<String>,
}

/// A form back to YAML: a dialogue through its own type (its fields in their
/// order), anything else as the tree it is.
fn form_to_yaml(kind: Kind, form: Value) -> Result<String> {
    Ok(match kind {
        Kind::Dialogue => {
            let f: crate::dialogue::DialogueFile =
                serde_json::from_value(form).map_err(|e| NpcError::BadRequest(format!("not a dialogue: {e}")))?;
            serde_yaml::to_string(&f)?
        }
        _ => serde_yaml::to_string(&form)?,
    })
}

async fn save(api: &Api, kind: Kind, name: &str, yaml: &str, note: Option<&str>) -> Result<i64> {
    if yaml.len() > crate::dialogue::MAX_BYTES {
        return Err(NpcError::BadRequest(format!("larger than {} bytes", crate::dialogue::MAX_BYTES)));
    }
    content::check(kind, name, yaml)?;
    references(api, kind, yaml)?;
    if kind == Kind::Definition {
        // Its name in game is one NPC's name: two characters cannot share it.
        let d = Definition::parse_as(yaml, name)?;
        if d.npc.is_none() && api.defs().iter().any(|o| o.npc.is_none() && o.key() != name && o.name == d.name) {
            return Err(NpcError::Conflict(format!("another character is already named '{}'", d.name)));
        }
    }
    let note = note.map(|n| n.chars().take(200).collect::<String>());
    let version = api.shared.store.save_version(kind.key(), name, Some(yaml), note.as_deref()).await?;
    content::apply(&api.shared, &api.cfg, kind, name, Some(yaml))?;
    if kind == Kind::Definition {
        // Its NPCs are declared and played at once, not at the next round.
        api.shared.board.wake.notify_one();
    }
    info!(kind = kind.key(), %name, version, "behaviour saved");
    Ok(version)
}

/// A new version, checked first: an invalid one is never kept nor played.
async fn content_save(
    State(api): State<Api>,
    Path((kind, name)): Path<(String, String)>,
    Json(b): Json<SaveBody>,
) -> Result<Json<Value>> {
    let kind = Kind::parse(&kind)?;
    let yaml = match (b.yaml, b.form) {
        (Some(y), None) => y,
        (None, Some(f)) => form_to_yaml(kind, f)?,
        _ => return Err(NpcError::BadRequest("`yaml` or `form`".into())),
    };
    let version = save(&api, kind, &name, &yaml, b.note.as_deref()).await?;
    Ok(Json(json!({ "name": name, "version": version })))
}

/// The owner's version goes (its history stays); its template, if any, is back.
async fn content_delete(State(api): State<Api>, Path((kind, name)): Path<(String, String)>) -> Result<StatusCode> {
    let kind = Kind::parse(&kind)?;
    let own = api.shared.store.version(kind.key(), &name, None).await?.filter(|v| v.yaml.is_some());
    if own.is_none() {
        return Err(NpcError::NotFound(format!("{} '{name}' of yours", kind.key())));
    }
    let template = content::templates(&api.cfg, kind).iter().any(|(n, _)| *n == name);
    let users = used_by(&api, kind, &name);
    if !template && !users.is_empty() {
        return Err(NpcError::Conflict(format!("still used by: {}", users.join(", "))));
    }
    api.shared.store.save_version(kind.key(), &name, None, Some("deleted")).await?;
    content::apply(&api.shared, &api.cfg, kind, &name, None)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn content_history(State(api): State<Api>, Path((kind, name)): Path<(String, String)>) -> Result<Json<Value>> {
    let kind = Kind::parse(&kind)?;
    let items: Vec<Value> = api
        .shared
        .store
        .history(kind.key(), &name)
        .await?
        .into_iter()
        .map(|v| json!({ "version": v.version, "at": v.at.format(&time::format_description::well_known::Rfc3339).ok(), "note": v.note, "deleted": v.yaml.is_none() }))
        .collect();
    Ok(Json(json!({ "items": items })))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RestoreBody {
    version: i64,
}

/// An old version comes back, as a new one.
async fn content_restore(
    State(api): State<Api>,
    Path((kind, name)): Path<(String, String)>,
    Json(b): Json<RestoreBody>,
) -> Result<Json<Value>> {
    let kind = Kind::parse(&kind)?;
    let old = api
        .shared
        .store
        .version(kind.key(), &name, Some(b.version))
        .await?
        .and_then(|v| v.yaml)
        .ok_or_else(|| NpcError::NotFound(format!("version {} of '{name}'", b.version)))?;
    let version = save(&api, kind, &name, &old, Some(&format!("version {} restored", b.version))).await?;
    Ok(Json(json!({ "name": name, "version": version })))
}

/// The YAML, as a file to share.
async fn content_export(State(api): State<Api>, Path((kind, name)): Path<(String, String)>) -> Result<Response> {
    let Json(v) = content_get(State(api), Path((kind.clone(), name.clone())), Query(VersionQuery::default())).await?;
    let yaml = v["yaml"].as_str().unwrap_or_default().to_string();
    Response::builder()
        .header(header::CONTENT_TYPE, "application/yaml; charset=utf-8")
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{}-{name}.yaml\"", Kind::parse(&kind)?.key()),
        )
        .body(axum::body::Body::from(yaml))
        .map_err(|e| NpcError::Config(e.to_string()))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ImportContent {
    yaml: String,
    /// A mind's or a definition's name; a dialogue's is its id.
    #[serde(default)]
    name: Option<String>,
}

/// A behaviour someone shared: kept as a new version of the owner's.
async fn content_import(
    State(api): State<Api>,
    Path(kind): Path<String>,
    Json(b): Json<ImportContent>,
) -> Result<(StatusCode, Json<Value>)> {
    let kind = Kind::parse(&kind)?;
    let name = match (kind, b.name) {
        (_, Some(n)) => n,
        (Kind::Dialogue, None) => crate::dialogue::Dialogue::parse(&b.yaml)?.id,
        (Kind::Definition, None) => Definition::parse(&b.yaml)?.name.replace(' ', "_"),
        (Kind::Mind | Kind::Template, None) => {
            return Err(NpcError::BadRequest(format!("a {} needs a `name`", kind.key())))
        }
    };
    let version = save(&api, kind, &name, &b.yaml, Some("imported")).await?;
    Ok((StatusCode::CREATED, Json(json!({ "name": name, "version": version }))))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TryLine {
    text: String,
    /// When words do not tell: the meaning the model would pick (an index
    /// among `intents`); absent, as without a model.
    #[serde(default)]
    pick: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TryBody {
    dialogue: crate::dialogue::DialogueFile,
    lines: Vec<TryLine>,
    /// The NPC's facts the conditions read (`need.hunger`, `has.quete`…).
    #[serde(default)]
    facts: std::collections::HashMap<String, f64>,
}

/// Play a dialogue with lines a player would type, without the game: what the
/// NPC says (or the brief its model gets), the facts set, where it ends.
async fn dialogue_try(Json(b): Json<TryBody>) -> Result<Json<Value>> {
    use crate::dialogue::{Dialogues, Line, Outcome};
    if b.lines.len() > 50 {
        return Err(NpcError::BadRequest("at most 50 lines".into()));
    }
    let d = crate::dialogue::Dialogue::from_file(b.dialogue)?;
    let mut talks = Dialogues::new(vec![d]);
    let mut facts = b.facts;
    let now = std::time::Instant::now();
    let mut out = Vec::new();
    for l in &b.lines {
        let mut outcome = talks.heard("joueur", &l.text, now, &facts);
        let mut intents = None;
        if let Outcome::Ask { intents: i } = &outcome {
            intents = Some(i.clone());
            outcome = talks.resolve("joueur", l.pick.filter(|p| *p < i.len()), now);
        }
        let step = match outcome {
            Outcome::None => json!({ "player": l.text, "intents": intents, "npc": null }),
            Outcome::Reply { node, line, effects, ended, .. } => {
                for (k, v) in &effects {
                    let n = v.as_f64().or_else(|| v.as_bool().map(|b| if b { 1.0 } else { 0.0 })).unwrap_or(1.0);
                    facts.insert(k.clone(), n);
                }
                let (say, brief) = match line {
                    Line::Exact(s) => (Some(s), None),
                    Line::Brief { brief, facts, fallback } => {
                        (fallback, Some(json!({ "brief": brief, "facts": facts })))
                    }
                };
                json!({
                    "player": l.text,
                    "intents": intents,
                    "npc": { "node": node, "say": say, "brief": brief, "ended": ended },
                    "effects": effects.iter().map(|(k, v)| (k.clone(), json!(v))).collect::<serde_json::Map<String, Value>>(),
                })
            }
            Outcome::Ask { .. } => json!({ "player": l.text, "intents": intents, "npc": null }),
        };
        out.push(step);
    }
    Ok(Json(json!({ "steps": out, "facts": facts })))
}

/// Forget the kept gateway and key (`npc-client.env`), then stop: started again, the
/// client asks for them in its studio.
async fn forget_settings() -> Result<Json<Value>> {
    let path = std::path::Path::new(SETTINGS_FILE);
    let was = path.exists();
    if was {
        std::fs::remove_file(path).map_err(|e| NpcError::Config(format!("{SETTINGS_FILE}: {e}")))?;
    }
    info!(forgotten = was, "gateway and key forgotten; the client stops");
    tokio::spawn(async {
        // The answer reaches the page first.
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        std::process::exit(0);
    });
    Ok(Json(json!({ "forgotten": was, "stopping": true })))
}

/// A ticket for the live view's address (`/api/live?ticket=…`), used once within 30 s.
async fn live_ticket(State(api): State<Api>) -> Json<Value> {
    Json(json!({ "ticket": api.tickets.issue(), "expiresIn": TICKET_TTL.as_secs() }))
}

/// What the Hub shows, every second (server-sent events).
async fn live(
    State(api): State<Api>,
) -> axum::response::sse::Sse<
    impl futures_util::Stream<Item = std::result::Result<axum::response::sse::Event, std::convert::Infallible>>,
> {
    use axum::response::sse::{Event, KeepAlive, Sse};
    let stream = futures_util::stream::unfold(api, |api| async move {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        let data = match list(State(api.clone())).await {
            Ok(Json(v)) => v,
            Err(e) => json!({ "error": e.to_string() }),
        };
        Some((Ok(Event::default().event("npcs").data(data.to_string())), api))
    });
    Sse::new(stream).keep_alive(KeepAlive::default())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MindTry {
    /// The mind: saved (`name`), or as being edited (`form` or `yaml`).
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    form: Option<Value>,
    #[serde(default)]
    yaml: Option<String>,
    /// The situation: `need.hunger`, `trait.sociable`, `nearby.npc`, `hour`…
    #[serde(default)]
    inputs: std::collections::HashMap<String, f64>,
    /// What happens, for its rules: `{ hears: "…" }`, `{ meets: player | npc }`.
    #[serde(default)]
    event: Option<crate::mind::bench::Event>,
}

/// In this situation, how each goal scores and why, which one wins, the plan.
async fn mind_try(State(api): State<Api>, Json(b): Json<MindTry>) -> Result<Json<Value>> {
    let yaml = match (b.form, b.yaml, b.name) {
        (Some(f), _, _) => form_to_yaml(Kind::Mind, f)?,
        (None, Some(y), _) => y,
        (None, None, Some(n)) => {
            let Json(v) = content_get(State(api), Path(("minds".into(), n)), Query(VersionQuery::default())).await?;
            v["yaml"].as_str().unwrap_or_default().to_string()
        }
        _ => return Err(NpcError::BadRequest("`name`, `form` or `yaml`".into())),
    };
    let mind = crate::mind::Mind::parse(&yaml)?;
    Ok(Json(json!(crate::mind::bench::run_with(&mind, &b.inputs, &b.event.unwrap_or_default()))))
}

/// What a mind may be made of, for the studio's lists.
async fn mind_catalog(State(api): State<Api>) -> Json<Value> {
    let spec = crate::npc::spec::NpcSpec::bare("", "");
    let actions: Vec<&str> = crate::actions::ActionRegistry::catalogue(&spec, None).iter().map(|a| a.name()).collect();
    let mut dialogues: Vec<String> = api.shared.dialogues.read().unwrap().keys().cloned().collect();
    dialogues.sort();
    Json(json!({
        "inputs": [
            { "prefix": "need", "named": true, "label": "un besoin (0 à 100)" },
            { "prefix": "trait", "named": true, "label": "un trait de caractère (0 à 1)" },
            { "prefix": "nearby", "named": true, "label": "quelqu'un est près (npc, player)", "names": ["npc", "player"] },
            { "prefix": "invited", "named": false, "label": "un autre PNJ vient lui parler" },
            { "prefix": "hour", "named": false, "label": "l'heure de sa planète" },
            { "prefix": "shift", "named": true, "label": "son emploi du temps dit…", "names": ["work", "transmission", "meal", "mandatory", "off"] },
            { "prefix": "at", "named": true, "label": "il est à un lieu" },
            { "prefix": "role", "named": true, "label": "il a ce rôle" },
            { "prefix": "has", "named": true, "label": "un fait (posé par un dialogue, une étape)" },
            { "prefix": "want", "named": true, "label": "il a promis ce but" },
            { "prefix": "money", "named": false, "label": "son argent" },
            { "prefix": "owns", "named": true, "label": "il possède ce bien" },
        ],
        "curves": ["bool", "not", "linear", "inverse", "logistic", "threshold"],
        "primitives": ["walk_to", "wait", "stroll", "meet", "chat", "action", "routine", "achieve"],
        "actions": actions,
        "dialogues": dialogues,
    }))
}

/// What a definition may be made of, for the studio's lists. The model
/// servers are named, never their keys.
async fn definition_catalog(State(api): State<Api>) -> Json<Value> {
    let mut minds: Vec<String> = api.shared.minds.read().unwrap().keys().cloned().collect();
    minds.sort();
    let mut dialogues: Vec<String> = api.shared.dialogues.read().unwrap().keys().cloned().collect();
    dialogues.sort();
    let mut places: Vec<&str> = crate::llm::geography::place_names().collect();
    places.sort();
    places.dedup();
    let llm = &api.cfg.llm;
    Json(json!({
        "actions": super::definition::ACTIONS,
        "tools": crate::llm::ToolKind::ALL.iter().map(|t| t.name()).collect::<Vec<_>>(),
        "places": places,
        "minds": minds,
        "dialogues": dialogues,
        "model": {
            "enabled": llm.enabled,
            "default": llm.default_model,
            "providers": std::iter::once(crate::llm::DEFAULT_PROVIDER.to_string()).chain(llm.providers.keys().cloned()).collect::<Vec<_>>(),
        },
        "scheduleLetters": { "T": "travail", "t": "relève", "r": "repas", "a": "activités obligatoires", ".": "repos", "l": "loisirs" },
    }))
}
