//! Connections of the clients that play remote NPCs, and their registry.
//!
//! A client proves which NPCs it plays with a gateway token, one channel per
//! NPC, and that is all it is trusted with: messages are bounded and rate limited, the game
//! session is the gateway's own ([`super::body`]).

use std::{
    collections::{HashMap, VecDeque},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

use axum::{
    extract::{
        ws::{Message, WebSocketUpgrade},
        State,
    },
    response::Response,
};
use dashmap::DashMap;
use serde::Serialize;
use serde_json::{json, Value};
use tokio::{
    sync::{mpsc, oneshot, Notify, OwnedSemaphorePermit, Semaphore},
    time::{self, Instant},
};
use tracing::{info, warn};
use uuid::Uuid;

use super::{
    body::{Body, Live, Request},
    control::{
        bound_text, check_hello, roster_pages, AckResult, ClientMessage, GameClock, QueryKind, RosterNpc,
        ServerMessage, MAX_FRAME, ROSTER_PAGES,
    },
    link::{self, Link},
    now_s,
    order::Order,
};
use crate::{
    db,
    error::{NpcError, Result},
    npc::spec::NpcSpec,
    state::AppState,
};

const HELLO_TIMEOUT: Duration = Duration::from_secs(10);
/// A client reports its state far more often than this.
const SILENCE_TIMEOUT: Duration = Duration::from_secs(45);
/// First acknowledgement of an order, answer to a query.
pub const ACK_TIMEOUT: Duration = Duration::from_secs(5);
const RECHECK: Duration = Duration::from_secs(5);
const MAX_CONNECTIONS: usize = 500;
const RATE_WINDOW: Duration = Duration::from_secs(10);
const RATE_MAX: u32 = 200;
const KEPT_REPORTS: usize = 50;
const KEPT_DROPS: usize = 50;

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteView {
    pub version: String,
    pub capabilities: Vec<String>,
    pub connected_at: u64,
    pub last_seen: u64,
    pub state: Option<Value>,
    pub reports: VecDeque<Value>,
    /// What the gateway refused of this client's acts, by reason, since it connected.
    pub refused: std::collections::BTreeMap<String, u64>,
}

pub struct Remote {
    conn: u64,
    tx: mpsc::Sender<ServerMessage>,
    pub live: Arc<Live>,
    close: Notify,
    acks: DashMap<String, mpsc::Sender<AckResult>>,
    queries: DashMap<String, oneshot::Sender<Value>>,
    view: Mutex<RemoteView>,
}

pub struct RemoteRegistry {
    /// When each NPC's channel last dropped (the last few), for a client's health.
    drops: DashMap<Uuid, VecDeque<u64>>,
    next: AtomicU64,
    permits: Arc<Semaphore>,
    conns: DashMap<Uuid, Arc<Remote>>,
}

impl Default for RemoteRegistry {
    fn default() -> Self {
        Self {
            drops: DashMap::new(),
            next: AtomicU64::new(0),
            permits: Arc::new(Semaphore::new(MAX_CONNECTIONS)),
            conns: DashMap::new(),
        }
    }
}

impl RemoteRegistry {
    /// Room for one more connection, known or not yet.
    fn admit(&self) -> Result<OwnedSemaphorePermit> {
        Arc::clone(&self.permits)
            .try_acquire_owned()
            .map_err(|_| NpcError::upstream("gateway", 503, "too many connections"))
    }

    pub fn get(&self, id: Uuid) -> Option<Arc<Remote>> {
        self.conns.get(&id).map(|r| Arc::clone(&r))
    }

    pub fn list(&self) -> Vec<(Uuid, RemoteView)> {
        self.conns.iter().map(|e| (*e.key(), e.value().view())).collect()
    }

    /// Close an NPC's channel.
    pub fn close(&self, id: Uuid) {
        if let Some(r) = self.get(id) {
            r.close.notify_one();
        }
    }

    fn register(&self, id: Uuid, tx: mpsc::Sender<ServerMessage>, view: RemoteView) -> Arc<Remote> {
        let r = Arc::new(Remote {
            conn: self.next.fetch_add(1, Ordering::Relaxed),
            tx,
            live: Arc::default(),
            close: Notify::new(),
            acks: DashMap::new(),
            queries: DashMap::new(),
            view: Mutex::new(view),
        });
        // A reconnecting client replaces its dead predecessor.
        if let Some(old) = self.conns.insert(id, Arc::clone(&r)) {
            old.close.notify_one();
        }
        r
    }

    fn unregister(&self, id: Uuid, conn: u64) {
        if self.conns.remove_if(&id, |_, r| r.conn == conn).is_some() {
            let mut d = self.drops.entry(id).or_default();
            d.push_back(now_s());
            while d.len() > KEPT_DROPS {
                d.pop_front();
            }
        }
    }

    /// How many times this NPC's channel dropped since `since` (seconds).
    pub fn drops_since(&self, id: Uuid, since: u64) -> usize {
        self.drops.get(&id).map_or(0, |d| d.iter().filter(|t| **t >= since).count())
    }
}

/// How a remote NPC answered an order.
pub struct Answer {
    /// `None`: no acknowledgement in time (non-cooperative).
    pub first: Option<AckResult>,
    /// Further results, when `first` is [`AckResult::Accepted`].
    pub rest: mpsc::Receiver<AckResult>,
}

impl Remote {
    /// What the admin panel shows of an NPC played by a client, as for one the
    /// service runs: in game or not, what it does, where it is in its day.
    pub fn live_status(&self) -> crate::npc::manager::LiveStatus {
        let view = self.view();
        let state = view.state.unwrap_or_default();
        let text = |k: &str| state.get(k).and_then(|v| v.as_str()).map(str::to_string);
        let since = ::time::OffsetDateTime::from_unix_timestamp(view.connected_at as i64).ok();
        crate::npc::manager::LiveStatus {
            running: true,
            connected: self.live.in_game.load(Ordering::Relaxed),
            status: text("status"),
            current_action: text("action").filter(|a| a != "idle").map(|name| crate::npc::manager::CurrentAction {
                task_id: name.strip_prefix("manual:").and_then(|t| t.parse().ok()),
                source: "client",
                name,
                started_at: since.unwrap_or_else(::time::OffsetDateTime::now_utc),
            }),
            running_since: since,
        }
    }

    /// Hand it a message, if its channel has room.
    pub fn tell(&self, m: ServerMessage) -> bool {
        self.tx.try_send(m).is_ok()
    }

    pub fn view(&self) -> RemoteView {
        let mut v = self.view.lock().unwrap().clone();
        v.refused = self.live.refused.lock().unwrap().clone();
        v
    }

    pub async fn order(&self, order: Order) -> Answer {
        let (tx, mut rest) = mpsc::channel(4);
        let id = order.order_id.clone();
        self.acks.insert(id.clone(), tx);
        let sent = self.tx.try_send(ServerMessage::Order(order)).is_ok();
        let first = match sent {
            true => time::timeout(ACK_TIMEOUT, rest.recv()).await.ok().flatten(),
            false => None,
        };
        if first != Some(AckResult::Accepted) {
            self.acks.remove(&id);
        }
        Answer { first, rest }
    }

    pub async fn query(&self, kind: QueryKind, page: Option<String>, moderator: &str) -> Result<Value> {
        let query_id = Uuid::new_v4().to_string();
        let (tx, rx) = oneshot::channel();
        self.queries.insert(query_id.clone(), tx);
        let msg = ServerMessage::Query { query_id: query_id.clone(), kind, page, moderator: moderator.into() };
        let r = match self.tx.try_send(msg) {
            Ok(()) => time::timeout(ACK_TIMEOUT, rx).await.ok().and_then(|r| r.ok()),
            Err(_) => None,
        };
        self.queries.remove(&query_id);
        r.ok_or_else(|| NpcError::upstream("npc-client", 504, "no answer from the remote NPC"))
    }

    fn handle(&self, id: Uuid, msg: ClientMessage) {
        let mut view = self.view.lock().unwrap();
        view.last_seen = now_s();
        match msg {
            ClientMessage::Hello { .. }
            | ClientMessage::Act { .. }
            | ClientMessage::Skill { .. }
            | ClientMessage::Cancel { .. }
            | ClientMessage::Call { .. }
            // Management requests go on a channel of their own (`manage`).
            | ClientMessage::Declare { .. }
            | ClientMessage::NameFree { .. }
            | ClientMessage::SuggestName { .. }
            | ClientMessage::Rename { .. }
            | ClientMessage::Release { .. }
            | ClientMessage::Export { .. }
            | ClientMessage::Claim { .. } => {}
            ClientMessage::State { action, muted, last_say, model_latency_ms, status } => {
                view.state = Some(json!({
                    "action": action.as_deref().map(bound_text),
                    "muted": muted,
                    "lastSay": last_say.as_deref().map(bound_text),
                    "modelLatencyMs": model_latency_ms,
                    "status": status.as_deref().map(bound_text),
                }));
            }
            ClientMessage::Report { event, detail } => {
                let event = bound_text(&event);
                info!(npc_id = %id, %event, "report from a remote NPC");
                view.reports.push_back(json!({
                    "ts": now_s(), "event": event, "detail": detail.as_deref().map(bound_text),
                }));
                while view.reports.len() > KEPT_REPORTS {
                    view.reports.pop_front();
                }
            }
            ClientMessage::Ack { order_id, result } => {
                if let Some(tx) = self.acks.get(&order_id).map(|t| t.clone()) {
                    let _ = tx.try_send(result);
                }
                if result != AckResult::Accepted {
                    self.acks.remove(&order_id);
                }
            }
            ClientMessage::QueryResult { query_id, data, next_page } => {
                if let Some((_, tx)) = self.queries.remove(&query_id) {
                    let _ = tx.send(json!({ "data": data, "nextPage": next_page }));
                }
            }
        }
    }
}

/// `GET /gateway/control` (WebSocket upgrade).
pub async fn control(State(st): State<AppState>, ws: WebSocketUpgrade) -> Result<Response> {
    let permit = st.remotes.admit()?;
    Ok(ws.max_message_size(MAX_FRAME).max_frame_size(MAX_FRAME).on_upgrade(move |sock| async move {
        let link = link::websocket(
            sock,
            |m| match m {
                Message::Text(t) => Some(t.to_string()),
                _ => None,
            },
            |t| Message::Text(t.into()),
        );
        serve(st, link).await;
        drop(permit);
    }))
}

/// Serve the same channel over WebTransport (HTTP/3).
pub async fn listen_webtransport(
    st: AppState,
    endpoint: Arc<wtransport::Endpoint<wtransport::endpoint::endpoint_side::Server>>,
) {
    loop {
        let incoming = endpoint.accept().await;
        let Ok(permit) = st.remotes.admit() else { continue };
        let st = st.clone();
        tokio::spawn(async move {
            let opened = time::timeout(HELLO_TIMEOUT, async {
                let req = incoming.await.ok()?;
                if req.path() != "/gateway/control" {
                    req.not_found().await;
                    return None;
                }
                let conn = req.accept().await.ok()?;
                let (send, recv) = conn.accept_bi().await.ok()?;
                Some(link::webtransport(conn, send, recv))
            });
            if let Ok(Some(l)) = opened.await {
                serve(st, l).await;
            }
            drop(permit);
        });
    }
}

/// Built once per connection: the room its largest variant takes does not matter.
#[allow(clippy::large_enum_variant)]
enum Welcome {
    /// The token's NPCs; the channel then serves its client's requests. `pages`:
    /// the client reads them in several messages.
    Manage { token: db::gateway_tokens::Token, pages: bool },
    Play {
        id: Uuid,
        view: RemoteView,
        login: String,
        planet: Option<String>,
        spec: NpcSpec,
        vehicles: bool,
        services: super::services::Grants,
        limits: super::gate::Limits,
    },
}

/// Who a client is, and what its NPC runs on; or why it is turned away (and
/// whether that is final).
async fn welcome(st: &AppState, hello: ClientMessage) -> std::result::Result<Welcome, String> {
    let bad = |r: &str| Err(r.to_string());
    if check_hello(&hello).is_err() {
        return bad("incompatible protocol: update the client");
    }
    let ClientMessage::Hello { version, capabilities, key, npc, .. } = hello else { return bad("hello expected") };
    let pool = st.mgr.pool();
    let Ok(Some(token)) = db::gateway_tokens::by_key(pool, &key).await else { return bad("unknown key") };
    let Some(id) = npc else {
        return Ok(Welcome::Manage { token, pages: capabilities.iter().any(|c| c == ROSTER_PAGES) });
    };
    if !matches!(db::gateway_tokens::plays(pool, &key, id).await, Ok(true)) {
        return bad("this token does not play this NPC");
    }
    let Ok(row) = db::npcs::require(pool, id).await else { return bad("unknown NPC") };
    // What it does is its client's: the gateway knows its name and its planet only.
    let spec = NpcSpec::bare(&id.to_string(), &row.display_name);
    let view = RemoteView {
        version: bound_text(&version),
        capabilities: capabilities.iter().take(32).map(|c| bound_text(c)).collect(),
        connected_at: now_s(),
        last_seen: now_s(),
        ..Default::default()
    };
    Ok(Welcome::Play {
        id,
        view,
        login: row.login,
        planet: row.planet,
        spec,
        vehicles: token.vehicles,
        services: token.services.0,
        limits: super::gate::Limits { writes_per_hour: token.writes_per_hour, say_per_minute: token.say_per_minute },
    })
}

/// A token's NPCs as its client sees them.
async fn roster_npc(st: &AppState, id: Uuid, name: String, may_play: bool) -> RosterNpc {
    let planet = db::npcs::get(st.mgr.pool(), id).await.ok().flatten().and_then(|r| r.planet);
    let (_, _, clock) = st.mgr.svc.clock_for(planet.as_deref()).await;
    RosterNpc { id, name, clock: GameClock::read(&clock), may_play }
}

/// Requests a client may make on one management channel.
const MAX_REQUESTS: usize = 200;
/// A management channel left quiet this long is closed.
const MANAGE_IDLE: Duration = Duration::from_secs(30);

/// The token's NPCs, then its client's requests: declare, release, export,
/// claim. Each is checked against the token (its NPCs, its limit).
async fn manage(
    st: &AppState,
    token: &db::gateway_tokens::Token,
    pages: bool,
    l: &mut Link<ClientMessage, ServerMessage>,
) {
    let Ok(npcs) = db::gateway_tokens::roster(st.mgr.pool(), token).await else {
        let _ = l.tx.send(ServerMessage::Refused { reason: "unavailable".into() }).await;
        return;
    };
    let mut roster = Vec::with_capacity(npcs.len());
    // One clock per planet: a token may hold thousands of NPCs.
    let mut clocks: HashMap<Option<String>, GameClock> = HashMap::new();
    for (id, name, may_play, planet) in npcs {
        let clock = match clocks.get(&planet) {
            Some(c) => *c,
            None => {
                let c = GameClock::read(&st.mgr.svc.clock_for(planet.as_deref()).await.2);
                clocks.insert(planet, c);
                c
            }
        };
        roster.push(RosterNpc { id, name, clock, may_play });
    }
    let messages = roster_pages(roster, token.max_npcs as u32);
    if messages.len() > 1 && !pages {
        // It would take the first page for the whole, and forget its other NPCs.
        warn!(token = %token.label, "gateway client refused: too old for a roster of this size");
        let reason = "too many NPCs for this client: update it".into();
        let _ = l.tx.send(ServerMessage::Refused { reason }).await;
        return;
    }
    for m in messages {
        if l.tx.send(m).await.is_err() {
            return;
        }
    }
    let by = format!("token {}", token.label);
    for _ in 0..MAX_REQUESTS {
        let Ok(Some(msg)) = time::timeout(MANAGE_IDLE, l.rx.recv()).await else { return };
        let (request_id, outcome) = match msg {
            ClientMessage::Declare { request_id, declaration } => {
                let r = crate::npc::provision::declare(&st.mgr, token.id, &declaration, &by).await;
                (
                    request_id,
                    match r {
                        Ok(row) => Ok((Some(roster_npc(st, row.id, row.display_name, true).await), None)),
                        Err(e) => Err(e),
                    },
                )
            }
            ClientMessage::NameFree { request_id, first_name, last_name } => (
                request_id,
                crate::npc::provision::name_free(&st.mgr, first_name.trim(), last_name.trim())
                    .await
                    .map(|()| (None, None)),
            ),
            ClientMessage::SuggestName { request_id } => {
                (request_id, crate::npc::provision::suggest_name(&st.mgr).await.map(|n| (None, Some(n))))
            }
            ClientMessage::Rename { request_id, npc, first_name, last_name } => {
                let who = crate::npc::provision::Renamer::Client { token: token.id, label: &token.label };
                let r = crate::npc::provision::rename(&st.mgr, npc, &first_name, &last_name, who).await;
                if r.is_ok() {
                    // Its session ends: it comes back under its new name.
                    st.remotes.close(npc);
                }
                (
                    request_id,
                    match r {
                        Ok(row) => Ok((Some(roster_npc(st, row.id, row.display_name, true).await), None)),
                        Err(e) => Err(e),
                    },
                )
            }
            ClientMessage::Release { request_id, npc } => {
                st.remotes.close(npc);
                let r = crate::npc::provision::release(&st.mgr, token.id, npc).await;
                (request_id, r.map(|()| (None, None)))
            }
            ClientMessage::Export { request_id, npc } => {
                let mine = matches!(db::gateway_tokens::owner(st.mgr.pool(), npc).await, Ok(Some(t)) if t == token.id);
                (
                    request_id,
                    if mine {
                        st.mgr.events().info(npc, "export", format!("handed over by {by}"), None);
                        Ok((None, Some(st.transfers.export(npc, token.id))))
                    } else {
                        Err(NpcError::NotFound(format!("NPC {npc} of this token")))
                    },
                )
            }
            ClientMessage::Claim { request_id, code } => (request_id, claim(st, token, &code, &by).await),
            _ => {
                let _ = l.tx.send(ServerMessage::Refused { reason: "not on a management channel".into() }).await;
                return;
            }
        };
        let answer = match outcome {
            Ok((npc, code)) => ServerMessage::Answer { request_id, npc, code, error: None, refusal: None },
            Err(e) => {
                let refusal = match &e {
                    NpcError::BadRequest(_) => "bad_request",
                    NpcError::NotFound(_) => "not_found",
                    NpcError::Conflict(_) => "conflict",
                    NpcError::Forbidden(_) => "forbidden",
                    _ => "unavailable",
                };
                ServerMessage::Answer {
                    request_id,
                    npc: None,
                    code: None,
                    error: Some(e.to_string()),
                    refusal: Some(refusal.into()),
                }
            }
        };
        if l.tx.send(answer).await.is_err() {
            return;
        }
    }
}

/// Take the NPC a code hands over, within this token's limit. Its former
/// client loses it at once.
async fn claim(
    st: &AppState,
    token: &db::gateway_tokens::Token,
    code: &str,
    by: &str,
) -> Result<(Option<RosterNpc>, Option<String>)> {
    let (npc, from) = st.transfers.claim(code).ok_or_else(|| NpcError::NotFound("unknown or expired code".into()))?;
    let pool = st.mgr.pool();
    let moved = async {
        if db::gateway_tokens::owner(pool, npc).await? != Some(from) {
            return Err(crate::error::NpcError::Conflict("this NPC changed hands meanwhile".into()));
        }
        let mut tx = pool.begin().await?;
        db::gateway_tokens::take(&mut tx, token.id, npc).await?;
        tx.commit().await?;
        Ok(())
    }
    .await;
    if let Err(e) = moved {
        // Over its limit, say: the code stays good for another try.
        if matches!(e, crate::error::NpcError::Conflict(_)) {
            st.transfers.restore(code.to_string(), npc, from);
        }
        return Err(e);
    }
    st.remotes.close(npc);
    st.mgr.events().info(npc, "claimed", format!("taken over by {by}"), Some(json!({ "from": from, "to": token.id })));
    let row = db::npcs::require(pool, npc).await?;
    Ok((Some(roster_npc(st, npc, row.display_name, true).await), None))
}

/// May this NPC be in game now? Checked once registered, so a decision taken
/// meanwhile either shows here or finds the connection.
async fn allowed(
    st: &AppState,
    id: Uuid,
    still_plays: bool,
) -> Result<std::result::Result<Option<super::mute::Mute>, &'static str>> {
    let pool = st.mgr.pool();
    let m = db::moderation::get(pool, id).await?;
    if m.banned || m.quarantined {
        return Ok(Err("barred by moderation"));
    }
    if !still_plays {
        return Ok(Err("this NPC is no longer this token's"));
    }
    if !db::settings::get(pool).await?.npcs_enabled {
        return Ok(Err("NPCs are switched off"));
    }
    Ok(Ok(m.mute()))
}

