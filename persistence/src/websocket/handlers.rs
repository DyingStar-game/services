use std::{sync::atomic::Ordering, time::Duration};

use axum::extract::ws::{Message, WebSocket};
use futures::{stream::SplitSink, SinkExt, StreamExt};
use tokio::sync::{broadcast, mpsc};
use tracing::{debug, info, warn, error};

use serde_json::Value;

use crate::{
    db::{
        places::place_again_on,
        queries::{delete_item_by_uuid, get_item_by_uuid},
    },
    websocket::{
        messages::{BridgeEventEnvelope, GenericPropsRequest, GetTypesRequest, Item, UpdateObjectRequest},
        places,
        server::AppState,
    },
};

/// How long the items of a new body wait when placing them failed.
const PLACE_AGAIN_AFTER: Duration = Duration::from_secs(5);

/// Handle a single WebSocket connection for its entire lifetime.
pub async fn handle_socket(socket: WebSocket, state: AppState) {
    let (sender, mut receiver) = socket.split();
    let mut bcast_rx = state.broadcaster.subscribe();
    // What this loop sends, and what the requests running beside it answer.
    let (notices, notices_rx) = mpsc::unbounded_channel::<String>();
    let (outbox, answers_rx) = mpsc::channel::<String>(places::OUTBOX_MESSAGES);
    tokio::spawn(write_socket(sender, notices_rx, answers_rx));
    let AppState { session, queries, cache, .. } = &state;

    loop {
        tokio::select! {
            // ── Incoming WebSocket message ───────────────────────────────
            msg = receiver.next() => {
                let msg = match msg {
                    Some(Ok(m)) => m,
                    Some(Err(e)) => {
                        debug!("WebSocket receive error: {e}");
                        break;
                    }
                    None => break,
                };

                let text = match msg {
                    Message::Text(t) => t,
                    Message::Close(_) => break,
                    _ => continue, // ignore binary / ping / pong
                };

                let envelope: BridgeEventEnvelope = match serde_json::from_str(&text) {
                    Ok(r) => r,
                    Err(e) => {
                        error!("Failed to parse message as BridgeEventEnvelope: {e}");
                        continue;
                    }
                };

                match envelope.name.as_str() {
                    "get_all_items" => {
                        places::spawn(&state, &outbox, "get_all_items", places::get_items(state.clone(), outbox.clone(), None))
                    }
                    "get_types" => match serde_json::from_value::<GetTypesRequest>(envelope.payload) {
                        Ok(request) => {
                            places::spawn(&state, &outbox, "get_types", places::get_items(state.clone(), outbox.clone(), Some(request.types)))
                        }
                        Err(e) => error!("get_types: invalid payload: {e}"),
                    },
                    "get_places" => match serde_json::from_value(envelope.payload) {
                        Ok(request) => {
                            places::spawn(&state, &outbox, "get_places", places::get_places(state.clone(), outbox.clone(), request))
                        }
                        Err(e) => error!("get_places: invalid payload: {e}"),
                    },
                    "find_places" => match serde_json::from_value(envelope.payload) {
                        Ok(request) => {
                            places::spawn(&state, &outbox, "find_places", places::find_places(state.clone(), outbox.clone(), request))
                        }
                        Err(e) => error!("find_places: invalid payload: {e}"),
                    },
                    "update_item" => {
                        match serde_json::from_value::<Item>(envelope.payload) {
                            Ok(item) => {
                                debug!("Caching update for item uuid={}", item.uuid);
                                learn_body(&state, &item);
                                cache.insert(item);
                            }
                            Err(e) => {
                                error!("update_item: invalid payload: {e}");
                            }
                        }
                    }
                    "update_object" | "update_object_from_external" => {
                        match serde_json::from_value::<UpdateObjectRequest>(envelope.payload) {
                            Ok(req) => {
                                let mut incoming_map = req.object_data
                                    .as_object()
                                    .cloned()
                                    .unwrap_or_default();
                                // Extract special fields from the incoming partial data.
                                let new_parent_id = incoming_map
                                    .remove("parent_id")
                                    .and_then(|v| v.as_str().map(str::to_owned));
                                let new_scenename = incoming_map
                                    .remove("scenename")
                                    .and_then(|v| v.as_str().map(str::to_owned));
                                let new_position = incoming_map
                                    .remove("position")
                                    .and_then(|v| serde_json::from_value(v).ok());
                                let new_rotation = incoming_map
                                    .remove("rotation")
                                    .and_then(|v| serde_json::from_value(v).ok());

                                // Fetch current state: cache first (covers items not yet flushed
                                // to DB), then DB (covers items not in cache).
                                let existing = match cache.get(&req.object_uuid) {
                                    Some(item) => Some(item),
                                    None => match get_item_by_uuid(session, queries, &req.object_uuid).await {
                                        Ok(opt) => opt,
                                        Err(e) => {
                                            error!("{}: DB lookup error for uuid={}: {e}", envelope.name, req.object_uuid);
                                            continue;
                                        }
                                    },
                                };

                                let Some(base) = existing else {
                                    warn!("{}: uuid={} not found in cache or DB, skipping", envelope.name, req.object_uuid);
                                    continue;
                                };

                                // Merge: start from existing object_data, then overwrite with
                                // incoming fields so that untouched fields are preserved.
                                let mut merged_data = base
                                    .object_data
                                    .first()
                                    .and_then(|v| v.as_object())
                                    .cloned()
                                    .unwrap_or_default();
                                merged_data.extend(incoming_map);

                                let merged = Item {
                                    uuid: base.uuid,
                                    object_type: req.object_type,
                                    parent_id: new_parent_id.or(base.parent_id),
                                    scenename: new_scenename.or(base.scenename),
                                    position: new_position.or(base.position),
                                    rotation: new_rotation.or(base.rotation),
                                    object_data: vec![Value::Object(merged_data)],
                                };
                                debug!("{}: merged update for uuid={} type={}", envelope.name, merged.uuid, merged.object_type);
                                cache.insert(merged);
                            }
                            Err(e) => {
                                error!("{}: invalid payload: {e}", envelope.name);
                            }
                        }
                    }
                    "create_object" | "create_object_from_gameserver" => {
                        match serde_json::from_value::<GenericPropsRequest>(envelope.payload) {
                            Ok(req) => {
                                let mut data_map = req.object_data
                                    .as_object()
                                    .cloned()
                                    .unwrap_or_default();
                                let parent_id = data_map
                                    .remove("parent_id")
                                    .and_then(|v| v.as_str().map(str::to_owned));
                                let scenename = data_map
                                    .remove("scenename")
                                    .and_then(|v| v.as_str().map(str::to_owned));
                                let position = data_map
                                    .remove("position")
                                    .and_then(|v| serde_json::from_value(v).ok());
                                let rotation = data_map
                                    .remove("rotation")
                                    .and_then(|v| serde_json::from_value(v).ok());
                                let item = Item {
                                    object_type: req.object_type,
                                    uuid: req.object_uuid,
                                    parent_id,
                                    scenename,
                                    position,
                                    rotation,
                                    object_data: vec![Value::Object(data_map)],
                                };
                                info!("Caching new object uuid={} type={}", item.uuid, item.object_type);
                                learn_body(&state, &item);
                                cache.insert(item);
                            }
                            Err(e) => {
                                error!("{}: invalid payload on create_object*: {e}", envelope.name);
                            }
                        }
                    }
                    "delete_object" => {
                        match serde_json::from_value::<GenericPropsRequest>(envelope.payload) {
                            Ok(req) => {
                                info!("Deleting object uuid={} type={}", req.object_uuid, req.object_type);
                                // Drop it from the write-back cache first so a pending flush
                                // cannot resurrect it, then remove it from ScyllaDB.
                                cache.remove(&req.object_uuid);
                                if let Err(e) = delete_item_by_uuid(session, queries, &req.object_uuid).await {
                                    error!("delete_object: failed to delete uuid={}: {e}", req.object_uuid);
                                }
                            }
                            Err(e) => {
                                error!("delete_object: invalid payload: {e}");
                            }
                        }
                    }
                    "player_spawn" => {
                        debug!("Player spawn event received");
                        match serde_json::from_value::<GenericPropsRequest>(envelope.payload) {
                            Ok(req) if req.object_type == "player" => {
                                match get_item_by_uuid(session, queries, &req.object_uuid).await {
                                    Ok(Some(item)) => {
                                        info!("Player found in DB: uuid={} type={}", item.uuid, item.object_type);
                                        let mut data_map = item
                                            .object_data
                                            .first()
                                            .and_then(|v| v.as_object())
                                            .cloned()
                                            .unwrap_or_default();
                                        // Whatever the caller just sent wins over the stored record:
                                        // it comes from the authentication that happened a moment ago.
                                        // is_npc is decided at connect time and is NOT part of the
                                        // persisted player, so rebuilding object_data from the database
                                        // alone quietly downgraded every RETURNING NPC to an ordinary
                                        // player — they stood up on their first connection and lay back
                                        // down on the next one.
                                        //
                                        // Placed before the explicit inserts below so the stored
                                        // parent_id / scenename / position / rotation still win: those
                                        // are the object's own state, not something a caller announces.
                                        if let Some(incoming) = req.object_data.as_object() {
                                            for (k, v) in incoming {
                                                data_map.insert(k.clone(), v.clone());
                                            }
                                        }
                                        if let Some(ref v) = item.parent_id {
                                            data_map.insert("parent_id".to_string(), serde_json::json!(v));
                                        }
                                        if let Some(ref v) = item.scenename {
                                            data_map.insert("scenename".to_string(), serde_json::json!(v));
                                        }
                                        if let Some(ref v) = item.position {
                                            data_map.insert("position".to_string(), serde_json::json!(v));
                                        }
                                        if let Some(ref v) = item.rotation {
                                            data_map.insert("rotation".to_string(), serde_json::json!(v));
                                        }
                                        let resp = BridgeEventEnvelope {
                                            event_type: "plugin".to_string(),
                                            namespace: Some("genericprops".to_string()),
                                            name: "create_object".to_string(),
                                            payload: serde_json::json!({
                                                "object_type": item.object_type,
                                                "object_uuid": item.uuid,
                                                "object_data": Value::Object(data_map),
                                            }),
                                        };
                                        notify(&notices, &resp);
                                    }
                                    Ok(None) => {
                                        warn!("player_spawn: player not found in DB for uuid={}", req.object_uuid);
                                        let resp = BridgeEventEnvelope {
                                            event_type: "plugin".to_string(),
                                            namespace: Some("genericprops".to_string()),
                                            name: "new_player".to_string(),
                                            payload: serde_json::json!({
                                                "object_type": "player",
                                                "object_uuid": &req.object_uuid,
                                                "object_data": {
                                                    "name": &req.object_data["name"],
                                                    // Carry EVERY field the caller sent, not just the
                                                    // name. is_npc is decided at authentication and is
                                                    // the only thing that tells the game server this
                                                    // player is driven by the NPC service; rebuilding
                                                    // object_data by hand silently dropped it, so every
                                                    // NPC arrived as an ordinary player and none of the
                                                    // NPC handling ever ran for it.
                                                    "is_npc": req.object_data["is_npc"].as_bool().unwrap_or(false),
                                                }
                                            }),
                                        };
                                        notify(&notices, &resp);
                                    }
                                    Err(e) => {
                                        error!("player_spawn: DB query error: {e}");
                                    }
                                }
                            }
                            Ok(req) => {
                                warn!("player_spawn: unexpected object_type={}", req.object_type);
                            }
                            Err(e) => {
                                error!("player_spawn: invalid payload: {e}");
                            }
                        }
                    }
                    other => {
                        warn!("Unknown event name {:?}, ignoring", other);
                    }
                }
            }

            // ── Broadcast event from REST API ────────────────────────────
            result = bcast_rx.recv() => {
                match result {
                    Ok(text) => {
                        let _ = notices.send(text);
                    }
                    Err(broadcast::error::RecvError::Lagged(n)) => {
                        warn!("WS broadcast: client lagged, {n} notification(s) dropped");
                    }
                    Err(_) => break,
                }
            }
        }
    }

    info!("WebSocket connection closed");
}

