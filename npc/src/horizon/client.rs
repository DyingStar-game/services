//! Async WebSocket client for the Horizon Godot-client protocol.
//!
//! Usage:
//! ```ignore
//! let (sender, mut receiver, my_uuid) = HorizonClient::connect(url, token).await?;
//! sender.send(player_action(...)).await?;
//! while let Some(frame) = receiver.recv().await { ... }
//! ```

use std::{sync::Arc, time::Duration};

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::{net::TcpStream, sync::mpsc, time};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{protocol::frame::coding::CloseCode, protocol::CloseFrame, Message},
    MaybeTlsStream, WebSocketStream,
};
use tracing::{debug, info, warn};

use crate::{
    config::{Config, HorizonTransport},
    error::{NpcError, Result},
    gateway::{skill::Desk, slot::Moderation},
    horizon::{
        gorc,
        messages::{OutboundEnvelope, RawFrame, StandardizedFrame},
    },
};

type WsStream = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// Sender side of an active Horizon connection. Cheap to clone; messages are
/// queued onto an mpsc and serialised by the writer task.
#[derive(Clone)]
pub struct HorizonSender {
    tx: mpsc::Sender<Value>,
    /// Moderation of the NPC speaking through this sender (`None`: unmoderated).
    moderation: Option<Arc<Moderation>>,
    /// `npc-client`: vehicle skills are the gateway's to carry out.
    desk: Option<Arc<Desk>>,
}

impl HorizonSender {
    /// Subject everything sent from here on to an NPC's moderation.
    pub fn moderated(mut self, moderation: Arc<Moderation>) -> Self {
        self.moderation = Some(moderation);
        self
    }

    pub fn with_desk(mut self, desk: Arc<Desk>) -> Self {
        self.desk = Some(desk);
        self
    }

    pub fn desk(&self) -> Option<&Desk> {
        self.desk.as_deref()
    }

    /// May this NPC not speak right now?
    pub fn is_silenced(&self) -> bool {
        self.moderation.as_ref().is_some_and(|m| m.is_silenced())
    }

    /// Send an arbitrary outbound envelope `{namespace, event, data}`. Every
    /// spoken line goes through here, whichever action says it, so this is
    /// where a silenced NPC's `dialog` is dropped (`NPC_GATEWAY.md` §6.1).
    pub async fn send(&self, namespace: &str, event: &str, data: Value) -> Result<()> {
        if data.get("action").and_then(Value::as_str) == Some("dialog") && self.is_silenced() {
            debug!("speech dropped: NPC silenced by moderation");
            return Ok(());
        }
        let env = OutboundEnvelope { namespace, event, data };
        let v = serde_json::to_value(&env)?;
        self.tx.send(v).await.map_err(|e| NpcError::WebSocket(format!("send channel closed: {e}")))
    }

    /// Send one of the acts a client may do ([`crate::gateway::act::Act`]), as the game message it stands for:
    /// the one place that message's shape is written. `my_uuid`: the NPC's own player id (a line is signed with it).
    pub async fn act(&self, act: &crate::gateway::act::Act, my_uuid: &str) -> Result<()> {
        self.send("player", "client_action", act.to_message(my_uuid)).await
    }

    /// Test-only constructor.
    #[doc(hidden)]
    pub fn __test_new(tx: mpsc::Sender<Value>) -> Self {
        Self { tx, moderation: None, desk: None }
    }

    /// A sender over a transport's writer task (see [`super::webtransport`]).
    pub(crate) fn from_channel(tx: mpsc::Sender<Value>) -> Self {
        Self { tx, moderation: None, desk: None }
    }
}

/// Receiver side: a stream of normalised inbound frames.
pub type HorizonReceiver = mpsc::Receiver<StandardizedFrame>;

pub struct HorizonClient;

impl HorizonClient {
    /// Connect the way `cfg.horizon_transport` says: WebSocket + JSON to
    /// `horizon_url`, or WebTransport + bitcode to `horizon_wt_url`.
    pub async fn connect_with_config(cfg: &Config, token: &str) -> Result<(HorizonSender, HorizonReceiver, String)> {
        match cfg.horizon_transport {
            HorizonTransport::WebSocketJson => Self::connect(&cfg.horizon_url, token).await,
            HorizonTransport::WebTransportBitcode => super::webtransport::connect(cfg, token).await,
        }
    }

    /// Connect, send `player/init { token }`, await `init_ack`, then start
    /// reader & writer tasks. Returns a sender, a receiver and the assigned
    /// player UUID.
    pub async fn connect(url: &str, token: &str) -> Result<(HorizonSender, HorizonReceiver, String)> {
        info!(%url, "connecting to Horizon");
        let (ws, _resp) = connect_async(url).await.map_err(|e| NpcError::WebSocket(format!("dial {url}: {e}")))?;

        let (sender, receiver, my_uuid) = handshake_and_split(ws, token).await?;
        Ok((sender, receiver, my_uuid))
    }