async fn serve(st: AppState, mut l: Link<ClientMessage, ServerMessage>) {
    let Ok(Some(hello)) = time::timeout(HELLO_TIMEOUT, l.rx.recv()).await else { return };
    let key = match &hello {
        ClientMessage::Hello { key, .. } => key.clone(),
        _ => String::new(),
    };
    let (id, view, login, planet, spec, vehicles, services, limits) = match welcome(&st, hello).await {
        Ok(Welcome::Manage { token, pages }) => {
            manage(&st, &token, pages, &mut l).await;
            return;
        }
        Ok(Welcome::Play { id, view, login, planet, spec, vehicles, services, limits }) => {
            (id, view, login, planet, spec, vehicles, services, limits)
        }
        Err(reason) => {
            warn!(%reason, "gateway client refused");
            let _ = l.tx.send(ServerMessage::Refused { reason }).await;
            return;
        }
    };
    let remote = st.remotes.register(id, l.tx.clone(), view);
    let still = matches!(db::gateway_tokens::plays(st.mgr.pool(), &key, id).await, Ok(true));
    let why = match allowed(&st, id, still).await {
        Err(e) => {
            warn!(npc_id = %id, error = %e, "gateway check failed");
            "unavailable"
        }
        Ok(Err(reason)) => {
            let _ = l.tx.send(ServerMessage::Refused { reason: reason.into() }).await;
            reason
        }
        Ok(Ok(mute)) => {
            remote.live.moderation.set_mute(mute);
            info!(npc_id = %id, "remote NPC registered");
            if let Err(e) = db::npcs::touch_seen(st.mgr.pool(), id).await {
                warn!(npc_id = %id, error = %e, "cannot stamp the session");
            }
            let calls = Calls {
                relay: Arc::clone(&st.relay),
                id,
                login: login.clone(),
                grants: services,
                tx: l.tx.clone(),
                busy: Arc::new(tokio::sync::Semaphore::new(MAX_CALLS)),
                writes: Arc::new(std::sync::Mutex::new(write_bucket(limits.writes_per_hour))),
                events: st.mgr.events().clone(),
            };
            let body = Body {
                svc: Arc::clone(&st.mgr.svc),
                id,
                login,
                planet,
                spec,
                vehicles,
                limits,
                others: Arc::clone(&st.remotes),
                live: Arc::clone(&remote.live),
                out: l.tx.clone(),
            };
            let (acts, mut acts_rx) = mpsc::channel(16);
            // Ending either way drops the game session with the body.
            tokio::select! {
                why = body.run(&mut acts_rx) => why,
                why = receive(&remote, id, &mut l.rx, acts, &calls) => why,
                reason = watch(&st, id, &key) => {
                    let _ = l.tx.try_send(ServerMessage::Refused { reason: reason.into() });
                    reason
                }
                _ = remote.close.notified() => {
                    let _ = l.tx.try_send(ServerMessage::Refused { reason: "removed by the gateway".into() });
                    "closed by the gateway"
                }
            }
        }
    };
    remote.live.in_game.store(false, Ordering::Relaxed);
    st.remotes.unregister(id, remote.conn);
    remote.acks.clear();
    remote.queries.clear();
    warn!(npc_id = %id, why, "gateway client gone");
}

