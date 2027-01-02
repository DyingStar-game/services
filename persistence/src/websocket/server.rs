use std::sync::{Arc, atomic::{AtomicBool, AtomicUsize}};

use axum::{
    Router,
    extract::{State, WebSocketUpgrade, ws::WebSocket},
    response::IntoResponse,
    routing::get,
};
use scylla::client::session::Session;
use tokio::sync::{broadcast, Semaphore};
use tower_http::trace::TraceLayer;

use crate::{
    cache::DualCache,
    config::Config,
    db::{places::Bodies, queries::Queries},
    websocket::handlers::handle_socket,
};

/// Shared application state passed to each handler.
#[derive(Clone)]
pub struct AppState {
    pub session: Arc<Session>,
    pub queries: Arc<Queries>,
    pub cache: DualCache,
    pub config: Arc<Config>,
    /// Broadcast channel used to push events from the REST API to all active
    /// WebSocket connections.
    pub broadcaster: broadcast::Sender<String>,
    /// Set once ScyllaDB has built the `object_def` index: until then, a REST search by type
    /// scans the whole table, since the index could miss items.
    pub type_index_ready: Arc<AtomicBool>,
    /// The planets, moons and stars: what an item's place is computed with.
    pub bodies: Arc<Bodies>,
    /// How many placings are under way: that of every item, from the start until it is known to be
    /// done, and that of a body's items once it is learned. Above 0, a read by place could miss items.
    pub placing: Arc<AtomicUsize>,
    /// Limits the requests reading the database at the same time (`websocket::places`).
    pub reads: Arc<Semaphore>,
}

/// Requests reading the database at the same time.
pub const MAX_READS: usize = 8;

/// Build the axum router with the `/ws` WebSocket endpoint.
pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/ws", get(ws_handler))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

async fn ws_handler(
    upgrade: WebSocketUpgrade,
    State(state): State<AppState>,
) -> impl IntoResponse {
    upgrade.on_upgrade(move |socket: WebSocket| handle_socket(socket, state))
}