    /// Like `connect`, but keeps retrying with exponential backoff. Yields
    /// when a connection is established successfully.
    pub async fn connect_with_retry(cfg: &Config, url: &str, token: &str) -> (HorizonSender, HorizonReceiver, String) {
        let mut backoff = cfg.reconnect_backoff_initial_ms;
        loop {
            let attempt = if cfg.horizon_transport == HorizonTransport::WebSocketJson {
                Self::connect(url, token).await
            } else {
                Self::connect_with_config(cfg, token).await
            };
            match attempt {
                Ok(t) => return t,
                Err(e) => {
                    warn!(error = %e, backoff_ms = backoff, "Horizon connect failed; retrying");
                    time::sleep(Duration::from_millis(backoff)).await;
                    backoff = (backoff.saturating_mul(2)).min(cfg.reconnect_backoff_max_ms);
                }
            }
        }
    }
}

async fn handshake_and_split(mut ws: WsStream, token: &str) -> Result<(HorizonSender, HorizonReceiver, String)> {
    // 1. Send player/init.
    let init = json!({
        "namespace": "player",
        "event": "init",
        "data": { "token": token, "is_npc": true },
    });
    ws.send(Message::Text(init.to_string())).await.map_err(|e| NpcError::WebSocket(format!("send init: {e}")))?;

    // 2. Await init_ack (skip pings / non-text frames).
    let my_uuid = loop {
        match ws.next().await {
            Some(Ok(Message::Text(t))) => {
                let raw: RawFrame =
                    serde_json::from_str(&t).map_err(|e| NpcError::Protocol(format!("init reply parse: {e}")))?;
                match gorc::standardize(raw) {
                    StandardizedFrame::InitAck { player_id } => break player_id,
                    StandardizedFrame::Error { message } => {
                        return Err(NpcError::Protocol(format!("server rejected init: {message}")));
                    }
                    other => {
                        debug!(?other, "ignoring frame before init_ack");
                    }
                }
            }
            Some(Ok(Message::Ping(p))) => {
                let _ = ws.send(Message::Pong(p)).await;
            }
            Some(Ok(Message::Close(_))) | None => {
                return Err(NpcError::WebSocket("closed before init_ack".into()));
            }
            Some(Ok(_)) => {}
            Some(Err(e)) => {
                return Err(NpcError::WebSocket(format!("recv during init: {e}")));
            }
        }
    };
    info!(%my_uuid, "Horizon handshake complete");

    // 3. Split & spawn IO tasks.
    let (mut sink, mut stream) = ws.split();
    let (out_tx, mut out_rx) = mpsc::channel::<Value>(64);
    let (in_tx, in_rx) = mpsc::channel::<StandardizedFrame>(256);

    // Writer task.
    tokio::spawn(async move {
        while let Some(v) = out_rx.recv().await {
            let msg = Message::Text(v.to_string());
            if let Err(e) = sink.send(msg).await {
                warn!(error = %e, "Horizon writer error");
                break;
            }
        }
        let _ = sink
            .send(Message::Close(Some(CloseFrame { code: CloseCode::Normal, reason: "client closing".into() })))
            .await;
        debug!("Horizon writer task ended");
    });

    // Reader task.
    let in_tx_for_reader = in_tx.clone();
    tokio::spawn(async move {
        while let Some(msg) = stream.next().await {
            match msg {
                Ok(Message::Text(t)) => match serde_json::from_str::<RawFrame>(&t) {
                    Ok(raw) => {
                        tracing::trace!(target: "npc::horizon::raw", payload = %t, "frame");
                        let f = gorc::standardize(raw);
                        if in_tx_for_reader.send(f).await.is_err() {
                            break;
                        }
                    }
                    Err(e) => warn!(error = %e, payload = %t, "drop unparseable frame"),
                },
                Ok(Message::Ping(_)) | Ok(Message::Pong(_)) => {}
                Ok(Message::Binary(b)) => {
                    debug!(len = b.len(), "ignoring binary frame");
                }
                Ok(Message::Close(_)) | Ok(Message::Frame(_)) | Err(_) => {
                    break;
                }
            }
        }
        debug!("Horizon reader task ended");
    });

    Ok((HorizonSender::from_channel(out_tx), in_rx, my_uuid))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gateway::Role;

    #[tokio::test]
    async fn a_silenced_npc_says_nothing_but_still_acts() {
        let (tx, mut rx) = mpsc::channel(8);
        let m = Arc::new(Moderation::default());
        let s = HorizonSender::__test_new(tx).moderated(Arc::clone(&m));
        m.quiet(Role::Moderator, "mod", None, Some(60)).unwrap();
        s.send("player", "client_action", json!({"action": "dialog", "text": "x"})).await.unwrap();
        s.send("player", "client_action", json!({"action": "npc_go_to_position"})).await.unwrap();
        assert_eq!(rx.try_recv().unwrap()["data"]["action"], "npc_go_to_position");
        assert!(rx.try_recv().is_err());
        m.set_mute(None);
        s.send("player", "client_action", json!({"action": "dialog", "text": "x"})).await.unwrap();
        assert_eq!(rx.try_recv().unwrap()["data"]["action"], "dialog");
    }
}