/// Service calls under way at once, per channel.
const MAX_CALLS: usize = 4;

/// A channel's calls to the game's services (`gateway::services`).
struct Calls {
    relay: Arc<super::services::Relay>,
    id: Uuid,
    login: String,
    grants: super::services::Grants,
    tx: mpsc::Sender<ServerMessage>,
    busy: Arc<tokio::sync::Semaphore>,
    /// The channel's writes to the game's services, per hour (`SERVICE_WRITES_PER_HOUR`).
    writes: Arc<std::sync::Mutex<super::gate::Bucket>>,
    events: crate::events::EventSink,
}

/// Writes a channel may make in an hour: its token's, else `SERVICE_WRITES_PER_HOUR`, else 600
/// (0 = no limit); a burst of a tenth of it may go at once.
fn write_bucket(token: Option<i32>) -> super::gate::Bucket {
    let per_hour: f64 = token
        .map(f64::from)
        .unwrap_or_else(|| std::env::var("SERVICE_WRITES_PER_HOUR").ok().and_then(|v| v.parse().ok()).unwrap_or(600.0));
    if per_hour <= 0.0 {
        return super::gate::Bucket::new(1e9, 1e9);
    }
    super::gate::Bucket::new(per_hour / 3600.0, (per_hour / 10.0).max(1.0))
}

