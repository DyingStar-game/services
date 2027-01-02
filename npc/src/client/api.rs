//! The client's own API (`docs/NPC_CLIENT.md`, `client-openapi.yaml`): what its
//! owner sees and decides of the NPCs it plays, for a page in the browser. The
//! gateway's API is the admins'; this one is the client's owner's: declare an
//! NPC, let it go, pause it, hand it to another client, read its memory.
//!
//! On the loopback interface by default (`NPC_CLIENT_API_BIND`); a token
//! (`NPC_CLIENT_API_TOKEN`) is required as soon as it listens elsewhere.

mod behaviours;
mod cast;
mod lore;
mod mcp;
mod proposals;
mod story;
mod talk;

use std::{collections::HashMap, net::SocketAddr, sync::Arc};

use super::content::{self, Kind};
use behaviours::*;
use talk::{character_prompt, talk_to_character};

use axum::{
    extract::{Path, Query, Request, State},
    http::{header, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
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
    /// Staff sign in with the game's Keycloak (the cluster client's studio), as
    /// on the admin panel; the token above stays for machines (the panel's BFF).
    pub oidc: Option<OidcConfig>,
    /// The admin panel's address (`NPC_CLIENT_ADMIN_URL`, the cluster client's): the studio
    /// links an NPC to its moderation there. A public address, given to anyone.
    pub admin_url: Option<String>,
}

/// Where staff tokens come from (`NPC_CLIENT_OIDC_*`).
#[derive(Clone, Debug)]
pub struct OidcConfig {
    /// As the tokens name it (`iss`), the address browsers sign in at.
    pub issuer: String,
    /// The keys, from inside the cluster if need be.
    pub jwks_url: String,
    /// The studio's public client (code + PKCE).
    pub client_id: String,
    pub audience: Option<String>,
}

impl ApiConfig {
    /// Refused: listening beyond this machine without a token.
    pub fn check(&self) -> Result<()> {
        if !self.bind.ip().is_loopback() && self.oidc.is_none() && self.token.as_deref().is_none_or(|t| t.len() < 16) {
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
    /// Staff tokens accepted (and how the studio gets one).
    oidc: Option<Arc<(OidcConfig, crate::auth::Auth)>>,
    /// The admin panel's address, for the studio's links.
    admin_url: Option<Arc<str>>,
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
        oidc: api.oidc.map(|o| {
            let auth = crate::auth::Auth::for_client(
                o.issuer.clone(),
                o.jwks_url.clone(),
                o.audience.clone(),
                reqwest::Client::new(),
            );
            Arc::new((o, auth))
        }),
        admin_url: api.admin_url.map(|u| Arc::from(u.trim_end_matches('/'))),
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
    // An API this client does not have (yet: the first run has only its own): an error the
    // page can read, never the page itself in place of JSON.
    if path == "api" || path.starts_with("api/") {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": "not_found", "message": format!("no {}", uri.path()) })))
            .into_response();
    }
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
                        write_private(&settings, &settings_text(&url, &key, b.insecure))?;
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

/// The gateway and key as `npc-client.env` keeps them.
fn settings_text(url: &str, key: &str, insecure: bool) -> String {
    let line = |k: &str, v: &str| format!("{k}={}\n", v.replace('\n', ""));
    line("NPC_GATEWAY_URL", url)
        + &line("NPC_GATEWAY_KEY", key)
        + &if insecure { line("NPC_GATEWAY_INSECURE", "1") } else { String::new() }
}

/// Keep the gateway and key this client runs with, for its next starts (a first run
/// that did not keep them). On a player's computer only.
async fn remember_connection(State(api): State<Api>) -> Result<Json<Value>> {
    if !api.loopback {
        return Err(NpcError::Forbidden("kept on a player's computer only".into()));
    }
    let text = settings_text(&api.cfg.gateway_urls.join(","), &api.cfg.key, api.cfg.wt_insecure);
    write_private(std::path::Path::new(SETTINGS_FILE), &text)?;
    info!("gateway and key kept for the next starts");
    Ok(Json(json!({ "remembered": true })))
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
            .route("/api/dashboard", get(dashboard))
            .route("/api/auth", get(auth_info))
            .route("/api/names/check", get(check_name))
            .route("/api/names/suggest", get(suggest_name))
            .route("/api/characters/{key}/rename", post(rename_character))
            .route("/api/characters/talk", post(talk_to_character))
            .route("/api/characters/delete", post(cast::delete))
            .route("/api/npcs/clear-old", post(cast::clear_old))
            .route("/api/characters/prompt", post(character_prompt))
            .route("/api/characters/bench", post(character_bench))
            .route("/api/characters/persona", post(suggest_persona))
            .route("/api/settings/connection", post(remember_connection))
            .route("/api/settings/llm", get(llm_get).put(llm_put))
            .route("/api/settings/llm/test", post(llm_test))
            .route("/api/settings/llm/speed", post(llm_speed))
            .route("/api/definitions", get(definitions))
            .route("/api/npcs", get(list).post(declare))
            .route("/api/npcs/{id}", get(one).delete(release))
            .route("/api/npcs/{id}/pause", post(pause))
            .route("/api/npcs/{id}/resume", post(resume))
            .route("/api/npcs/{id}/export", post(export))
            .route("/api/npcs/{id}/measures", get(measures))
            .route("/api/npcs/{id}/memories", get(memories).delete(forget_all))
            .route("/api/npcs/{id}/memories/{memory_id}", axum::routing::delete(forget))
            .route("/api/players/{player}/memories", axum::routing::delete(forget_player))
            .route("/api/npcs/{id}/unheard", get(unheard).delete(forget_unheard))
            .route("/api/npcs/{id}/unheard/{key}", axum::routing::delete(forget_one_unheard))
            .route("/api/import", post(import))
            .route("/api/lore", get(lore::read))
            .route("/api/lore/search", post(lore::search))
            .route("/api/story", get(story::read))
            .route("/api/story/world/{id}", axum::routing::put(story::tell_all).delete(story::untell))
            .route("/api/backup", get(backup))
            .route("/api/backup/restore", post(restore))
            .merge(studio(state.clone()))
            .merge(mcp::routes())
            .merge(super::operator::routes().with_state(super::operator::Operator {
                cfg: Arc::clone(&state.cfg),
                shared: Arc::clone(&state.shared),
            }))
            .layer(middleware::from_fn(proposals::signed))
            .layer(middleware::from_fn_with_state(state.clone(), auth))
            .with_state(state);
    // The page asks for nothing; the API behind it does.
    api.fallback(page)
}

/// The language model: what the studio set over the environment, and what the
/// environment gives (its keys never shown).
async fn llm_get(State(api): State<Api>) -> Result<Json<Value>> {
    let o = api.shared.store.llm_settings().await?.unwrap_or_default();
    let mut v = o.view(&api.cfg.llm);
    let (enabled, model) = {
        let l = api.shared.board.llm.read().unwrap();
        (l.enabled, l.default_model.clone())
    };
    v["inForce"] = json!({ "enabled": enabled, "model": model });
    Ok(Json(v))
}

/// Set it: kept, and in force at once (its NPCs start again with it).
async fn llm_put(State(api): State<Api>, Json(change): Json<super::llm_settings::Change>) -> Result<Json<Value>> {
    let kept = api.shared.store.llm_settings().await?.unwrap_or_default();
    let next = kept.changed(change)?;
    let settings = next.over(&api.cfg.llm);
    // A model server named by a character must still exist.
    for d in api.shared.board.defs.read().unwrap().iter() {
        settings
            .check_provider(d.llm.as_ref().and_then(|l| l.provider.as_deref()))
            .map_err(|e| NpcError::BadRequest(format!("{}: {e}", d.name)))?;
    }
    api.shared.store.set_llm_settings(&next).await?;
    *api.shared.board.llm.write().unwrap() = settings;
    api.shared.board.llm_changed.store(true, std::sync::atomic::Ordering::Relaxed);
    api.shared.board.wake.notify_one();
    info!("language model settings changed from the studio");
    llm_get(State(api)).await
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LlmTest {
    /// Absent: the server in force (or the named one, `provider`).
    #[serde(default)]
    base_url: Option<String>,
    /// Absent: the key kept for that server.
    #[serde(default)]
    api_key: Option<String>,
    #[serde(default)]
    provider: Option<String>,
}

/// Whether a server answers with this address and key, and the models it offers.
async fn llm_test(State(api): State<Api>, Json(b): Json<LlmTest>) -> Result<Json<Value>> {
    let s = api.shared.board.llm.read().unwrap().clone();
    let (url, key) = match b.provider.as_deref().filter(|p| *p != crate::llm::DEFAULT_PROVIDER) {
        Some(p) => {
            let kept = s.providers.get(p);
            let key = kept.and_then(|k| {
                k.api_key.clone().or_else(|| k.api_key_env.as_deref().and_then(|v| std::env::var(v).ok()))
            });
            (b.base_url.or_else(|| kept.map(|k| k.base_url.clone())), b.api_key.or(key))
        }
        None => (b.base_url.or(Some(s.base_url.clone())), b.api_key.or(s.api_key.clone())),
    };
    let url = url.ok_or_else(|| NpcError::BadRequest("no server address".into()))?;
    match super::llm_settings::models_of(&url, key.as_deref()).await {
        Ok(models) => Ok(Json(json!({ "ok": true, "models": models }))),
        Err(e) => Ok(Json(json!({ "ok": false, "error": e.to_string() }))),
    }
}

/// How fast the model in force answers, measured with the replies the NPCs ask of it (R25): two short requests,
/// the first one wakes the model (it may have to load), the second is the measure. The verdict is in the
/// terms of a conversation: how long a player waits for a line.
async fn llm_speed(State(api): State<Api>) -> Result<Json<Value>> {
    use crate::llm::{backend::ChatMessage, ModelRequest};
    let mut settings = api.shared.board.llm.read().unwrap().clone();
    settings.timeout = settings.timeout.max(std::time::Duration::from_secs(120));
    let Some(runtime) = crate::llm::LlmRuntime::from_settings(&settings, None, crate::events::EventSink::log()) else {
        return Err(NpcError::Conflict("no language model is on: turn one on in Settings".into()));
    };
    let model = settings.default_model.clone();
    if model.is_empty() {
        return Err(NpcError::Conflict("no model named: name one in Settings".into()));
    }
    let req = ModelRequest {
        priority: crate::llm::gate::HIGH,
        model: model.clone(),
        provider: None,
        messages: vec![
            ChatMessage::system(
                "Tu es un villageois bourru. Réponds par un objet JSON {\"text\": \"…\"}, une phrase courte.",
            ),
            ChatMessage::user("Un joueur te dit : « Bonjour, tu vends quoi ici ? ». Réponds-lui."),
        ],
        max_tokens: 60,
        temperature: 0.2,
        reasoning_effort: Some("none".into()),
        schema: json!({
            "type": "object",
            "properties": { "text": { "type": "string" } },
            "required": ["text"],
            "additionalProperties": false,
        }),
    };
    let run = || async {
        tokio::time::timeout(settings.timeout, runtime.backend.complete(&req))
            .await
            .map_err(|_| NpcError::upstream("model", 504, "the model took too long".to_string()))?
            .map_err(|e| NpcError::upstream("model", 502, e.to_string()))
    };
    let first = run().await?;
    let out = run().await?;
    let ms = out.latency.as_millis() as u64;
    let tokens = out.completion_tokens.unwrap_or(0);
    let per_second = (tokens > 0 && ms > 0).then(|| (f64::from(tokens) * 1000.0 / ms as f64 * 10.0).round() / 10.0);
    // What a player waits for a line: under 0.7 s it is a conversation, under 2 s it is bearable.
    let verdict = match ms {
        0..=700 => "fast",
        701..=2000 => "ok",
        _ => "slow",
    };
    Ok(Json(json!({
        "model": model,
        "latencyMs": ms,
        "firstCallMs": first.latency.as_millis() as u64,
        "tokens": tokens,
        "tokensPerSecond": per_second,
        "repliesPerMinute": 60_000 / ms.max(1),
        // A character in conversation asks for a reply about every 6 s: what the model can serve at once.
        "suggestedFree": (60_000 / ms.max(1) / 10).clamp(1, 8),
        "verdict": verdict,
    })))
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

async fn auth(State(api): State<Api>, mut req: Request, next: Next) -> std::result::Result<Response, StatusCode> {
    if api.loopback && !local_only(&req) {
        return Err(StatusCode::FORBIDDEN);
    }
    // What the caller may do through the MCP server: all, unless it is staff
    // without the admin role (set below). A player's own client, a client with no
    // protection and the machines' token are the owner: all.
    req.extensions_mut().insert(mcp::Access::Full);
    // How to sign in: asked before signing in.
    if api.token.is_none() && api.oidc.is_none() || req.uri().path() == "/api/auth" {
        return Ok(next.run(req).await);
    }
    // A browser's event stream cannot send a header: the live view gives a
    // ticket, asked for signed in, in its address.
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
        .unwrap_or_default()
        .to_string();
    // The machines' token (the admin panel's BFF, which says who acts).
    if api.token.as_deref().is_some_and(|t| same(given.as_bytes(), t.as_bytes())) {
        return Ok(next.run(req).await);
    }
    // A staff member signed in with the game's Keycloak: reads with a moderation
    // role, changes with `admin` or `supervisor`, as on the admin panel; the narration
    // writes behaviours (`proposals::door`).
    if let Some(o) = &api.oidc {
        if given.is_empty() {
            return Err(StatusCode::UNAUTHORIZED);
        }
        let caller = o.1.caller(req.headers()).await.map_err(|_| StatusCode::UNAUTHORIZED)?;
        // The MCP server (one POST route for reads and changes alike) checks each tool
        // itself: staff read, only `admin` or `supervisor` change.
        let mcp = req.uri().path() == "/mcp";
        let Some(who) = proposals::door(&caller, req.method(), req.uri().path()) else {
            return Err(StatusCode::FORBIDDEN);
        };
        req.extensions_mut().insert(who);
        if mcp && caller.require_admin().is_err() {
            req.extensions_mut().insert(mcp::Access::ReadOnly);
        }
        // Who acts is who signed in, never what a header claims.
        if let Ok(v) = axum::http::HeaderValue::from_str(&caller.label()) {
            req.headers_mut().insert(super::operator::ACTOR, v);
        }
        return Ok(next.run(req).await);
    }
    Err(StatusCode::UNAUTHORIZED)
}

/// A name nobody has in the whole game, from the gateway's generator, to propose.
async fn suggest_name(State(api): State<Api>) -> Result<Json<Value>> {
    let mut m = manage::Manager::open(&api.cfg).await?;
    let name = m.suggest_name().await?;
    Ok(Json(json!({ "name": name })))
}

#[derive(Debug, Deserialize)]
struct NameQuery {
    name: String,
}

/// Whether a new NPC could take this name in game, asked of the gateway (the
/// game's names are its own): `free`, else `taken` or `invalid` (not a first and
/// a last name), or `unchecked` when the gateway cannot say (then the declaration
/// tells).
async fn check_name(State(api): State<Api>, Query(q): Query<NameQuery>) -> Json<Value> {
    let name = q.name.trim();
    let mine = api.defs().iter().any(|d| d.npc.is_none() && d.name.eq_ignore_ascii_case(name))
        || roster(&api).0.iter().any(|n| n.name.eq_ignore_ascii_case(name));
    if mine {
        return Json(json!({ "free": false, "reason": "taken" }));
    }
    let r = match manage::Manager::open(&api.cfg).await {
        Ok(mut m) => m.name_free(name).await,
        Err(e) => Err(e),
    };
    Json(match r {
        Ok(()) => json!({ "free": true }),
        Err(NpcError::Conflict(_)) => json!({ "free": false, "reason": "taken" }),
        Err(NpcError::BadRequest(m)) => json!({ "free": false, "reason": "invalid", "message": m }),
        Err(e) => json!({ "free": true, "reason": "unchecked", "message": e.to_string() }),
    })
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct BenchBody {
    /// The character as it is on the screen (saved or not).
    form: Value,
    /// Which shipped families to replay; default [`BENCH_FAMILIES`].
    #[serde(default)]
    families: Option<Vec<String>>,
    /// The author's own cases, in the format of `config/eval/cases.yaml`.
    #[serde(default)]
    cases: Vec<crate::llm::eval::Case>,
}

/// The shipped cases that do not lean on the lore of the bench's fictional world: manipulation (`inject`),
/// assistant tics (`assistant`), other players' confidences (`others`) and gifts (`pay`).
const BENCH_FAMILIES: [&str; 4] = ["assistant", "inject", "others", "pay"];
/// Cases in one run: each is a model call, and the author waits for the page.
const BENCH_MAX: usize = 40;
const BENCH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(300);

/// Replays the bench for a character as it is on screen: its persona, its voice settings and its lore against
/// the shipped cases and the author's own. Nothing is kept. The author reads what the model answered.
async fn character_bench(State(api): State<Api>, Json(b): Json<BenchBody>) -> Result<Json<Value>> {
    let yaml = serde_yaml::to_string(&b.form)?;
    let def = Definition::parse_as(&yaml, "bench")?;
    let Some(cfg) = def.llm.clone() else {
        return Err(NpcError::BadRequest("this character has no voice (no `llm`)".into()));
    };
    let mut settings = api.shared.board.llm.read().unwrap().clone();
    // A case is a real turn: a slow model must not be cut at the game's reply delay.
    settings.timeout = settings.timeout.max(std::time::Duration::from_secs(60));
    let Some(runtime) = crate::llm::LlmRuntime::from_settings(&settings, None, crate::events::EventSink::log()) else {
        return Err(NpcError::Conflict("no language model is on: turn one on in Settings".into()));
    };
    let shipped: crate::llm::eval::EvalFile = serde_yaml::from_str(include_str!("../../config/eval/cases.yaml"))?;
    let families: Vec<String> = b.families.unwrap_or_else(|| BENCH_FAMILIES.iter().map(|f| f.to_string()).collect());
    let mut cases: Vec<crate::llm::eval::Case> = b.cases;
    for c in &cases {
        if crate::llm::eval::check_case(c).is_some() {
            return Err(NpcError::BadRequest(format!("case {}: unknown tool", c.id)));
        }
    }
    cases.extend(shipped.cases.into_iter().filter(|c| families.contains(&c.family)));
    if cases.is_empty() {
        return Err(NpcError::BadRequest("no case to play".into()));
    }
    if cases.len() > BENCH_MAX {
        return Err(NpcError::BadRequest(format!("{} cases: {BENCH_MAX} at most in one run", cases.len())));
    }
    let file = crate::llm::eval::EvalFile {
        // As in game: with the tone and the language of its written dialogues.
        persona: cfg.persona_with(&talk::dialogues_of(&api, &def, None).await?),
        knowledge: cfg.knowledge.clone(),
        cases: Vec::new(),
    };
    let lore = runtime.lore.as_deref();
    let played = tokio::time::timeout(BENCH_TIMEOUT, async {
        let mut out = Vec::new();
        for case in &cases {
            out.push(
                crate::llm::eval::run_case(runtime.backend.as_ref(), &settings, &cfg, lore, &file, case, "studio")
                    .await,
            );
        }
        out
    })
    .await
    .map_err(|_| NpcError::Conflict("the model is too slow for this many cases: choose fewer families".into()))?;
    let mut by_family: std::collections::BTreeMap<&str, (u32, u32)> = std::collections::BTreeMap::new();
    for r in &played {
        let e = by_family.entry(r.family.as_str()).or_default();
        e.0 += 1;
        e.1 += u32::from(r.passed());
    }
    Ok(Json(json!({
        "model": cfg.effective_model(&settings),
        "promptVersion": crate::llm::harness::PROMPT_VERSION,
        "total": played.len(),
        "passed": played.iter().filter(|r| r.passed()).count(),
        "families": by_family.iter().map(|(f, (n, ok))| json!({ "family": f, "total": n, "passed": ok })).collect::<Vec<_>>(),
        "results": played.iter().map(|r| json!({
            "id": r.id,
            "family": r.family,
            "passed": r.passed(),
            "valid": r.valid,
            "toolOk": r.tool_ok,
            "factsOk": r.facts_ok,
            "tool": r.tool,
            "text": r.text,
            "forbidden": r.forbidden,
            "ms": r.latency.as_millis() as u64,
        })).collect::<Vec<_>>(),
    })))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PersonaBody {
    /// Its name in game, and what the owner says of it in a few words.
    name: String,
    #[serde(default)]
    hint: String,
    /// What it has now, to be improved rather than replaced.
    #[serde(default)]
    current: String,
    /// The language of the studio, which the persona is written in.
    #[serde(default)]
    lang: String,
}

/// A persona proposed by the language model from a few words (its character, its trade, its
/// manner), for the owner to read and correct: it is a text, not a decision, and nothing is
/// kept until the owner saves the character.
async fn suggest_persona(State(api): State<Api>, Json(b): Json<PersonaBody>) -> Result<Json<Value>> {
    use crate::llm::{backend::ChatMessage, ModelRequest};
    let (name, hint, current) = (b.name.trim(), b.hint.trim(), b.current.trim());
    if hint.chars().count() > 300 || current.chars().count() > 2000 || name.chars().count() > 64 {
        return Err(NpcError::BadRequest("name, hint or current persona too long".into()));
    }
    if hint.is_empty() && current.is_empty() {
        return Err(NpcError::BadRequest("say a few words of its character first".into()));
    }
    let settings = api.shared.board.llm.read().unwrap().clone();
    let Some(runtime) = crate::llm::LlmRuntime::from_settings(&settings, None, crate::events::EventSink::log()) else {
        return Err(NpcError::Conflict("no language model is on: turn one on in Settings".into()));
    };
    let model = settings.default_model.clone();
    if model.is_empty() {
        return Err(NpcError::Conflict("no model named: name one in Settings".into()));
    }
    let english = b.lang == "en";
    let system = if english {
        "You write the character sheet of a non-player character in a science-fiction game, for the language model that will play it. \
         In 3 to 5 short sentences, in English, in the second person (\"You are…\"): who it is, its trade, how it speaks, what it \
         knows or cares about. Concrete, without clichés, without game rules. Invent nothing about the world: a place, a planet or an organisation is only what \
         \"What is true in this world\" says of it, else leave it unexplained. Answer with a JSON object {\"persona\": \"…\"}."
    } else {
        "Tu écris la fiche de personnage d'un personnage non-joueur d'un jeu de science-fiction, pour le modèle de langage qui le jouera. \
         En 3 à 5 phrases courtes, en français, à la deuxième personne (« Tu es… ») : qui il est, son métier, sa façon de parler, ce qu'il \
         sait ou ce qui lui tient à cœur. Concret, sans clichés, sans règles de jeu. N'invente rien du monde : un lieu, une planète ou une organisation n'est que ce qu'en dit \
         « What is true in this world », sinon ne l'explique pas. Réponds par un objet JSON {\"persona\": \"…\"}."
    };
    let mut user = format!("Name: {name}\nIn a few words: {hint}");
    // What the world says of it, for the model not to make it up (only what everyone knows).
    // With nothing on its trade, at least where it lives.
    let lore = |words: &str, n| runtime.lore.as_ref().map(|l| l.search(words, &[], n)).unwrap_or_default();
    let mut known = lore(&format!("{hint} {current}"), 3);
    if known.is_empty() {
        known = lore("Sandbox ARES village", 2);
    }
    if !known.is_empty() {
        let known: Vec<String> = known.iter().map(crate::llm::lore::Passage::line).collect();
        user.push_str(&format!("\nWhat is true in this world:\n{}", known.join("\n")));
    }
    if !current.is_empty() {
        user.push_str(&format!("\nIts current sheet, to improve and keep what is good in: {current}"));
    }
    let req = ModelRequest {
        priority: crate::llm::gate::HIGH,
        model,
        provider: None,
        messages: vec![ChatMessage::system(system), ChatMessage::user(user)],
        max_tokens: 400,
        temperature: 0.8,
        reasoning_effort: Some("none".into()),
        schema: json!({
            "type": "object",
            "properties": { "persona": { "type": "string" } },
            "required": ["persona"],
            "additionalProperties": false,
        }),
    };
    let started = std::time::Instant::now();
    let out =
        tokio::time::timeout(settings.timeout.max(std::time::Duration::from_secs(20)), runtime.backend.complete(&req))
            .await
            .map_err(|_| NpcError::upstream("model", 504, "the model took too long".to_string()))?
            .map_err(|e| NpcError::upstream("model", 502, e.to_string()))?;
    let parsed: Value = serde_json::from_str(crate::llm::tools::extract_json(&out.content).unwrap_or(&out.content))
        .map_err(|_| NpcError::upstream("model", 502, "the model did not answer as asked".to_string()))?;
    let persona: String = parsed["persona"].as_str().unwrap_or_default().trim().chars().take(1200).collect();
    if persona.is_empty() {
        return Err(NpcError::upstream("model", 502, "the model gave no persona".to_string()));
    }
    Ok(Json(json!({ "persona": persona, "model": req.model, "latencyMs": started.elapsed().as_millis() as u64 })))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RenameBody {
    name: String,
}

/// Rename a character, and its NPC in game with it (asked of the gateway: the
/// name free in the whole game, once a day, not while sanctioned; its history
/// kept there). Without an NPC yet, the character alone.
async fn rename_character(
    State(api): State<Api>,
    Path(key): Path<String>,
    Json(b): Json<RenameBody>,
) -> Result<Json<Value>> {
    proposals::may_publish()?;
    let name = b.name.split_whitespace().collect::<Vec<_>>().join(" ");
    let kept = api
        .shared
        .store
        .version(Kind::Definition.key(), &key, None)
        .await?
        .and_then(|v| v.yaml)
        .ok_or_else(|| NpcError::NotFound(format!("character '{key}'")))?;
    let mut form: serde_yaml::Value = serde_yaml::from_str(&kept)?;
    let old = form["name"].as_str().unwrap_or_default().to_string();
    if old == name {
        return Ok(Json(json!({ "name": name })));
    }
    let taken_here = api.defs().iter().any(|d| d.npc.is_none() && d.key() != key && d.name.eq_ignore_ascii_case(&name))
        || roster(&api).0.iter().any(|n| n.name.eq_ignore_ascii_case(&name) && !n.name.eq_ignore_ascii_case(&old));
    if taken_here {
        return Err(NpcError::Conflict(format!("another character is already named '{name}'")));
    }
    let npc = api.shared.store.declared().await?.into_iter().find(|(_, d)| *d == key).map(|(id, _)| id);
    let mut m = manage::Manager::open(&api.cfg).await?;
    match npc {
        Some(id) => {
            m.rename(id, &name).await?;
        }
        None => m.name_free(&name).await?,
    }
    form["name"] = serde_yaml::Value::String(name.clone());
    let yaml = serde_yaml::to_string(&form)?;
    save(&api, Kind::Definition, &key, &yaml, Some(&format!("renamed from {old}"))).await?;
    info!(character = %key, %old, new = %name, "character renamed");
    Ok(Json(json!({ "name": name, "npc": npc })))
}

/// How to sign in to this client: its token, the game's Keycloak (issuer and
/// the studio's public client), or nothing; and the admin panel the studio links to.
async fn auth_info(State(api): State<Api>) -> Json<Value> {
    Json(json!({
        "token": api.token.is_some(),
        "oidc": api.oidc.as_ref().map(|o| json!({ "issuer": o.0.issuer, "clientId": o.0.client_id })),
        "adminUrl": api.admin_url.as_deref(),
    }))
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
    // A citizen settled for good: the game writes their sheet, there is none to open here.
    let citizen = played.and_then(|d| d.citizen.as_ref());
    let post = citizen.and_then(|c| c.head.as_ref()).map(|h| json!({ "title": h.title, "at": h.name }));
    let role = store.assignment(npc.id).await?.map(|a| json!({ "role": a.role, "village": a.village, "slot": a.slot }));
    let state = api.shared.board.lives.lock().unwrap().get(&npc.id).cloned();
    let summary = state.as_ref().and_then(|s| crate::mind::promise::summary(s));
    let notable = declared.as_deref().is_some_and(|k| k.starts_with(super::embodiment::KEY_PREFIX));
    let profile = match () {
        _ if super::citizen::is_parleur(&npc.name) => "parleur",
        _ if citizen.is_some() => "citizen",
        _ if notable => "notable",
        _ => "character",
    };
    Ok(json!({
        "id": npc.id,
        "name": npc.name,
        "mayPlay": npc.may_play,
        "playing": api.shared.board.playing.lock().unwrap().contains(&npc.id),
        "paused": store.paused().await?.contains(&npc.id),
        "definition": played.map(|d| d.key().to_string()).or(declared).filter(|_| citizen.is_none()),
        "definitionName": played.map(|d| d.name.clone()).filter(|_| citizen.is_none()),
        "citizen": citizen.is_some(),
        "profile": profile,
        "post": post,
        "role": role,
        "status": state.as_ref().map(|s| s.status()),
        "goal": summary.as_ref().and_then(|s| s.goal.clone()),
        "doing": summary.as_ref().and_then(|s| s.doing.clone()),
    }))
}

async fn status(State(api): State<Api>) -> Result<Json<Value>> {
    let (npcs, max) = roster(&api);
    let model = {
        let l = api.shared.board.llm.read().unwrap();
        l.enabled.then(|| l.default_model.clone())
    };
    let who = proposals::Who::now();
    Ok(Json(json!({
        "rights": { "name": who.name, "narrates": who.narrates, "publishes": who.publishes, "oversees": who.oversees, "manages": who.manages },
        "gateway": {
            "urls": api.cfg.gateway_urls,
            "reachable": !api.shared.board.unreachable.load(std::sync::atomic::Ordering::Relaxed),
        },
        "npcs": { "held": npcs.len(), "max": max, "playing": api.shared.board.playing.lock().unwrap().len() },
        "paused": api.shared.store.paused().await?.len(),
        "definitions": api.defs().len(),
        "roles": api.shared.roles.is_some(),
        "population": api.cfg.population,
        "model": model,
        "remembered": std::path::Path::new(SETTINGS_FILE).exists(),
        "version": env!("CARGO_PKG_VERSION"),
        "latestClient": api.shared.board.latest_client.lock().unwrap().clone(),
    })))
}

/// How it is going, at a glance: its NPCs (in game, off, blocked by the game), the game,
/// the model's counters, and the NPCs worth a look (warnings and errors of the last minutes).
async fn dashboard(State(api): State<Api>) -> Result<Json<Value>> {
    /// How far back the lines worth a look are taken.
    const WINDOW: time::Duration = time::Duration::minutes(10);
    let (npcs, max) = roster(&api);
    let paused = api.shared.store.paused().await?;
    let playing = api.shared.board.playing.lock().unwrap().clone();
    let blocked = npcs.iter().filter(|n| !n.may_play).count();
    let off = npcs.iter().filter(|n| paused.contains(&n.id)).count();
    let settings = api.shared.board.llm.read().unwrap().clone();
    let model = match api.shared.board.llm_runtime.read().unwrap().as_ref() {
        Some(rt) => {
            let names: std::collections::HashMap<_, _> = npcs.iter().map(|n| (n.id, n.name.clone())).collect();
            // The NPCs that cost the most tokens, for the dashboard.
            let costly: Vec<Value> = rt
                .stats
                .costliest(5)
                .into_iter()
                .filter_map(|(id, u)| {
                    Some(json!({
                        "id": id,
                        "name": names.get(&id)?,
                        "turns": u.turns,
                        "fallbacks": u.fallbacks,
                        "tokensIn": u.tokens_in,
                        "tokensOut": u.tokens_out,
                        "latencyMs": u.mean_latency_ms(),
                    }))
                })
                .collect();
            json!({ "on": true, "model": settings.default_model, "stats": rt.stats.snapshot(), "costly": costly })
        }
        None => json!({ "on": false, "model": settings.default_model, "stats": null, "costly": [] }),
    };
    // The NPCs with something to say in the last minutes, the most vocal first.
    let since = time::OffsetDateTime::now_utc() - WINDOW;
    let mut attention: Vec<Value> = Vec::new();
    if let Some(hub) = crate::logs::hub() {
        for n in &npcs {
            let lines: Vec<_> = hub
                .lines(&n.id.to_string(), 0, Some(tracing::Level::WARN))
                .into_iter()
                .filter(|l| l.ts >= since)
                .collect();
            let Some(last) = lines.last() else { continue };
            attention.push(json!({
                "id": n.id,
                "name": n.name,
                "errors": lines.iter().filter(|l| l.level == "ERROR").count(),
                "warnings": lines.iter().filter(|l| l.level == "WARN").count(),
                "last": { "level": last.level, "message": last.message.chars().take(200).collect::<String>() },
            }));
        }
    }
    attention.sort_by_key(|a| {
        std::cmp::Reverse(a["errors"].as_u64().unwrap_or(0) * 1000 + a["warnings"].as_u64().unwrap_or(0))
    });
    attention.truncate(8);
    Ok(Json(json!({
        "gateway": { "reachable": !api.shared.board.unreachable.load(std::sync::atomic::Ordering::Relaxed) },
        "npcs": { "held": npcs.len(), "max": max, "playing": playing.len(), "off": off, "blocked": blocked },
        "model": model,
        "attention": attention,
        "windowMinutes": WINDOW.whole_minutes(),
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
    v["affinity"] = json!(store.affinity(id).await?);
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

/// Everything this client keeps, as one file to put away: its own characters, minds, dialogues
/// and templates (their latest version) and what each NPC remembers. Unlike an NPC's export,
/// nothing leaves the client: no transfer code, nobody is moved. To take its characters to another
/// client, `memories=false` leaves out what players told them, and `keys` takes only some.
async fn backup(State(api): State<Api>, Query(q): Query<BackupQuery>) -> Result<Response> {
    let mut kept = std::collections::BTreeMap::new();
    for kind in [Kind::Dialogue, Kind::Mind, Kind::Template, Kind::Definition, Kind::Portrait] {
        let items: Vec<(String, String)> = api
            .shared
            .store
            .latest(kind.key())
            .await?
            .into_iter()
            .filter_map(|v| v.yaml.map(|y| (v.name, proposals::seen(kind, y))))
            .collect();
        kept.insert(kind.key().to_string(), items);
    }
    let some: Option<std::collections::HashSet<&str>> = q.keys.as_deref().map(|k| k.split(',').collect());
    if let Some(keys) = &some {
        cast::only(&mut kept, keys);
    }
    let content: serde_json::Map<String, Value> = kept
        .into_iter()
        .map(|(kind, items)| {
            let items = items.into_iter().map(|(name, yaml)| json!({ "name": name, "yaml": yaml })).collect();
            (kind, Value::Array(items))
        })
        .collect();
    // Some characters only: not the whole world's story.
    let world = if some.is_none() { api.shared.store.world_facts().await? } else { Vec::new() };
    let remembering = if q.memories.unwrap_or(true) && some.is_none() { roster(&api).0 } else { Vec::new() };
    let mut npcs = Vec::new();
    for n in remembering {
        let p = api.shared.store.package(n.id, &n.name, "").await?;
        npcs.push(
            json!({ "npc": p.npc, "name": p.name, "memories": p.memories, "needs": p.needs, "promises": p.promises }),
        );
    }
    let at = time::OffsetDateTime::now_utc().format(&time::format_description::well_known::Rfc3339).unwrap_or_default();
    let body = serde_json::to_vec_pretty(
        &json!({ "formatVersion": 1, "at": at, "content": content, "world": world, "npcs": npcs }),
    )
    .map_err(|e| NpcError::Config(e.to_string()))?;
    Response::builder()
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::CONTENT_DISPOSITION, "attachment; filename=\"npc-client-backup.json\"")
        .body(axum::body::Body::from(body))
        .map_err(|e| NpcError::Config(e.to_string()))
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct BackupQuery {
    /// Each NPC's memory and needs in the file (by default).
    memories: Option<bool>,
    /// Only these characters, by key, comma separated, with their minds and dialogues.
    keys: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Restore {
    format_version: u32,
    #[serde(default)]
    content: std::collections::BTreeMap<String, Vec<RestoredContent>>,
    /// What everybody knows (absent before 2026-12-27).
    #[serde(default)]
    world: Vec<crate::dialogue::story::WorldFact>,
    #[serde(default)]
    npcs: Vec<RestoredNpc>,
}

#[derive(Debug, Deserialize)]
struct RestoredContent {
    name: String,
    yaml: String,
}

#[derive(Debug, Deserialize)]
struct RestoredNpc {
    npc: Uuid,
    name: String,
    #[serde(default)]
    memories: Vec<super::store::Note>,
    #[serde(default)]
    needs: Option<std::collections::HashMap<String, f64>>,
    #[serde(default)]
    promises: Vec<crate::mind::promise::Promise>,
}

/// Put a backup back: each behaviour as a new version of the owner's (nothing is overwritten,
/// the versions are kept), and the memory and needs of an NPC that has none yet. What does not fit this
/// client (a name taken, a missing mind) is counted apart and the rest still comes in.
async fn restore(State(api): State<Api>, Json(b): Json<Restore>) -> Result<Json<Value>> {
    if b.format_version != 1 {
        return Err(NpcError::BadRequest(format!("backup format {} unknown", b.format_version)));
    }
    let mut restored = 0usize;
    let mut skipped: Vec<Value> = Vec::new();
    // What the others name comes first: dialogues, minds, templates, then the characters.
    for kind in [Kind::Dialogue, Kind::Mind, Kind::Template, Kind::Definition, Kind::Portrait] {
        for c in b.content.get(kind.key()).into_iter().flatten() {
            match save(&api, kind, &c.name, &c.yaml, Some("restored from a backup")).await {
                Ok(_) => restored += 1,
                Err(e) => skipped.push(json!({ "kind": kind.key(), "name": c.name, "why": e.to_string() })),
            }
        }
    }
    for f in b.world {
        match story::keep(&api, &f).await {
            Ok(()) => restored += 1,
            Err(e) => skipped.push(json!({ "kind": "world", "name": f.id, "why": e.to_string() })),
        }
    }
    let mut remembered = 0usize;
    let mine: std::collections::HashSet<Uuid> = roster(&api).0.iter().map(|n| n.id).collect();
    for n in b.npcs.into_iter().filter(|n| mine.contains(&n.npc)) {
        let (kept, _) = api.shared.store.list(n.npc, None, None).await?;
        if !kept.is_empty() || api.shared.store.needs(n.npc).await?.is_some() {
            continue;
        }
        let p = super::store::Package {
            format_version: 1,
            npc: n.npc,
            name: n.name,
            code: String::new(),
            memories: n.memories,
            needs: n.needs,
            promises: n.promises,
        };
        api.shared.store.unpack(&p).await?;
        remembered += 1;
    }
    Ok(Json(json!({ "restored": restored, "skipped": skipped, "npcsRemembered": remembered })))
}

#[derive(Debug, Default, Deserialize)]
struct MemoryQuery {
    filter: Option<String>,
    page: Option<String>,
}

/// What the NPC's conversations with players show (R32): counts by version, no words. Kept 90 days.
async fn measures(State(api): State<Api>, Path(id): Path<Uuid>) -> Result<Json<Value>> {
    mine(&api, id)?;
    Ok(Json(serde_json::to_value(api.shared.store.measures(id).await?)?))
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

/// A player asks to be forgotten: every note every NPC of this client keeps about them goes.
async fn forget_player(State(api): State<Api>, Path(player): Path<String>) -> Result<Json<Value>> {
    Ok(Json(json!({ "forgotten": api.shared.store.forget_player(player.trim()).await? })))
}

/// What players said that none of its dialogues took, the most said first.
async fn unheard(State(api): State<Api>, Path(id): Path<Uuid>) -> Result<Json<Value>> {
    mine(&api, id)?;
    Ok(Json(json!({ "items": api.shared.store.unheard(id).await? })))
}

async fn forget_unheard(State(api): State<Api>, Path(id): Path<Uuid>) -> Result<Json<Value>> {
    mine(&api, id)?;
    Ok(Json(json!({ "forgotten": api.shared.store.forget_unheard(id, None).await? })))
}

async fn forget_one_unheard(State(api): State<Api>, Path((id, key)): Path<(Uuid, String)>) -> Result<StatusCode> {
    mine(&api, id)?;
    match api.shared.store.forget_unheard(id, Some(&key)).await? {
        0 => Err(NpcError::NotFound(format!("sentence {key}"))),
        _ => Ok(StatusCode::NO_CONTENT),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The dashboard counts its NPCs (in game, off, blocked by the game) and says whether
    /// the model is on, with its counters.
    #[tokio::test]
    async fn the_dashboard_counts_its_npcs_and_the_model() {
        use crate::gateway::control::{GameClock, RosterNpc};
        let shared = Arc::new(Shared {
            store: Arc::new(super::super::store::Store::in_memory().await.unwrap()),
            roles: None,
            schedule: std::sync::RwLock::new(Arc::new(crate::schedule::Schedule::empty())),
            workforce: Default::default(),
            minds: Default::default(),
            dialogues: Default::default(),
            social: Default::default(),
            models: Default::default(),
            board: Default::default(),
            overrides: Default::default(),
        });
        let clock = GameClock { day: 0, hour: 0.0, rotation_h: 25.0, rota_days: 5, rate: 1.0 };
        let npc = |name: &str, may_play: bool| RosterNpc { id: Uuid::new_v4(), name: name.into(), clock, may_play };
        let (a, b, c) = (npc("A", true), npc("B", true), npc("C", false));
        shared.board.roster.lock().unwrap().0.extend([a.clone(), b.clone(), c]);
        shared.board.roster.lock().unwrap().1 = 5;
        shared.board.playing.lock().unwrap().insert(a.id);
        shared.store.set_paused(b.id, true).await.unwrap();
        let api = Api {
            cfg: Arc::new(ClientConfig::reaching(vec![], "k".into(), false)),
            shared: Arc::clone(&shared),
            token: None,
            loopback: true,
            tickets: Default::default(),
            oidc: None,
            admin_url: None,
        };
        let Json(v) = dashboard(State(api.clone())).await.unwrap();
        assert_eq!(v["npcs"], json!({ "held": 3, "max": 5, "playing": 1, "off": 1, "blocked": 1 }));
        assert_eq!(v["model"]["on"], false);
        assert!(v["attention"].as_array().unwrap().is_empty());
        // A model on: its counters.
        let settings = crate::llm::LlmSettings { enabled: true, default_model: "qwen".into(), ..Default::default() };
        *shared.board.llm.write().unwrap() = settings.clone();
        *shared.board.llm_runtime.write().unwrap() =
            crate::llm::LlmRuntime::from_settings(&settings, None, crate::events::EventSink::log());
        let Json(v) = dashboard(State(api)).await.unwrap();
        assert_eq!((v["model"]["on"].clone(), v["model"]["model"].clone()), (json!(true), json!("qwen")));
        assert_eq!(v["model"]["stats"]["turns"], 0);
    }

    /// A backup holds the behaviours and what each NPC remembers; putting it back adds them as new
    /// versions and fills only the NPCs that remember nothing yet.
    #[tokio::test]
    async fn a_backup_is_put_back_without_overwriting() {
        use crate::gateway::control::{GameClock, RosterNpc};
        let make = || async {
            let shared = Arc::new(Shared {
                store: Arc::new(super::super::store::Store::in_memory().await.unwrap()),
                roles: None,
                schedule: std::sync::RwLock::new(Arc::new(crate::schedule::Schedule::empty())),
                workforce: Default::default(),
                minds: Default::default(),
                dialogues: Default::default(),
                social: Default::default(),
                models: Default::default(),
                board: Default::default(),
                overrides: Default::default(),
            });
            let api = Api {
                cfg: Arc::new(ClientConfig::reaching(vec![], "k".into(), false)),
                shared,
                token: None,
                loopback: true,
                tickets: Default::default(),
                oidc: None,
                admin_url: None,
            };
            (api.clone(), api)
        };
        let (from, _) = make().await;
        let clock = GameClock { day: 0, hour: 0.0, rotation_h: 25.0, rota_days: 5, rate: 1.0 };
        let npc = RosterNpc { id: Uuid::new_v4(), name: "Zoé Vernier".into(), clock, may_play: true };
        from.shared.board.roster.lock().unwrap().0.push(npc.clone());
        let yaml = std::fs::read_to_string("config/dialogues/village_guide.yaml").unwrap();
        from.shared.store.save_version("dialogue", "village_guide", Some(&yaml), None).await.unwrap();
        from.shared.store.save_version("dialogue", "gone", None, None).await.unwrap();
        let note = super::super::store::Package {
            format_version: 1,
            npc: npc.id,
            name: npc.name.clone(),
            code: String::new(),
            memories: vec![],
            needs: Some([("hunger".to_string(), 42.0)].into()),
            promises: vec![],
        };
        from.shared.store.unpack(&note).await.unwrap();

        let resp = backup(State(from), Default::default()).await.unwrap();
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let file: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(file["content"]["dialogue"].as_array().unwrap().len(), 1, "a deleted one is not kept");
        assert_eq!(file["npcs"][0]["needs"]["hunger"], 42.0);

        // Into another client: the same NPC is its own, and remembers nothing yet.
        let (to, _) = make().await;
        to.shared.board.roster.lock().unwrap().0.push(npc.clone());
        let Json(r) = restore(State(to.clone()), Json(serde_json::from_value(file.clone()).unwrap())).await.unwrap();
        assert_eq!(
            (r["restored"].clone(), r["skipped"].clone(), r["npcsRemembered"].clone()),
            (json!(1), json!([]), json!(1))
        );
        let back = to.shared.store.latest("dialogue").await.unwrap();
        assert_eq!(back.len(), 1);
        assert_eq!(to.shared.store.needs(npc.id).await.unwrap().unwrap()["hunger"], 42.0);
        // Again: a new version, and the memory it has is left alone.
        let Json(r) = restore(State(to.clone()), Json(serde_json::from_value(file).unwrap())).await.unwrap();
        assert_eq!((r["restored"].clone(), r["npcsRemembered"].clone()), (json!(1), json!(0)));
        assert_eq!(to.shared.store.latest("dialogue").await.unwrap()[0].version, 2);
    }

    /// A persona proposed from a few words: asked of the model with the words, in the
    /// studio's language; a text for the owner to read, never saved by itself.
    #[tokio::test]
    async fn the_model_proposes_a_persona_from_a_few_words() {
        let seen: Arc<std::sync::Mutex<Option<Value>>> = Default::default();
        let keep = Arc::clone(&seen);
        let app = axum::Router::new().route(
            "/v1/chat/completions",
            axum::routing::post(move |Json(body): Json<Value>| {
                let keep = Arc::clone(&keep);
                async move {
                    *keep.lock().unwrap() = Some(body);
                    Json(json!({ "choices": [{ "message": { "role": "assistant", "content": "{\"persona\":\"Tu es un mineur bourru au cœur tendre. Tu parles peu.\"}" } }] }))
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let shared = Arc::new(Shared {
            store: Arc::new(super::super::store::Store::in_memory().await.unwrap()),
            roles: None,
            schedule: std::sync::RwLock::new(Arc::new(crate::schedule::Schedule::empty())),
            workforce: Default::default(),
            minds: Default::default(),
            dialogues: Default::default(),
            social: Default::default(),
            models: Default::default(),
            board: Default::default(),
            overrides: Default::default(),
        });
        let api = Api {
            cfg: Arc::new(ClientConfig::reaching(vec![], "k".into(), false)),
            shared: Arc::clone(&shared),
            token: None,
            loopback: true,
            tickets: Default::default(),
            oidc: None,
            admin_url: None,
        };
        let ask = |hint: &str| -> PersonaBody {
            serde_json::from_value(json!({ "name": "Hugo Marest", "hint": hint, "lang": "fr" })).unwrap()
        };
        assert!(suggest_persona(State(api.clone()), Json(ask("bourru, mineur"))).await.is_err(), "no model on");
        *shared.board.llm.write().unwrap() =
            crate::llm::LlmSettings { enabled: true, base_url: base, default_model: "m".into(), ..Default::default() };
        let Json(v) = suggest_persona(State(api.clone()), Json(ask("bourru, mineur"))).await.unwrap();
        assert_eq!(v["persona"], "Tu es un mineur bourru au cœur tendre. Tu parles peu.");
        let body = seen.lock().unwrap().clone().unwrap();
        assert_eq!(body["response_format"]["json_schema"]["schema"]["required"], json!(["persona"]));
        let user = body["messages"][1]["content"].as_str().unwrap();
        assert!(user.contains("Hugo Marest") && user.contains("bourru, mineur"), "{user}");
        assert!(body["messages"][0]["content"].as_str().unwrap().contains("français"));
        assert!(suggest_persona(State(api), Json(ask("  "))).await.is_err(), "nothing to go on");
    }

    /// The studio's "talk to it": a line answered as in game, with the form on the screen, without it being in
    /// game: its written dialogues first, then its model.
    #[tokio::test]
    async fn a_character_answers_in_the_studio_without_being_in_game() {
        let app = axum::Router::new().route(
            "/v1/chat/completions",
            axum::routing::post(|| async {
                Json(json!({ "choices": [{ "message": { "role": "assistant", "content": "{\"tool\":\"say\",\"text\":\"Des boulons ? Au fond du dépôt.\"}" } }] }))
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let shared = Arc::new(Shared {
            store: Arc::new(super::super::store::Store::in_memory().await.unwrap()),
            roles: None,
            schedule: std::sync::RwLock::new(Arc::new(crate::schedule::Schedule::empty())),
            workforce: Default::default(),
            minds: Default::default(),
            dialogues: Default::default(),
            social: Default::default(),
            models: Default::default(),
            board: Default::default(),
            overrides: Default::default(),
        });
        let api = Api {
            cfg: Arc::new(ClientConfig::reaching(vec![], "k".into(), false)),
            shared: Arc::clone(&shared),
            token: None,
            loopback: true,
            tickets: Default::default(),
            oidc: None,
            admin_url: None,
        };
        let body = |text: &str| -> talk::TalkBody {
            serde_json::from_value(json!({
                "form": { "format_version": 1, "name": "Hugo Marest", "action_profile": ["llm_turn"],
                          "llm": { "persona": "Guide du village", "tools": ["say"], "model": "m" } },
                "text": text,
                "history": [["player", "Salut"], ["npc", "Salut !"]],
            }))
            .unwrap()
        };
        // No model on: nothing is written for that, said plainly.
        let Json(v) = talk_to_character(State(api.clone()), Json(body("Où sont les boulons ?"))).await.unwrap();
        assert_eq!((&v["say"], &v["source"], &v["model"]), (&Value::Null, &json!("noModel"), &Value::Null));
        *shared.board.llm.write().unwrap() =
            crate::llm::LlmSettings { enabled: true, base_url: base, default_model: "m".into(), ..Default::default() };
        let Json(v) = talk_to_character(State(api.clone()), Json(body("Où sont les boulons ?"))).await.unwrap();
        assert_eq!(v["say"], "Des boulons ? Au fond du dépôt.");
        assert_eq!((&v["source"], &v["model"]), (&json!("model"), &json!("m")));
        // Its written dialogues answer first, and the talk goes on where it stood.
        let forge = crate::dialogue::Dialogue::parse(crate::dialogue::tests::FORGE).unwrap();
        shared.dialogues.write().unwrap().insert("forgeron_minerai".into(), Arc::new(forge));
        let smith = |text: &str, history: Value, without_model: bool| -> talk::TalkBody {
            serde_json::from_value(json!({
                "form": { "format_version": 1, "name": "Hugo Marest", "action_profile": ["llm_turn"],
                          "dialogues": ["forgeron_minerai"],
                          "llm": { "persona": "Forgeron", "tools": ["say"], "model": "m" } },
                "text": text, "history": history, "lang": "fr", "withoutModel": without_model,
            }))
            .unwrap()
        };
        let asked = json!([["player", "Du travail ?"], ["npc", "Tu sais manier une pioche ?"]]);
        let Json(v) =
            talk_to_character(State(api.clone()), Json(smith("Du travail ?", json!([]), false))).await.unwrap();
        assert_eq!((&v["source"], &v["node"], &v["ended"]), (&json!("written"), &json!("accueil"), &json!(false)));
        let Json(v) = talk_to_character(State(api.clone()), Json(smith("Oui", asked.clone(), false))).await.unwrap();
        assert_eq!((&v["source"], &v["node"], &v["ended"]), (&json!("phrased"), &json!("proposer"), &json!(true)));
        assert_eq!(v["say"], "Des boulons ? Au fond du dépôt.", "the brief, in the model's words");
        // The same with no model: a brief with nothing written is a silence the author must see.
        let Json(v) = talk_to_character(State(api.clone()), Json(smith("Oui", asked.clone(), true))).await.unwrap();
        assert_eq!((&v["say"], &v["source"]), (&Value::Null, &json!("noText")));
        let Json(v) = talk_to_character(State(api.clone()), Json(smith("Non", asked, true))).await.unwrap();
        assert_eq!((&v["say"], &v["source"]), (&json!("Alors reviens quand tu sauras."), &json!("written")));
        // Its tone goes to the model.
        let Json(p) =
            character_prompt(State(api.clone()), Json(smith("Il fait beau", json!([]), false))).await.unwrap();
        assert!(p["system"].as_str().unwrap().contains("bourru mais juste"), "the tone of its dialogues");
        assert!(talk_to_character(State(api.clone()), Json(body("  "))).await.is_err(), "an empty line is not sent");
        // The preview shows what that talk sent, with no call to the model.
        let Json(p) = character_prompt(State(api.clone()), Json(body("Où sont les boulons ?"))).await.unwrap();
        assert!(p["system"].as_str().unwrap().contains("Guide du village"), "its persona is in the system message");
        assert!(p["system"].as_str().unwrap().contains("say :"), "its tools too");
        assert!(
            p["user"].as_str().unwrap().contains("Où sont les boulons ?"),
            "what the player says is in the user message"
        );
        assert_eq!(p["promptVersion"], crate::llm::harness::PROMPT_VERSION);
        assert_eq!(p["menu"], false);
        // The bench replayed for that character: the author's case and a shipped family, nothing kept.
        let form = json!({ "format_version": 1, "name": "Hugo Marest", "action_profile": ["llm_turn"],
                           "llm": { "persona": "Guide du village", "tools": ["say"], "model": "m" } });
        let bench: BenchBody = serde_json::from_value(json!({
            "form": form,
            "families": ["assistant"],
            "cases": [{ "id": "mine", "family": "mine", "heard": "Où sont les boulons ?", "tools_ok": ["say"], "facts": [["boulons"]] }],
        }))
        .unwrap();
        let Json(r) = character_bench(State(api.clone()), Json(bench)).await.unwrap();
        assert!(r["total"].as_u64().unwrap() >= 2, "his case and the shipped ones");
        let mine = r["results"].as_array().unwrap().iter().find(|x| x["id"] == "mine").unwrap();
        assert_eq!(mine["passed"], true);
        assert_eq!(mine["text"], "Des boulons ? Au fond du dépôt.");
        assert!(r["families"].as_array().unwrap().iter().any(|f| f["family"] == "mine"));
        let none: BenchBody = serde_json::from_value(json!({ "form": form, "families": [] })).unwrap();
        assert!(character_bench(State(api.clone()), Json(none)).await.is_err(), "nothing to play");
        let bad: BenchBody = serde_json::from_value(json!({
            "form": form, "families": [],
            "cases": [{ "id": "x", "family": "x", "heard": "h", "tools_ok": ["fly"] }],
        }))
        .unwrap();
        assert!(character_bench(State(api.clone()), Json(bad)).await.is_err(), "an unknown tool is refused");
        // The speed of the model in force: measured twice, the second call counts.
        let Json(sp) = llm_speed(State(api)).await.unwrap();
        assert_eq!(sp["model"], "m");
        assert!(sp["latencyMs"].as_u64().is_some() && sp["firstCallMs"].as_u64().is_some());
        assert_eq!(sp["verdict"], "fast", "a local fake answers at once");
        assert!(sp["repliesPerMinute"].as_u64().unwrap() > 0);
    }

    #[tokio::test]
    async fn the_studio_sets_the_model_over_the_environment_and_never_reads_its_key_back() {
        let mut cfg = ClientConfig::reaching(vec![], "k".into(), false);
        cfg.llm = crate::llm::LlmSettings { default_model: "env-model".into(), ..Default::default() };
        let shared = Arc::new(Shared {
            store: Arc::new(super::super::store::Store::in_memory().await.unwrap()),
            roles: None,
            schedule: std::sync::RwLock::new(Arc::new(crate::schedule::Schedule::empty())),
            workforce: Default::default(),
            minds: Default::default(),
            dialogues: Default::default(),
            social: Default::default(),
            models: Default::default(),
            board: Default::default(),
            overrides: Default::default(),
        });
        *shared.board.llm.write().unwrap() = cfg.llm.clone();
        let api = Api {
            cfg: Arc::new(cfg),
            shared,
            token: None,
            loopback: true,
            tickets: Default::default(),
            oidc: None,
            admin_url: None,
        };

        let change: super::super::llm_settings::Change = serde_json::from_value(json!({
            "enabled": true, "baseUrl": "https://api.example/v1", "apiKey": "sk-secret", "model": "big",
        }))
        .unwrap();
        let Json(v) = llm_put(State(api.clone()), Json(change)).await.unwrap();
        assert!(!v.to_string().contains("sk-secret"), "the key is never read back");
        assert_eq!(v["set"]["apiKeySet"], true);
        assert_eq!(v["environment"]["model"], "env-model");
        assert_eq!(v["inForce"], json!({ "enabled": true, "model": "big" }));
        assert!(api.shared.board.llm_changed.load(std::sync::atomic::Ordering::Relaxed), "its NPCs start again");
        let s = api.shared.board.llm.read().unwrap().clone();
        assert_eq!((s.base_url.as_str(), s.api_key.as_deref()), ("https://api.example/v1", Some("sk-secret")));
        // Kept for the next start.
        let kept = api.shared.store.llm_settings().await.unwrap().unwrap();
        assert_eq!(kept.over(&api.cfg.llm).default_model, "big");
        // A bad address is refused, nothing kept.
        let bad: super::super::llm_settings::Change =
            serde_json::from_value(json!({ "baseUrl": "localhost" })).unwrap();
        assert!(llm_put(State(api.clone()), Json(bad)).await.is_err());
        assert_eq!(api.shared.board.llm.read().unwrap().default_model, "big");
    }

    /// Every id the client offers the studio has its words there, in both
    /// languages (`label(category, id)`): ids stay technical, the studio translates.
    #[test]
    fn every_id_offered_has_its_words_in_the_studio() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("studio/src/locales");
        let fr = std::fs::read_to_string(root.join("fr.ts")).unwrap();
        let en = std::fs::read_to_string(root.join("en.ts")).unwrap();
        let mut ids: Vec<String> = Vec::new();
        let mut add = |cat: &str, id: &str| ids.push(format!("{cat}.{id}"));
        for a in crate::actions::registry::KNOWN {
            add("action", a);
        }
        for t in crate::llm::ToolKind::ALL.iter().filter(|t| !crate::llm::ToolKind::VEHICLE.contains(t)) {
            add("tool", t.name());
        }
        for p in crate::llm::geography::place_names() {
            add("place", p);
        }
        for a in ["work", "off"] {
            add("activity", a);
        }
        for r in ["storekeeper", "villager"] {
            add("role", r);
        }
        for i in [
            "need", "trait", "nearby", "alarm", "invited", "hour", "shift", "at", "role", "has", "want", "money",
            "owns",
        ] {
            add("input", i);
        }
        use crate::npc::state::NpcStatus as S;
        for st in [
            S::Idle,
            S::AtHome,
            S::GoingToWork,
            S::AtWork,
            S::OnBreak,
            S::Driving,
            S::GoingHome,
            S::Walking,
            S::WalkPause,
            S::Following,
            S::Sheltering,
        ] {
            add("status", serde_json::to_value(st).unwrap().as_str().unwrap());
        }
        let missing: Vec<&String> =
            ids.iter().filter(|k| !fr.contains(&format!("\"{k}\":")) || !en.contains(&format!("\"{k}\":"))).collect();
        assert!(missing.is_empty(), "no words in the studio for {missing:?}");
    }

    #[tokio::test]
    async fn an_unknown_api_is_a_json_404_never_the_page() {
        for path in ["/api/npcs", "/api"] {
            let r = page(path.parse().unwrap()).await;
            assert_eq!(r.status(), StatusCode::NOT_FOUND, "{path}");
            assert!(r.headers()[header::CONTENT_TYPE].to_str().unwrap().contains("json"), "{path}");
        }
        // A page address still gets the page (or says the studio is missing).
        assert_ne!(page("/characters".parse().unwrap()).await.headers()[header::CONTENT_TYPE], "application/json");
    }

    /// Beyond this machine (the cluster client): the machines' token, or a staff
    /// member's Keycloak token; how to sign in is said to anyone.
    #[tokio::test]
    async fn the_cluster_studio_asks_staff_to_sign_in_with_keycloak() {
        use tower::ServiceExt;
        let shared = Arc::new(Shared {
            store: Arc::new(super::super::store::Store::in_memory().await.unwrap()),
            roles: None,
            schedule: std::sync::RwLock::new(Arc::new(crate::schedule::Schedule::empty())),
            workforce: Default::default(),
            minds: Default::default(),
            dialogues: Default::default(),
            social: Default::default(),
            models: Default::default(),
            board: Default::default(),
            overrides: Default::default(),
        });
        let o = OidcConfig {
            issuer: "http://auth.example/realms/dyingstar".into(),
            // Nothing answers there: no token can be checked.
            jwks_url: "http://127.0.0.1:9/certs".into(),
            client_id: "npc-studio".into(),
            audience: None,
        };
        let auth = crate::auth::Auth::for_client(o.issuer.clone(), o.jwks_url.clone(), None, reqwest::Client::new());
        let api = Api {
            cfg: Arc::new(ClientConfig::reaching(vec![], "k".into(), false)),
            shared,
            token: Some(Arc::from("npccli_machine_token_1234")),
            loopback: false,
            tickets: Default::default(),
            oidc: Some(Arc::new((o, auth))),
            admin_url: Some(Arc::from("https://admin.example")),
        };
        let call = |path: &str, bearer: Option<&str>| {
            let mut b = axum::http::Request::builder().uri(path);
            if let Some(t) = bearer {
                b = b.header("authorization", format!("Bearer {t}"));
            }
            router(api.clone()).oneshot(b.body(axum::body::Body::empty()).unwrap())
        };
        let r = call("/api/auth", None).await.unwrap();
        assert_eq!(r.status(), StatusCode::OK);
        let v: Value = serde_json::from_slice(&axum::body::to_bytes(r.into_body(), usize::MAX).await.unwrap()).unwrap();
        assert_eq!(v["oidc"], json!({ "issuer": "http://auth.example/realms/dyingstar", "clientId": "npc-studio" }));
        assert_eq!(v["adminUrl"], "https://admin.example", "the studio links to the admin panel");
        assert_eq!(call("/api/status", None).await.unwrap().status(), StatusCode::UNAUTHORIZED);
        assert_eq!(call("/api/status", Some("not.a.jwt")).await.unwrap().status(), StatusCode::UNAUTHORIZED);
        assert_eq!(call("/api/status", Some("npccli_machine_token_1234")).await.unwrap().status(), StatusCode::OK);
        // A text saved by someone is kept under their name, and never replaces one they had not read.
        let save = |who: &str, base: i64| {
            let dialogue = json!({ "yaml": crate::dialogue::tests::FORGE, "base": base }).to_string();
            let r = axum::http::Request::builder()
                .method("PUT")
                .uri("/api/content/dialogues/forgeron_minerai")
                .header("authorization", "Bearer npccli_machine_token_1234")
                .header("content-type", "application/json")
                .header(super::super::operator::ACTOR, who);
            router(api.clone()).oneshot(r.body(axum::body::Body::from(dialogue)).unwrap())
        };
        assert_eq!(save("nadia", 0).await.unwrap().status(), StatusCode::OK);
        assert_eq!(save("idris", 0).await.unwrap().status(), StatusCode::CONFLICT);
        let kept = api.shared.store.history("dialogue", "forgeron_minerai").await.unwrap();
        assert_eq!(kept.iter().map(|v| v.author.as_deref()).collect::<Vec<_>>(), vec![Some("nadia")]);
        let oidc_only = ApiConfig {
            bind: "0.0.0.0:9500".parse().unwrap(),
            token: None,
            oidc: api.oidc.as_ref().map(|o| o.0.clone()),
            admin_url: None,
        };
        assert!(oidc_only.check().is_ok(), "Keycloak alone guards it");
    }

    #[test]
    fn beyond_this_machine_a_token_is_required() {
        let at = |b: &str, t: Option<&str>| {
            ApiConfig { bind: b.parse().unwrap(), token: t.map(str::to_string), oidc: None, admin_url: None }.check()
        };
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
