//! Client end of the control channel (`NPC_CLIENT.md` §4.4): obeys moderation
//! orders. Without a channel the NPC falls silent after a grace delay, as the
//! compliance rule asks (`NPC_GATEWAY.md` §3).

use std::{sync::Arc, time::Duration};

use futures_util::{SinkExt, StreamExt};
use tokio::{sync::mpsc, time};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{Error as WsError, Message, client::IntoClientRequest},
};
use tracing::{info, warn};

use super::Client;
use crate::{
    error::{NpcError, Result},
    gateway::{
        Role,
        control::{AckResult, ClientMessage, MAX_FRAME, PROTOCOL_VERSION, QueryKind, ServerMessage},
        now_s,
        order::{Order, OrderKind},
        slot::MoveOutcome,
    },
};

const STATE_EVERY: Duration = Duration::from_secs(10);
const GRACE: Duration = Duration::from_secs(60);
const SILENT: Duration = Duration::from_secs(45);
const RETRY: Duration = Duration::from_secs(5);
const DIAL_TIMEOUT: Duration = Duration::from_secs(15);
/// A move refused at once is answered `refused`; past this it is under way.
const FIRST_ANSWER: Duration = Duration::from_secs(2);

enum End {
    Lost,
    /// The gateway expelled this NPC.
    Expelled(&'static str),
}

/// Keep the channel up. Returns only when the NPC must leave the game.
pub async fn run(client: Arc<Client>, url: &str) -> Result<()> {
    let mut lost_at = time::Instant::now();
    loop {
        match open(&client, url).await {
            Ok(ws) => {
                if let End::Expelled(why) = session(&client, ws).await {
                    warn!(why, "expelled by moderation");
                    return Ok(());
                }
                warn!("control channel lost");
                lost_at = time::Instant::now();
            }
            Err(e @ (NpcError::Forbidden(_) | NpcError::Conflict(_))) => return Err(e),
            Err(e) => warn!(error = %e, "control channel unavailable"),
        }
        time::sleep(RETRY).await;
        // A short cut costs nothing; a longer one silences the NPC.
        if lost_at.elapsed() >= GRACE {
            client.moderation.set_channel_lost(true);
        }
    }
}

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn open(client: &Client, url: &str) -> Result<Ws> {
    let ws_err = |e: String| NpcError::WebSocket(e);
    let token = client.tokens.token().await?;
    let mut req = url.into_client_request().map_err(|e| ws_err(e.to_string()))?;
    let bearer = format!("Bearer {token}").parse().map_err(|_| ws_err("unusable token".into()))?;
    req.headers_mut().insert("authorization", bearer);
    match time::timeout(DIAL_TIMEOUT, connect_async(req)).await {
        Ok(Ok((ws, _))) => Ok(ws),
        Ok(Err(WsError::Http(r))) if r.status() == 403 => Err(NpcError::Forbidden("the gateway refuses this account".into())),
        Ok(Err(WsError::Http(r))) if r.status() == 409 => Err(NpcError::Conflict("the gateway already runs this NPC".into())),
        Ok(Err(e)) => Err(ws_err(e.to_string())),
        Err(_) => Err(ws_err("timeout".into())),
    }
}

async fn session(client: &Arc<Client>, ws: Ws) -> End {
    let (mut sink, mut stream) = ws.split();
    let (tx, mut rx) = mpsc::channel::<ClientMessage>(32);
    let _ = tx
        .send(ClientMessage::Hello {
            version: env!("CARGO_PKG_VERSION").into(),
            protocol: PROTOCOL_VERSION,
            capabilities: ["quiet", "move", "memory"].map(String::from).to_vec(),
        })
        .await;
    let mut tick = time::interval(STATE_EVERY);
    let mut expelled = None;
    let mut heard = time::Instant::now();
    info!("control channel open");
    loop {
        tokio::select! {
            out = rx.recv() => {
                let Some(out) = out else { return End::Lost };
                let Ok(t) = serde_json::to_string(&out) else { continue };
                if t.len() > MAX_FRAME {
                    warn!("answer too large for the control channel; dropped");
                    continue;
                }
                let sent = time::timeout(DIAL_TIMEOUT, sink.send(Message::Text(t))).await;
                if !matches!(sent, Ok(Ok(()))) {
                    return End::Lost;
                }
                // Leave once the acknowledgement is on the wire.
                if let (Some(why), ClientMessage::Ack { .. }) = (expelled, &out) {
                    let _ = sink.close().await;
                    return End::Expelled(why);
                }
            }
            // The gateway pings: without a word from it the line is dead.
            _ = time::sleep_until(heard + SILENT) => return End::Lost,
            _ = tick.tick() => {
                let _ = tx.try_send(ClientMessage::State {
                    action: client.status.borrow().clone(),
                    muted: client.moderation.is_silenced(),
                    last_say: None,
                    model_latency_ms: None,
                });
            }
            msg = stream.next() => {
                heard = time::Instant::now();
                let text = match msg {
                    Some(Ok(Message::Text(t))) => t,
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return End::Lost,
                    Some(Ok(_)) => continue,
                };
                match serde_json::from_str::<ServerMessage>(&text) {
                    Ok(ServerMessage::Order(o)) => {
                        if let Some(why) = obey(client, o, &tx).await {
                            expelled = Some(why);
                        }
                    }
                    Ok(ServerMessage::Query { query_id, kind, page, moderator }) => {
                        info!(%moderator, "moderation reads this NPC's memory");
                        let _ = tx.try_send(answer(client, query_id, kind, page));
                    }
                    Err(e) => warn!(error = %e, "unreadable gateway message"),
                }
            }
        }
    }
}

fn answer(client: &Client, query_id: String, kind: QueryKind, page: Option<String>) -> ClientMessage {
    let (data, next_page) = match kind {
        QueryKind::MemoryList { filter } => {
            let (notes, next) = client.memory.list(filter.as_deref(), page.as_deref());
            (serde_json::json!(notes), next)
        }
        QueryKind::MemoryGet { memory_id } => (serde_json::json!(client.memory.get(&memory_id)), None),
    };
    ClientMessage::QueryResult { query_id, data, next_page }
}

/// Carry out an order and acknowledge it; `Some` when the NPC must leave.
async fn obey(client: &Arc<Client>, o: Order, tx: &mpsc::Sender<ClientMessage>) -> Option<&'static str> {
    info!(order = o.kind.name(), moderator = %o.moderator, reason = ?o.reason, "moderation order");
    let ack = |result| ClientMessage::Ack { order_id: o.order_id.clone(), result };
    if o.expires_at.is_some_and(|t| now_s() > t) {
        let _ = tx.try_send(ack(AckResult::Refused));
        return None;
    }
    // The gateway opens every channel with one of these two: from then on
    // whether this NPC may speak is known.
    let mut leave = None;
    let result = match &o.kind {
        // The gateway has already capped the duration to the moderator's right.
        OrderKind::Quiet { duration_s } => {
            match client.moderation.quiet(Role::Admin, &o.moderator, o.reason.as_deref(), *duration_s) {
                Ok(_) => {
                    client.moderation.set_channel_lost(false);
                    AckResult::Done
                }
                Err(_) => AckResult::Failed,
            }
        }
        OrderKind::Unquiet => {
            client.moderation.set_mute(None);
            client.moderation.set_channel_lost(false);
            AckResult::Done
        }
        OrderKind::Forget { memory_id } => match client.memory.forget(memory_id.as_deref()) {
            Ok(n) if n > 0 || memory_id.is_none() => AckResult::Done,
            _ => AckResult::Failed,
        },
        OrderKind::Kick => {
            leave = Some("kick");
            AckResult::Done
        }
        OrderKind::Quarantine => {
            leave = Some("quarantine");
            AckResult::Done
        }
        OrderKind::BanWorker => {
            leave = Some("ban");
            AckResult::Done
        }
        kind if kind.is_movement() => {
            if client.status.borrow().is_none() {
                AckResult::Failed
            } else {
                let mut done = client.moderation.command(kind.clone());
                let (tx, id) = (tx.clone(), o.order_id.clone());
                tokio::spawn(async move {
                    let result = |r| match r {
                        Ok(MoveOutcome::Done) => AckResult::Done,
                        Ok(MoveOutcome::Refused(_)) => AckResult::Refused,
                        Ok(MoveOutcome::Failed(_)) | Err(_) => AckResult::Failed,
                    };
                    let last = match time::timeout(FIRST_ANSWER, &mut done).await {
                        Ok(r) => result(r),
                        Err(_) => {
                            let a = ClientMessage::Ack { order_id: id.clone(), result: AckResult::Accepted };
                            let _ = tx.send(a).await;
                            result(done.await)
                        }
                    };
                    let _ = tx.send(ClientMessage::Ack { order_id: id, result: last }).await;
                });
                return None;
            }
        }
        _ => AckResult::Refused,
    };
    let _ = tx.try_send(ack(result));
    leave
}