/// Writes to the socket, what the reading loop sends first. In its own task, so that a write waiting
/// for Horizon never stops the reading: Horizon reads and writes in one loop, and each waited for
/// the other for good once both directions were full.
async fn write_socket(
    mut sender: SplitSink<WebSocket, Message>,
    mut notices: mpsc::UnboundedReceiver<String>,
    mut answers: mpsc::Receiver<String>,
) {
    loop {
        let text = tokio::select! {
            biased;
            Some(text) = notices.recv() => text,
            Some(text) = answers.recv() => text,
            else => return,
        };
        if let Err(e) = sender.send(Message::Text(text.into())).await {
            debug!("WebSocket send error: {e}");
            return;
        }
    }
}

/// Queues `value` for the socket.
fn notify(notices: &mpsc::UnboundedSender<String>, value: &BridgeEventEnvelope) {
    match serde_json::to_string(value) {
        Ok(text) => {
            let _ = notices.send(text); // closed: the client left
        }
        Err(e) => error!("{}: unwritable answer: {e}", value.name),
    }
}

/// Takes note of a new planet, moon or star: items then get their place on it. Those recorded
/// before it (the database lost its worlds, Horizon sends them again at each start) were placed
/// as if inside an ordinary item, where nothing would ever look for them.
pub fn learn_body(state: &AppState, item: &Item) {
    if !state.bodies.learn(&item.object_type, &item.uuid) {
        return;
    }
    // Before the next request is read: Horizon asks for the ground of its worlds right behind them.
    state.placing.fetch_add(1, Ordering::Relaxed);
    let state = state.clone();
    let body = item.uuid.clone();
    tokio::spawn(async move {
        // Until nothing is left: an item on its way to the database was still placed as before.
        loop {
            match place_again_on(&state.session, &state.queries, &state.bodies, &body).await {
                Ok(0) => break,
                Ok(placed) => info!("{placed} item(s) placed on {body}, known only now"),
                Err(e) => {
                    error!("Placing the items of {body} stopped: {e:#}. Starting again in {PLACE_AGAIN_AFTER:?}");
                    tokio::time::sleep(PLACE_AGAIN_AFTER).await;
                }
            }
        }
        state.placing.fetch_sub(1, Ordering::Relaxed);
    });
}

/// An item as the bridge expects it in an `items_chunk`: its data with the parent, scene,
/// position and rotation merged in.
pub(super) fn item_to_bridge_json(item: &Item) -> Value {
    let mut data_map = item.object_data.first().and_then(|v| v.as_object()).cloned().unwrap_or_default();
    if let Some(ref v) = item.parent_id {
        data_map.insert("parent_id".to_string(), serde_json::json!(v));
    }
    if let Some(ref v) = item.scenename {
        data_map.insert("scenename".to_string(), serde_json::json!(v));
    }
    if let Some(ref v) = item.position {
        data_map.insert("position".to_string(), serde_json::json!(v));
    }
    if let Some(ref v) = item.rotation {
        data_map.insert("rotation".to_string(), serde_json::json!(v));
    }
    serde_json::json!({
        "object_type": item.object_type,
        "object_uuid": item.uuid,
        "object_data": Value::Object(data_map),
    })
}
