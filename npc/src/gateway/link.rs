//! One message channel, whatever carries it: WebSocket, or WebTransport
//! (HTTP/3) where positions travel as datagrams so a lost one delays nothing.

use std::{
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::Duration,
};

use futures_util::{Sink, SinkExt, Stream, StreamExt};
use serde::{de::DeserializeOwned, Serialize};
use tokio::{sync::mpsc, time};
use wtransport::{Connection, RecvStream, SendStream};

use super::control::MAX_FRAME;

/// The peer would refuse it: it is not sent, and whoever wrote it must know.
fn too_large(bytes: usize) {
    tracing::error!(bytes, max = MAX_FRAME, "message too large for the gateway's channel: not sent");
}

const QUEUE: usize = 64;
/// How long a closing side waits for the other.
const CLOSE_WAIT: Duration = Duration::from_secs(2);
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

/// May this message be lost?
pub trait Lossy {
    fn lossy(&self) -> bool;
}

#[derive(Debug, Default)]
pub struct Stats {
    pub bytes_in: AtomicU64,
    pub datagrams_in: AtomicU64,
}

/// `rx` ends when the peer is gone or speaks nonsense; dropping `tx` flushes
/// what is queued and closes.
pub struct Link<I, O> {
    pub rx: mpsc::Receiver<I>,
    pub tx: mpsc::Sender<O>,
    pub stats: Arc<Stats>,
}

/// Over a WebSocket, given how to read and make its text frames.
pub fn websocket<M, E, W, I, O>(ws: W, text: fn(M) -> Option<String>, frame: fn(String) -> M) -> Link<I, O>
where
    M: Send + 'static,
    E: Send + 'static,
    W: Stream<Item = Result<M, E>> + Sink<M> + Send + 'static,
    I: DeserializeOwned + Send + 'static,
    O: Serialize + Send + 'static,
{
    let (mut sink, mut stream) = ws.split();
    let (in_tx, rx) = mpsc::channel(QUEUE);
    let (tx, mut out_rx) = mpsc::channel::<O>(QUEUE);
    let stats = Arc::new(Stats::default());
    let counted = Arc::clone(&stats);
    let reader = tokio::spawn(async move {
        while let Some(Ok(m)) = stream.next().await {
            let Some(t) = text(m) else { continue };
            counted.bytes_in.fetch_add(t.len() as u64, Ordering::Relaxed);
            let Ok(v) = serde_json::from_str(&t) else { break };
            if in_tx.send(v).await.is_err() {
                break;
            }
        }
    });
    tokio::spawn(async move {
        while let Some(o) = out_rx.recv().await {
            let Ok(t) = serde_json::to_string(&o) else { continue };
            if t.len() > MAX_FRAME {
                too_large(t.len());
                continue;
            }
            match time::timeout(WRITE_TIMEOUT, sink.send(frame(t))).await {
                Ok(Ok(())) => {}
                _ => break,
            }
        }
        let _ = time::timeout(WRITE_TIMEOUT, sink.close()).await;
        reader.abort();
    });
    Link { rx, tx, stats }
}

