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
            webtransport(url, cfg.wt_insecure, cfg.wt_ca.as_deref()).await
        } else {
            let (ws, _) = connect_async(url).await.map_err(|e| NpcError::WebSocket(e.to_string()))?;
            Ok(link::websocket(
                ws,
                |m| match m {
                    Message::Text(t) => Some(t.to_string()),
                    _ => None,
                },
                Message::Text,
            ))
        }
    };
    time::timeout(DIAL_TIMEOUT, dial).await.unwrap_or_else(|_| Err(NpcError::WebSocket("timeout".into())))
}

async fn webtransport(
    url: &str,
    insecure: bool,
    ca: Option<&std::path::Path>,
) -> Result<Link<ServerMessage, ClientMessage>> {
    fn err(e: impl std::fmt::Display) -> NpcError {
        NpcError::WebSocket(format!("WebTransport: {e}"))
    }
    let b = WtConfig::builder().with_bind_default();
    let cfg = match (insecure, ca) {
        (true, _) => b.with_no_cert_validation().build(),
        // The system's authorities, and this one: the gateway's own certificate
        // (the cluster client, where it is not signed by a public authority).
        (false, Some(ca)) => b.with_custom_tls(trusting(ca).await.map_err(err)?).build(),
        (false, None) => b.with_native_certs().build(),
    };
    let conn = Endpoint::client(cfg).map_err(err)?.connect(url).await.map_err(err)?;
    let (send, recv) = conn.open_bi().await.map_err(err)?.await.map_err(err)?;
    Ok(link::webtransport(conn, send, recv))
}

/// TLS that trusts the system's authorities and the certificates of `ca` (PEM).
async fn trusting(ca: &std::path::Path) -> std::result::Result<wtransport::tls::rustls::ClientConfig, String> {
    let mut roots = wtransport::tls::build_native_cert_store();
    let chain =
        wtransport::tls::CertificateChain::load_pemfile(ca).await.map_err(|e| format!("{}: {e}", ca.display()))?;
    for c in chain.as_slice() {
        roots.add(c.der().to_vec().into()).map_err(|e| format!("{}: {e}", ca.display()))?;
    }
    Ok(wtransport::tls::client::build_default_tls_config(std::sync::Arc::new(roots), None))
}

#[cfg(test)]
mod tests {
    use super::*;
    use wtransport::{Identity, ServerConfig};

    /// The cluster client opens the gateway over WebTransport by its in-cluster
    /// name, trusting its certificate (mounted), not skipping the check.
    #[tokio::test]
    async fn the_gateway_is_trusted_by_its_own_certificate() {
        let id = Identity::self_signed(["127.0.0.1"]).unwrap();
        let dir = std::env::temp_dir().join(format!("npc-ca-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let ca = dir.join("ca.crt");
        id.certificate_chain().store_pemfile(&ca).await.unwrap();
        let server = wtransport::Endpoint::server(
            ServerConfig::builder().with_bind_address("127.0.0.1:0".parse().unwrap()).with_identity(id).build(),
        )
        .unwrap();
        let port = server.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Some(incoming) = Some(server.accept().await) {
                if let Ok(req) = incoming.await {
                    if let Ok(c) = req.accept().await {
                        tokio::spawn(async move {
                            if let Ok((_s, _r)) = c.accept_bi().await {
                                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                            }
                        });
                    }
                }
            }
        });
        let url = format!("https://127.0.0.1:{port}/gateway/control");
        let ok = time::timeout(DIAL_TIMEOUT, webtransport(&url, false, Some(&ca))).await.unwrap();
        assert!(ok.is_ok(), "trusted by its own certificate: {:?}", ok.err());
        let refused = time::timeout(DIAL_TIMEOUT, webtransport(&url, false, None)).await.unwrap();
        assert!(refused.is_err(), "not without it");
    }
}
