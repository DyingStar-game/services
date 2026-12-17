pub mod cache;
pub mod config;
pub mod db;
pub mod error;
pub mod metrics;
pub mod rest;
pub mod websocket;

use std::{
    future::IntoFuture,
    net::SocketAddr,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use tokio::{
    net::TcpListener,
    sync::{broadcast, watch},
    task::JoinHandle,
    time,
};
use tracing::{info, warn};

use scylla::client::session::Session;

use crate::{
    cache::DualCache,
    config::Config,
    db::{connection::connect, queries::Queries},
    rest::build_rest_router,
    websocket::server::{AppState, build_router},
};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Load .env file if present (non-fatal if absent).
    let _ = dotenvy::dotenv();

    // Initialise structured logging.
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "persistence=info,tower_http=debug".parse().unwrap()),
        )
        .init();

    let config = Arc::new(Config::from_env());
    info!(?config, "Starting persistence service");

    // Connect to ScyllaDB and prepare statements.
    let session = Arc::new(
        connect(
            &config.scylla_nodes,
            &config.scylla_keyspace,
            config.scylla_username.as_deref(),
            config.scylla_password.as_deref(),
        )
        .await?,
    );
    let queries = Arc::new(Queries::prepare(&session, &config.scylla_keyspace).await?);

    // Shared dual-cache instance.
    let cache = DualCache::new();

    // Broadcast channel for pushing events from REST → WebSocket clients.
    // Capacity of 256 means up to 256 unread messages per slow subscriber
    // before they start being dropped (with a Lagged warning).
    let (broadcaster, _) = broadcast::channel::<String>(256);

    // Spawn the periodic flush task. `shutdown` asks it for a last flush before the process exits.
    let (shutdown, shutdown_rx) = watch::channel(false);
    let flush_task = spawn_flush_task(
        cache.clone(),
        Arc::clone(&session),
        Arc::clone(&queries),
        Arc::clone(&config),
        shutdown_rx,
    );

    let type_index_ready = Arc::new(AtomicBool::new(false));
    spawn_type_index_watch(Arc::clone(&session), Arc::clone(&config), Arc::clone(&type_index_ready));

    // Build and start the axum server.
    let state = AppState {
        session,
        queries,
        cache,
        config: Arc::clone(&config),
        broadcaster,
        type_index_ready,
    };

    let ws_addr = SocketAddr::from(([0, 0, 0, 0], config.ws_port));
    let ws_listener = TcpListener::bind(ws_addr).await?;
    info!("WebSocket server listening on ws://{ws_addr}/ws");

    let rest_addr = SocketAddr::from(([0, 0, 0, 0], config.rest_port));
    let rest_listener = TcpListener::bind(rest_addr).await?;
    info!("REST API server listening on http://{rest_addr}");

    let rest_router = build_rest_router(state.clone()).layer(axum::middleware::from_fn(metrics::track));
    metrics::serve();
    tokio::spawn(async move {
        if let Err(e) = axum::serve(rest_listener, rest_router).await {
            tracing::error!("REST server error: {e}");
        }
    });

    let ws_server = axum::serve(ws_listener, build_router(state).layer(axum::middleware::from_fn(metrics::track)));
    tokio::select! {
        result = ws_server.into_future() => result?,
        () = shutdown_signal() => info!("Shutdown signal received: flushing the cache before exiting"),
    }

    // Writes wait up to `cache_flush_interval_secs` in the cache: without this last flush, every
    // restart (a new image, a node drain) lost them.
    let _ = shutdown.send(true);
    flush_task.await?;
    Ok(())
}

/// Resolves on SIGTERM (Kubernetes stopping the pod) or Ctrl-C.
async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(e) = tokio::signal::ctrl_c().await {
            warn!("Cannot listen for Ctrl-C: {e}");
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut sigterm) => {
                sigterm.recv().await;
            }
            Err(e) => {
                warn!("Cannot listen for SIGTERM: {e}");
                std::future::pending::<()>().await;
            }
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {}
        () = terminate => {}
    }
}

/// Spawn a background task that polls ScyllaDB until the `object_def` index is built, then sets
/// `ready`. The first start on a full table builds it in the background (seconds for ~100 000 items).
fn spawn_type_index_watch(session: Arc<Session>, config: Arc<Config>, ready: Arc<AtomicBool>) {
    tokio::spawn(async move {
        let mut interval = time::interval(time::Duration::from_secs(5));
        loop {
            interval.tick().await;
            match crate::db::queries::type_index_built(&session, &config.scylla_keyspace).await {
                Ok(true) => {
                    ready.store(true, Ordering::Relaxed);
                    info!("object_def index built: searches by type use it");
                    return;
                }
                Ok(false) => info!("object_def index still building: searches by type scan the table"),
                Err(e) => warn!("Cannot read the object_def index status: {e:#}"),
            }
        }
    });
}

/// Spawn a background task that swaps the dual-cache and flushes the drained
/// items to ScyllaDB every `config.cache_flush_interval_secs` seconds, and once more when
/// `shutdown` turns true, then ends.
fn spawn_flush_task(
    cache: DualCache,
    session: Arc<Session>,
    queries: Arc<Queries>,
    config: Arc<Config>,
    mut shutdown: watch::Receiver<bool>,
) -> JoinHandle<()> {
    let interval_secs = config.cache_flush_interval_secs;

    tokio::spawn(async move {
        let mut interval = time::interval(time::Duration::from_secs(interval_secs));
        // The first tick fires immediately; skip it so we don't flush an empty
        // cache right after startup.
        interval.tick().await;

        loop {
            // A signal arriving during a flush is seen on the next turn: the last flush then
            // runs right after the current one, never alongside it.
            tokio::select! {
                _ = interval.tick() => flush(&cache, &session, &queries).await,
                _ = shutdown.changed() => {
                    flush(&cache, &session, &queries).await;
                    info!("Last flush done");
                    return;
                }
            }
        }
    })
}

/// Write the items waiting in the cache to ScyllaDB.
async fn flush(cache: &DualCache, session: &Session, queries: &Queries) {
    let pending = cache.pending_count();
    if pending == 0 {
        info!("Flush tick: cache empty, nothing to write");
        return;
    }

    info!("Flush tick: draining {pending} item(s) from cache");
    let items = cache.swap_and_drain();

    if let Err(e) = crate::db::queries::batch_upsert_items(session, queries, items).await {
        warn!("Cache flush error: {e}");
    } else {
        info!("Flush complete: wrote {pending} item(s) to ScyllaDB");
    }
}
