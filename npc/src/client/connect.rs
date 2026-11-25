//! Opening the gateway: WebTransport or WebSocket, by the URL's scheme.

use std::time::Duration;

use tokio::time;
use tokio_tungstenite::{connect_async, tungstenite::Message};
use wtransport::{ClientConfig as WtConfig, Endpoint};

use super::ClientConfig;
use crate::{
    error::{NpcError, Result},
    gateway::{
        control::{ClientMessage, ServerMessage},
        link::{self, Link},
    },
};

const DIAL_TIMEOUT: Duration = Duration::from_secs(10);

pub async fn open(url: &str, cfg: &ClientConfig) -> Result<Link<ServerMessage, ClientMessage>> {
    let dial = async {
        if url.starts_with("https://") {
            webtransport(url, cfg.wt_insecure).await
        } else {
            let (ws, _) = connect_async(url).await.map_err(|e| NpcError::WebSocket(e.to_string()))?;
            Ok(link::websocket(
                ws,
                |m| match m {
                    Message::Text(t) => Some(t.to_string()),
                    _ => None,
                },
                |t| Message::Text(t.into()),
            ))
        }
    };
    time::timeout(DIAL_TIMEOUT, dial).await.unwrap_or_else(|_| Err(NpcError::WebSocket("timeout".into())))
}

async fn webtransport(url: &str, insecure: bool) -> Result<Link<ServerMessage, ClientMessage>> {
    fn err(e: impl std::fmt::Display) -> NpcError {
        NpcError::WebSocket(format!("WebTransport: {e}"))
    }
    let b = WtConfig::builder().with_bind_default();
    let cfg = if insecure { b.with_no_cert_validation().build() } else { b.with_native_certs().build() };
    let conn = Endpoint::client(cfg).map_err(err)?.connect(url).await.map_err(err)?;
    let (send, recv) = conn.open_bi().await.map_err(err)?.await.map_err(err)?;
    Ok(link::webtransport(conn, send, recv))
}
