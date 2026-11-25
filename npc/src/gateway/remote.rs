//! Server side of the control channel (`NPC_GATEWAY.md` §8): remote NPCs
//! connect with their game token (`sub` = NPC id) and receive orders.
//!
//! Nothing a client says is trusted beyond "this is NPC `sub`": messages are
//! bounded, rate limited, and the sanctions are kept here.

use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use axum::{
    extract::{
        State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::HeaderMap,
    response::Response,
};
use dashmap::DashMap;
use futures_util::{SinkExt, StreamExt};
use serde::Serialize;
use serde_json::{Value, json};
use tokio::{
    sync::{Notify, mpsc, oneshot},
    time::{self, Instant},
};
use tracing::{info, warn};
use uuid::Uuid;

use super::{
    control::{
        AckResult, ClientMessage, MAX_FRAME, QueryKind, ServerMessage, bound_text, check_hello,
    },
    now_s,
    order::{Order, OrderKind},
};
use crate::{
    db,
    error::{NpcError, Result},
    state::AppState,
};

const HELLO_TIMEOUT: Duration = Duration::from_secs(10);
/// A client reports its state far more often than this.
const SILENCE_TIMEOUT: Duration = Duration::from_secs(45);
/// First acknowledgement of an order, answer to a query.
pub const ACK_TIMEOUT: Duration = Duration::from_secs(5);
const PING_EVERY: Duration = Duration::from_secs(15);
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_CONNECTIONS: usize = 500;
const RATE_WINDOW: Duration = Duration::from_secs(10);
const RATE_MAX: u32 = 60;
const KEPT_REPORTS: usize = 50;

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteView {
    pub version: String,
    pub capabilities: Vec<String>,
    pub connected_at: u64,
    pub last_seen: u64,
    pub state: Option<Value>,
    pub reports: VecDeque<Value>,
}

pub struct Remote {
    conn: u64,
    tx: mpsc::Sender<ServerMessage>,
    close: Notify,
    acks: DashMap<String, mpsc::Sender<AckResult>>,
    queries: DashMap<String, oneshot::Sender<Value>>,
    view: Mutex<RemoteView>,
}

#[derive(Default)]
pub struct RemoteRegistry {
    next: AtomicU64,
    conns: DashMap<Uuid, Arc<Remote>>,
}

impl RemoteRegistry {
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
        self.conns.remove_if(&id, |_, r| r.conn == conn);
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
    pub fn view(&self) -> RemoteView {
        self.view.lock().unwrap().clone()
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
            ClientMessage::Hello { .. } => {}
            ClientMessage::State { action, muted, last_say, model_latency_ms } => {
                view.state = Some(json!({
                    "action": action.as_deref().map(bound_text),
                    "muted": muted,
                    "lastSay": last_say.as_deref().map(bound_text),
                    "modelLatencyMs": model_latency_ms,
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
pub async fn control(
    State(st): State<AppState>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Result<Response> {
    let (caller, exp) = st.auth.authenticate(&headers).await?;
    let m = db::moderation::get(st.mgr.pool(), caller.id).await?;
    if m.banned || m.quarantined {
        return Err(NpcError::Forbidden("this account is barred from the gateway".into()));
    }
    // An NPC run by this service is moderated here, not by a client claiming it.
    if st.mgr.moderation_of(caller.id).await.is_some() {
        return Err(NpcError::Conflict("this NPC runs in the npc service".into()));
    }
    if st.remotes.conns.len() >= MAX_CONNECTIONS {
        return Err(NpcError::upstream("gateway", 503, "too many control channels"));
    }
    Ok(ws
        .max_message_size(MAX_FRAME)
        .max_frame_size(MAX_FRAME)
        .on_upgrade(move |sock| serve(st, caller.id, exp, sock)))
}

async fn serve(st: AppState, id: Uuid, exp: Option<u64>, sock: WebSocket) {
    let (mut sink, mut stream) = sock.split();
    let hello = match time::timeout(HELLO_TIMEOUT, stream.next()).await {
        Ok(Some(Ok(Message::Text(t)))) => serde_json::from_str::<ClientMessage>(&t).ok(),
        _ => None,
    };
    let view = match hello {
        Some(h) if check_hello(&h).is_ok() => match h {
            ClientMessage::Hello { version, capabilities, .. } => RemoteView {
                version: bound_text(&version),
                capabilities: capabilities.iter().take(32).map(|c| bound_text(c)).collect(),
                connected_at: now_s(),
                last_seen: now_s(),
                ..Default::default()
            },
            _ => return,
        },
        _ => {
            warn!(npc_id = %id, "control channel refused: no compatible hello");
            let _ = sink.send(Message::Close(None)).await;
            return;
        }
    };
    let (tx, mut rx) = mpsc::channel::<ServerMessage>(32);
    let remote = st.remotes.register(id, tx, view);
    info!(npc_id = %id, "remote NPC registered");

    // Sanctions are read once registered, so one taken meanwhile is not missed:
    // it either shows here or finds this channel.
    let stored = match db::moderation::get(st.mgr.pool(), id).await {
        Ok(m) if !m.banned && !m.quarantined => m.mute(),
        _ => {
            st.remotes.unregister(id, remote.conn);
            return;
        }
    };
    // Every channel opens with the silence in force, or its absence: until
    // then the client does not know whether it may speak.
    let mute = super::mute::MuteState::restored(stored);
    let (kind, by, reason) = match mute.active(now_s()) {
        Some(m) => (
            OrderKind::Quiet { duration_s: m.until_s.map(|u| u.saturating_sub(now_s())) },
            m.by.clone(),
            m.reason.clone(),
        ),
        None => (OrderKind::Unquiet, "gateway".to_string(), None),
    };
    let order_id = Uuid::new_v4().to_string();
    let _ = remote.tx.try_send(ServerMessage::Order(Order { order_id, kind, moderator: by, reason, expires_at: None }));

    // A token outlives its channel: the client comes back with a fresh one.
    let expiry = time::sleep(Duration::from_secs(
        exp.map(|e| e.saturating_sub(now_s())).unwrap_or(86_400).min(86_400),
    ));
    tokio::pin!(expiry);
    let mut ping = time::interval(PING_EVERY);
    let mut last = Instant::now();
    let mut window = (Instant::now(), 0u32);
    let why = loop {
        tokio::select! {
            _ = &mut expiry => break "token expired",
            _ = remote.close.notified() => break "closed by the gateway",
            _ = time::sleep_until(last + SILENCE_TIMEOUT) => break "silent",
            _ = ping.tick() => {
                match time::timeout(WRITE_TIMEOUT, sink.send(Message::Ping(Default::default()))).await {
                    Ok(Ok(())) => {}
                    _ => break "write failed",
                }
            }
            out = rx.recv() => {
                let Some(out) = out else { break "closed" };
                let Ok(text) = serde_json::to_string(&out) else { continue };
                match time::timeout(WRITE_TIMEOUT, sink.send(Message::Text(text.into()))).await {
                    Ok(Ok(())) => {}
                    _ => break "write failed",
                }
            }
            msg = stream.next() => {
                let Some(Ok(msg)) = msg else { break "disconnected" };
                if window.0.elapsed() > RATE_WINDOW {
                    window = (Instant::now(), 0);
                }
                window.1 += 1;
                if window.1 > RATE_MAX {
                    break "too many messages";
                }
                match msg {
                    Message::Text(t) => match serde_json::from_str::<ClientMessage>(&t) {
                        Ok(m) => {
                            last = Instant::now();
                            remote.handle(id, m);
                        }
                        Err(_) => break "unreadable message",
                    },
                    Message::Close(_) => break "closed by the client",
                    _ => {}
                }
            }
        }
    };
    // Flush what was queued before a requested close (a kick order).
    while let Ok(out) = rx.try_recv() {
        if let Ok(t) = serde_json::to_string(&out) {
            let _ = time::timeout(WRITE_TIMEOUT, sink.send(Message::Text(t.into()))).await;
        }
    }
    let _ = time::timeout(WRITE_TIMEOUT, sink.send(Message::Close(None))).await;
    st.remotes.unregister(id, remote.conn);
    remote.acks.clear();
    remote.queries.clear();
    warn!(npc_id = %id, why, "control channel ended");
}

#[cfg(test)]
mod tests {
    use super::*;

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