impl Calls {
    fn start(&self, call_id: u64, call: super::services::ServiceCall) {
        let answer = move |status, body, error| ServerMessage::CallResult { call_id, status, body, error };
        let Ok(permit) = Arc::clone(&self.busy).try_acquire_owned() else {
            let _ = self.tx.try_send(answer(0, None, Some("too many calls under way".into())));
            return;
        };
        // A write over the hour's allowance is refused; a read is never counted.
        if super::services::route(&call, &self.grants).unwrap_or(false)
            && !self.writes.lock().unwrap().take(std::time::Instant::now())
        {
            self.events.warn(
                self.id,
                "service_write_capped",
                format!("{} {} {}", call.service, call.method.to_ascii_uppercase(), call.path),
                None,
            );
            let _ = self.tx.try_send(answer(0, None, Some("too many writes this hour".into())));
            return;
        }
        let (relay, id, login, grants, tx, events) = (
            Arc::clone(&self.relay),
            self.id,
            self.login.clone(),
            self.grants.clone(),
            self.tx.clone(),
            self.events.clone(),
        );
        tokio::spawn(async move {
            let writes = super::services::route(&call, &grants).unwrap_or(false);
            let m = match relay.call(id, &login, &call, &grants).await {
                Ok((status, body)) => {
                    if writes {
                        // Who did what, not with what: the route only.
                        let what = format!("{} {} {}", call.service, call.method.to_ascii_uppercase(), call.path);
                        events.info(id, "service_write", what, Some(json!({ "status": status })));
                    }
                    answer(status, Some(body), None)
                }
                Err(e) => answer(0, None, Some(e)),
            };
            let _ = tx.send(m).await;
            drop(permit);
        });
    }
}

