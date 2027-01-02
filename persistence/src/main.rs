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
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use tokio::{
    net::TcpListener,
    sync::{broadcast, watch, Semaphore},
    task::JoinHandle,
    time,
};
use tracing::{info, warn};

use scylla::client::session::Session;

use crate::{
    cache::DualCache,
    config::Config,
    db::{
        connection::connect,
        places::{self, Bodies},
        queries::{type_index_built, view_built, Queries},
    },
    rest::build_rest_router,
    websocket::server::{build_router, AppState, MAX_READS},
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

    // Before anything is written: the place of an item depends on the planets known.
    let keyspace = &config.scylla_keyspace;
    let by_index = type_index_built(&session, keyspace).await.unwrap_or(false);
    let bodies = Arc::new(places::load_bodies(&session, &queries, keyspace, by_index).await?);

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
        Arc::clone(&bodies),
        Arc::clone(&config),
        shutdown_rx,
    );

    let type_index_ready = Arc::new(AtomicBool::new(false));
    spawn_type_index_watch(Arc::clone(&session), Arc::clone(&config), Arc::clone(&type_index_ready));

    let placing = Arc::new(AtomicUsize::new(1)); // the one started here
    spawn_placing(
        Arc::clone(&session),
        Arc::clone(&queries),
        Arc::clone(&bodies),
        Arc::clone(&config),
        Arc::clone(&placing),
    );

    // Build and start the axum server.
    let state = AppState {
        session,
        queries,
        cache,
        config: Arc::clone(&config),
        broadcaster,
        type_index_ready,
        bodies,
        placing,
        reads: Arc::new(Semaphore::new(MAX_READS)),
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
            match type_index_built(&session, &config.scylla_keyspace).await {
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

/// Spawn a background task that gives their place to the items written before places existed, waits
/// for the view by place to be built, then takes itself off `placing`: the database can be read by
/// place.
fn spawn_placing(
    session: Arc<Session>,
    queries: Arc<Queries>,
    bodies: Arc<Bodies>,
    config: Arc<Config>,
    placing: Arc<AtomicUsize>,
) {
    tokio::spawn(async move {
        let keyspace = &config.scylla_keyspace;
        while let Err(e) = places::place_existing_items(&session, &queries, keyspace, &bodies).await {
            warn!("Placing the items stopped: {e:#}. Starting again in 30 s");
            time::sleep(time::Duration::from_secs(30)).await;
        }
        let mut interval = time::interval(time::Duration::from_secs(5));
        loop {
            interval.tick().await;
            match view_built(&session, keyspace, places::PLACES_VIEW).await {
                Ok(true) => {
                    placing.fetch_sub(1, Ordering::Relaxed);
                    info!("Items can be read by place");
                    return;
                }
                Ok(false) => info!("View by place still building"),
                Err(e) => warn!("Cannot read the status of the view by place: {e:#}"),
            }
        }
    });
}

/// Spawn a background task that writes the items waiting in the cache to ScyllaDB every
/// `config.cache_flush_interval_secs` seconds, and once more when `shutdown` turns true, then ends.
fn spawn_flush_task(
    cache: DualCache,
    session: Arc<Session>,
    queries: Arc<Queries>,
    bodies: Arc<Bodies>,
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
                _ = interval.tick() => flush(&cache, &session, &queries, &bodies).await,
                _ = shutdown.changed() => {
                    flush(&cache, &session, &queries, &bodies).await;
                    info!("Last flush done");
                    return;
                }
            }
        }
    })
}

/// Write the items waiting in the cache to ScyllaDB. They stay readable in the cache meanwhile.
async fn flush(cache: &DualCache, session: &Session, queries: &Queries, bodies: &Bodies) {
    let items = cache.start_flush();
    if items.is_empty() {
        info!("Flush tick: cache empty, nothing to write");
        return;
    }

    let count = items.len();
    info!("Flush tick: writing {count} item(s) from cache");
    let failed = crate::db::queries::batch_upsert_items(session, queries, bodies, items).await;
    for uuid in cache.deleted_while_writing() {
        if let Err(e) = crate::db::queries::delete_item_by_uuid(session, queries, &uuid).await {
            warn!("Item {uuid}, deleted during the flush, may come back: {e:#}");
        }
    }
    let written = count - failed.len();
    cache.end_flush(failed);
    info!("Flush complete: wrote {written} item(s) to ScyllaDB");
}