/// Over a WebTransport session and its one bidirectional stream: frames are
/// prefixed with their length (u32, big endian).
pub fn webtransport<I, O>(conn: Connection, mut send: SendStream, mut recv: RecvStream) -> Link<I, O>
where
    I: DeserializeOwned + Send + 'static,
    O: Serialize + Lossy + Send + 'static,
{
    let (in_tx, rx) = mpsc::channel(QUEUE);
    let (tx, mut out_rx) = mpsc::channel::<O>(QUEUE);
    let stats = Arc::new(Stats::default());
    let conn = Arc::new(conn);

    let (counted, stream_tx) = (Arc::clone(&stats), in_tx.clone());
    let stream_reader = async move {
        loop {
            let mut len = [0u8; 4];
            if recv.read_exact(&mut len).await.is_err() {
                break;
            }
            let n = u32::from_be_bytes(len) as usize;
            if n > MAX_FRAME {
                break;
            }
            let mut body = vec![0u8; n];
            if recv.read_exact(&mut body).await.is_err() {
                break;
            }
            counted.bytes_in.fetch_add(n as u64, Ordering::Relaxed);
            let Ok(v) = serde_json::from_slice(&body) else { break };
            if stream_tx.send(v).await.is_err() {
                break;
            }
        }
    };
    let (counted, c) = (Arc::clone(&stats), Arc::clone(&conn));
    let datagram_reader = async move {
        while let Ok(d) = c.receive_datagram().await {
            counted.bytes_in.fetch_add(d.payload().len() as u64, Ordering::Relaxed);
            counted.datagrams_in.fetch_add(1, Ordering::Relaxed);
            let Ok(v) = serde_json::from_slice(&d.payload()) else { break };
            if in_tx.send(v).await.is_err() {
                break;
            }
        }
    };
    // The stream decides: on a closing connection it may still hold messages
    // when datagrams already fail.
    let mut reader = tokio::spawn(async move {
        let datagrams = async {
            datagram_reader.await;
            std::future::pending::<()>().await
        };
        tokio::select! {
            _ = stream_reader => {}
            _ = datagrams => {}
        }
    });
    tokio::spawn(async move {
        while let Some(o) = out_rx.recv().await {
            let Ok(b) = serde_json::to_vec(&o) else { continue };
            if b.len() > MAX_FRAME {
                too_large(b.len());
                continue;
            }
            if o.lossy() && conn.max_datagram_size().is_some_and(|m| b.len() <= m) {
                let _ = conn.send_datagram(&b);
                continue;
            }
            let mut framed = (b.len() as u32).to_be_bytes().to_vec();
            framed.extend_from_slice(&b);
            match time::timeout(WRITE_TIMEOUT, send.write_all(&framed)).await {
                Ok(Ok(())) => {}
                _ => break,
            }
        }
        // Closing discards what is in flight: let the peer read to the end and
        // close first, or end its own stream.
        let _ = time::timeout(WRITE_TIMEOUT, send.finish()).await;
        let _ = time::timeout(CLOSE_WAIT, async {
            tokio::select! {
                _ = conn.closed() => {}
                _ = &mut reader => {}
            }
        })
        .await;
        reader.abort();
        conn.close(wtransport::VarInt::from_u32(0), b"");
    });
    Link { rx, tx, stats }
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;
    use wtransport::{ClientConfig, Endpoint, Identity, ServerConfig};

    use super::*;

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct M(u32, bool);
    impl Lossy for M {
        fn lossy(&self) -> bool {
            self.1
        }
    }

    #[tokio::test]
    async fn webtransport_carries_both_kinds_and_flushes_before_closing() {
        let id = Identity::self_signed(["localhost"]).unwrap();
        let cfg = ServerConfig::builder().with_bind_address("127.0.0.1:0".parse().unwrap()).with_identity(id).build();
        let server = Endpoint::server(cfg).unwrap();
        let port = server.local_addr().unwrap().port();
        let serve = tokio::spawn(async move {
            let conn = server.accept().await.await.unwrap().accept().await.unwrap();
            let (s, r) = conn.accept_bi().await.unwrap();
            let mut l: Link<M, M> = webtransport(conn, s, r);
            assert_eq!(l.rx.recv().await, Some(M(1, false)));
            l.tx.send(M(2, true)).await.unwrap();
            assert_eq!(l.rx.recv().await, Some(M(4, false)));
            for n in 10..40 {
                l.tx.send(M(n, false)).await.unwrap();
            }
            // Gone at once, as a refusal is.
            drop(l);
            time::sleep(Duration::from_secs(1)).await;
        });
        let cc = ClientConfig::builder().with_bind_default().with_no_cert_validation().build();
        let conn = Endpoint::client(cc).unwrap().connect(format!("https://127.0.0.1:{port}")).await.unwrap();
        let (s, r) = conn.open_bi().await.unwrap().await.unwrap();
        let mut l: Link<M, M> = webtransport(conn, s, r);
        l.tx.send(M(1, false)).await.unwrap();
        assert_eq!(l.rx.recv().await, Some(M(2, true)));
        assert_eq!(l.stats.datagrams_in.load(Ordering::Relaxed), 1);
        l.tx.send(M(4, false)).await.unwrap();
        for n in 10..40 {
            assert_eq!(l.rx.recv().await, Some(M(n, false)), "flushed before closing");
        }
        assert_eq!(l.rx.recv().await, None);
        drop(l);
        serve.await.unwrap();
    }
}