/// Ends when the NPC may no longer play: disabled, deleted, key revoked…
async fn watch(st: &AppState, id: Uuid, key: &str) -> &'static str {
    loop {
        time::sleep(RECHECK).await;
        // A database hiccup is no verdict.
        let Ok(still) = db::gateway_tokens::plays(st.mgr.pool(), key, id).await else { continue };
        if let Ok(Err(why)) = allowed(st, id, still).await {
            return why;
        }
    }
}

async fn receive(
    remote: &Remote,
    id: Uuid,
    rx: &mut mpsc::Receiver<ClientMessage>,
    acts: mpsc::Sender<Request>,
    calls: &Calls,
) -> &'static str {
    let mut window = (Instant::now(), 0u32);
    loop {
        let msg = match time::timeout(SILENCE_TIMEOUT, rx.recv()).await {
            Err(_) => return "silent",
            Ok(None) => return "disconnected",
            Ok(Some(m)) => m,
        };
        if window.0.elapsed() > RATE_WINDOW {
            window = (Instant::now(), 0);
        }
        window.1 += 1;
        if window.1 > RATE_MAX {
            return "too many messages";
        }
        let (act_id, request) = match msg {
            ClientMessage::Act { act_id, act } => (act_id, Request::Act(act_id, act)),
            ClientMessage::Skill { act_id, skill } => (act_id, Request::Skill(act_id, skill)),
            // Never dropped: it stops something.
            ClientMessage::Cancel { act_id } => {
                let _ = acts.send(Request::Cancel(act_id)).await;
                continue;
            }
            ClientMessage::Call { call_id, call } => {
                calls.start(call_id, call);
                continue;
            }
            m => {
                remote.handle(id, m);
                continue;
            }
        };
        if let Err(mpsc::error::TrySendError::Full(_)) = acts.try_send(request) {
            let refused = Some("too many acts".into());
            let _ = remote.tx.try_send(ServerMessage::ActResult { act_id, refused, outcome: None });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gateway::order::OrderKind;

    fn order() -> Order {
        Order { order_id: "o1".into(), kind: OrderKind::Stop, moderator: "m".into(), reason: None, expires_at: None }
    }

    #[tokio::test]
    async fn an_order_is_acknowledged_then_finished() {
        let reg = RemoteRegistry::default();
        let (tx, mut rx) = mpsc::channel(4);
        let id = Uuid::new_v4();
        let r = reg.register(id, tx, RemoteView::default());
        let r2 = Arc::clone(&r);
        tokio::spawn(async move {
            let Some(ServerMessage::Order(o)) = rx.recv().await else { panic!() };
            for result in [AckResult::Accepted, AckResult::Done] {
                r2.handle(id, ClientMessage::Ack { order_id: o.order_id.clone(), result });
            }
        });
        let mut a = r.order(order()).await;
        assert_eq!(a.first, Some(AckResult::Accepted));
        assert_eq!(a.rest.recv().await, Some(AckResult::Done));
        assert!(r.acks.is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn a_client_that_never_answers_is_non_cooperative() {
        let reg = RemoteRegistry::default();
        let (tx, _rx) = mpsc::channel(4);
        let r = reg.register(Uuid::new_v4(), tx, RemoteView::default());
        assert!(r.order(order()).await.first.is_none());
        assert!(r.query(QueryKind::MemoryList { filter: None }, None, "m").await.is_err());
    }

    #[tokio::test]
    async fn a_reconnect_replaces_the_old_channel_whose_end_is_harmless() {
        let reg = RemoteRegistry::default();
        let id = Uuid::new_v4();
        let old = reg.register(id, mpsc::channel(1).0, RemoteView::default());
        let new = reg.register(id, mpsc::channel(1).0, RemoteView::default());
        old.close.notified().await;
        reg.unregister(id, old.conn);
        assert_eq!(reg.get(id).unwrap().conn, new.conn);
    }
}

#[cfg(test)]
mod health_tests {
    use super::*;

    #[test]
    fn a_dropped_channel_is_counted_for_the_hour_and_refusals_by_reason() {
        let reg = RemoteRegistry::default();
        let (tx, _rx) = mpsc::channel(1);
        let id = Uuid::new_v4();
        let r = reg.register(id, tx, RemoteView::default());
        r.live.note_refusal("too many acts");
        r.live.note_refusal("too many acts");
        r.live.note_refusal("busy");
        let v = reg.get(id).unwrap().view();
        assert_eq!(v.refused.get("too many acts"), Some(&2));
        assert_eq!(v.refused.get("busy"), Some(&1));
        assert_eq!(reg.drops_since(id, 0), 0, "still connected");
        reg.unregister(id, r.conn);
        assert_eq!(reg.drops_since(id, 0), 1);
        assert_eq!(reg.drops_since(id, now_s() + 10), 0, "none since later");
        // A replaced connection's late unregister is no drop of the new one.
        let (tx2, _rx2) = mpsc::channel(1);
        let new = reg.register(id, tx2, RemoteView::default());
        reg.unregister(id, r.conn);
        assert_eq!(reg.drops_since(id, 0), 1);
        assert!(reg.get(id).is_some_and(|c| c.conn == new.conn));
    }
}
