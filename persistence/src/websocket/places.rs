//! The requests Horizon loads the world with, a part at a time instead of all of it
//! (`get_all_items`): `get_types` (what every start needs), `get_places` (what surrounds the
//! players) and `find_places` (where given items are). See [`crate::db::places`].
//!
//! Each runs in its own task and answers through the connection's [`Outbox`]: the socket keeps
//! receiving the writes meanwhile. An item waits up to `cache_flush_interval_secs` in the cache
//! before it is written, so every answer is the database with the cache on top ([`Pending`]).

use std::{
    collections::{HashMap, HashSet},
    sync::{atomic::Ordering, Arc},
    time::{Duration, Instant},
};

use anyhow::Context;
use futures::{
    future::BoxFuture,
    stream::{self, BoxStream},
    StreamExt, TryStreamExt,
};
use serde_json::{json, Map, Value};
use tokio::sync::mpsc;
use tracing::{debug, error, info, warn};

use crate::{
    cache::Pending,
    db::{
        places::{container, inside, Bodies, PLACES_PER_QUERY},
        queries::{stream_all_items, stream_items_at, stream_items_of_type, where_is},
    },
    websocket::{
        handlers::item_to_bridge_json,
        messages::{BridgeEventEnvelope, FindPlacesRequest, GetPlacesRequest, Item},
        server::AppState,
    },
};

/// Messages on their way to one connection. Short: a task waits for the socket rather than
/// holding its whole answer in memory.
pub type Outbox = mpsc::Sender<String>;
pub const OUTBOX_MESSAGES: usize = 8;

/// How deep items may be in one another (a box in a container in a truck...), as in Horizon.
const MAX_DEPTH: usize = 8;

/// Items `find_places` looks up at the same time.
const LOOKUPS_IN_FLIGHT: usize = 32;

/// A request that took longer is reported: players are waiting for what surrounds them.
const SLOW: Duration = Duration::from_secs(2);

/// Runs `request`, which answers through `out`, in its own task. At most `AppState::reads` of them
/// read the database at once.
pub fn spawn<F>(state: &AppState, out: &Outbox, name: &'static str, request: F)
where
    F: std::future::Future<Output = anyhow::Result<()>> + Send + 'static,
{
    let reads = Arc::clone(&state.reads);
    let out = out.clone();
    tokio::spawn(async move {
        let _permit = reads.acquire_owned().await;
        match request.await {
            Err(e) if out.is_closed() => debug!("{name}: {e:#}"),
            Err(e) => error!("{name}: {e:#}"),
            Ok(()) => {}
        }
    });
}

/// `get_types` and `get_all_items` (`types` None): every item of those types, as `items_chunk`, then
/// `items_end`. Only one database page and a few messages are held in memory, whatever the number
/// of items (collecting ~20 000 of them first killed the service at 128Mi).
pub async fn get_items(state: AppState, out: Outbox, types: Option<Vec<String>>) -> anyhow::Result<()> {
    let started = Instant::now();
    let wanted = |item: &Item| types.as_ref().is_none_or(|types| types.contains(&item.object_type));
    let pending = state.cache.snapshot();
    let mut reply = Reply::new(&out, "items_chunk", Map::new(), state.config.chunk_size);
    for item in pending.items.values().filter(|item| wanted(item)) {
        reply.push(item).await?;
    }
    let mut sources: Vec<BoxStream<'static, Item>> = Vec::new();
    match &types {
        Some(types) if state.type_index_ready.load(Ordering::Relaxed) => {
            for object_type in types {
                sources.push(stream_items_of_type(&state.session, &state.queries, object_type).await?);
            }
        }
        _ => sources.push(stream_all_items(&state.session, &state.config.scylla_keyspace).await?),
    }
    for mut items in sources {
        while let Some(item) = items.next().await {
            if wanted(&item) && !pending.overrides(&item.uuid) {
                reply.push(&item).await?;
            }
        }
    }
    let (chunks, items) = reply.finish().await?;
    send(&out, "items_end", json!({ "total_chunks": chunks, "total_items": items })).await?;
    let of = types.map_or("every type".to_string(), |types| format!("{} type(s)", types.len()));
    info!("Sent {items} item(s) of {of} in {:?}", started.elapsed());
    Ok(())
}

/// `get_places`: what the given places hold with everything inside it, as `places_chunk`, then
/// `places_end`. `ready` is false when the answer is not complete: to ask again later.
pub async fn get_places(state: AppState, out: Outbox, request: GetPlacesRequest) -> anyhow::Result<()> {
    let started = Instant::now();
    let request_id = request.request_id;
    let asked = request.places.len();
    let end = |ready: bool, items: usize| json!({ "request_id": request_id, "ready": ready, "total_items": items });
    if state.placing.load(Ordering::Relaxed) > 0 {
        debug!("get_places: the items are not all placed yet");
        return send(&out, "places_end", end(false, 0)).await;
    }
    let pending = state.cache.snapshot();
    let fetch = |places: Vec<String>| -> BoxFuture<'_, anyhow::Result<BoxStream<'static, Item>>> {
        let state = &state;
        Box::pin(async move { stream_items_at(&state.session, &state.queries, &places).await })
    };
    let head = Map::from_iter([("request_id".to_string(), json!(request_id))]);
    let mut reply = Reply::new(&out, "places_chunk", head, state.config.chunk_size);
    if let Err(e) = read_places(request.places, &pending, &state.bodies, fetch, &mut reply).await {
        send(&out, "places_end", end(false, 0)).await?;
        return Err(e);
    }
    let (_, items) = reply.finish().await?;
    send(&out, "places_end", end(true, items)).await?;
    let took = started.elapsed();
    if took > SLOW {
        warn!("get_places: {items} item(s) at {asked} place(s) took {took:?}");
    } else {
        debug!("get_places: {items} item(s) at {asked} place(s) in {took:?}");
    }
    Ok(())
}

/// `find_places`: for each of the given items that exists, the outermost item it is in (`root`,
/// itself when it is in none) and the place of that one (null for a player), as `places_found`.
pub async fn find_places(state: AppState, out: Outbox, request: FindPlacesRequest) -> anyhow::Result<()> {
    let pending = state.cache.snapshot();
    let found: anyhow::Result<Vec<Option<Value>>> = stream::iter(request.uuids)
        .map(|uuid| find_root(&state, &pending, uuid))
        .buffer_unordered(LOOKUPS_IN_FLIGHT)
        .try_collect()
        .await;
    let answer = json!({
        "request_id": request.request_id,
        "ready": found.is_ok(),
        "found": found.iter().flatten().flatten().collect::<Vec<_>>(),
    });
    send(&out, "places_found", answer).await?;
    found.map(|_| ())
}

/// Reads `places`, then what is in each item found, and so on: an item always comes after the one
/// it is in. Each is pushed once, as the cache has it when it has it.
async fn read_places<'a>(
    places: Vec<String>,
    pending: &Pending,
    bodies: &Bodies,
    fetch: impl Fn(Vec<String>) -> BoxFuture<'a, anyhow::Result<BoxStream<'static, Item>>>,
    reply: &mut Reply<'_>,
) -> anyhow::Result<()> {
    let mut waiting: HashMap<String, Vec<&Arc<Item>>> = HashMap::new();
    for item in pending.items.values() {
        if let Some(place) = bodies.place_of(item) {
            waiting.entry(place).or_default().push(item);
        }
    }
    let mut seen: HashSet<String> = HashSet::new();
    let mut level = places;
    for _ in 0..MAX_DEPTH {
        let mut inner: Vec<String> = Vec::new();
        for group in level.chunks(PLACES_PER_QUERY) {
            for place in group {
                for item in waiting.get(place).into_iter().flatten() {
                    if seen.insert(item.uuid.clone()) {
                        inner.push(inside(&item.uuid));
                        reply.push(item).await?;
                    }
                }
            }
            let mut rows = fetch(group.to_vec()).await?;
            while let Some(item) = rows.next().await {
                if !pending.overrides(&item.uuid) && seen.insert(item.uuid.clone()) {
                    inner.push(inside(&item.uuid));
                    reply.push(&item).await?;
                }
            }
        }
        if inner.is_empty() {
            break;
        }
        level = inner;
    }
    Ok(())
}

/// The outermost item `uuid` is in and its place, None when there is no such item.
async fn find_root(state: &AppState, pending: &Pending, uuid: String) -> anyhow::Result<Option<Value>> {
    let Some(mut place) = find_place(state, pending, &uuid).await? else { return Ok(None) };
    let mut root = uuid.clone();
    for _ in 0..MAX_DEPTH {
        let Some(parent) = place.as_deref().and_then(container).map(str::to_string) else { break };
        // In an item that is gone: as good as a root.
        let Some(parent_place) = find_place(state, pending, &parent).await? else { break };
        root = parent;
        place = parent_place;
    }
    Ok(Some(json!({ "uuid": uuid, "root": root, "place": place })))
}

/// The place of an item, None when there is no such item. Computed rather than read: right
/// before every item has its place in the database.
async fn find_place(state: &AppState, pending: &Pending, uuid: &str) -> anyhow::Result<Option<Option<String>>> {
    if let Some(item) = pending.items.get(uuid) {
        return Ok(Some(state.bodies.place_of(item)));
    }
    if pending.is_deleted(uuid) {
        return Ok(None);
    }
    Ok(where_is(&state.session, &state.queries, uuid)
        .await?
        .map(|(object_type, parent_id, position)| {
            state.bodies.place(&object_type, parent_id.as_deref(), position.as_ref())
        }))
}

/// Items on their way to Horizon, as messages of at most `size` of them.
struct Reply<'a> {
    out: &'a Outbox,
    name: &'static str,
    /// What every message holds besides its items.
    head: Map<String, Value>,
    size: usize,
    items: Vec<Value>,
    chunks: usize,
    total: usize,
}

impl<'a> Reply<'a> {
    fn new(out: &'a Outbox, name: &'static str, head: Map<String, Value>, size: usize) -> Self {
        Self { out, name, head, size: size.max(1), items: Vec::new(), chunks: 0, total: 0 }
    }

    async fn push(&mut self, item: &Item) -> anyhow::Result<()> {
        self.items.push(item_to_bridge_json(item));
        self.total += 1;
        if self.items.len() >= self.size {
            self.flush().await?;
        }
        Ok(())
    }

    async fn flush(&mut self) -> anyhow::Result<()> {
        let mut payload = self.head.clone();
        payload.insert("items".to_string(), Value::Array(std::mem::take(&mut self.items)));
        payload.insert("chunk_index".to_string(), json!(self.chunks));
        self.chunks += 1;
        send(self.out, self.name, Value::Object(payload)).await
    }

    /// Sends what is left. Returns how many messages and items were sent.
    async fn finish(mut self) -> anyhow::Result<(usize, usize)> {
        if !self.items.is_empty() {
            self.flush().await?;
        }
        Ok((self.chunks, self.total))
    }
}

/// Queues an event of genericprops for Horizon.
async fn send(out: &Outbox, name: &str, payload: Value) -> anyhow::Result<()> {
    let text = serde_json::to_string(&BridgeEventEnvelope {
        event_type: "plugin".to_string(),
        namespace: Some("genericprops".to_string()),
        name: name.to_string(),
        payload,
    })?;
    out.send(text).await.ok().context("the connection is closed")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{cache::DualCache, websocket::messages::Vec3};

    const PLANET: &str = "planet-1";

    fn bodies() -> Bodies {
        let bodies = Bodies::default();
        bodies.learn("planet", PLANET);
        bodies
    }

    fn item(uuid: &str, parent: &str, x: f64, scenename: &str) -> Item {
        Item {
            uuid: uuid.into(),
            object_type: "crate_container".into(),
            object_data: vec![json!({ "content": 3 })],
            parent_id: Some(parent.into()),
            scenename: Some(scenename.into()),
            position: Some(Vec3 { x, y: 0.0, z: 0.0 }),
            rotation: None,
        }
    }

    /// What `places` answers with `rows` in the database and `cache` on top: (uuid, scenename) in
    /// the order sent.
    async fn read(places: &[&str], rows: Vec<Item>, cache: &DualCache) -> Vec<(String, String)> {
        let bodies = bodies();
        let pending = cache.snapshot();
        // Read only once everything is sent: room for every message.
        let (out, mut sent) = mpsc::channel(1_000);
        let places = places.iter().map(|p| p.to_string()).collect();
        let fetch = |asked: Vec<String>| -> BoxFuture<'static, anyhow::Result<BoxStream<'static, Item>>> {
            assert!(asked.len() <= PLACES_PER_QUERY, "refused by ScyllaDB");
            let found: Vec<Item> =
                rows.iter().filter(|i| bodies.place_of(i).is_some_and(|p| asked.contains(&p))).cloned().collect();
            Box::pin(async move { Ok(stream::iter(found).boxed()) })
        };
        let mut reply = Reply::new(&out, "places_chunk", Map::new(), 2);
        read_places(places, &pending, &bodies, fetch, &mut reply).await.unwrap();
        reply.finish().await.unwrap();
        drop(out);
        let mut items = Vec::new();
        while let Some(text) = sent.recv().await {
            let message: Value = serde_json::from_str(&text).unwrap();
            assert_eq!(message["name"], "places_chunk");
            let chunk = message["payload"]["items"].as_array().unwrap();
            assert!(!chunk.is_empty() && chunk.len() <= 2, "{} items in a message of 2", chunk.len());
            for i in chunk {
                let text = |v: &Value| v.as_str().unwrap().to_string();
                items.push((text(&i["object_uuid"]), text(&i["object_data"]["scenename"])));
            }
        }
        items
    }

    fn pair(uuid: &str, scenename: &str) -> (String, String) {
        (uuid.into(), scenename.into())
    }

    #[tokio::test]
    async fn a_place_comes_with_everything_inside_what_it_holds() {
        let rows = vec![
            item("nut", "box", 0.0, "s"),
            item("box", "truck", 1.0, "s"),
            item("truck", PLANET, 10.0, "s"),
            item("elsewhere", PLANET, 5_000.0, "s"),
            item("in elsewhere", "elsewhere", 0.0, "s"),
        ];
        let got = read(&["planet-1:0:0:0"], rows, &DualCache::new()).await;
        assert_eq!(got, vec![pair("truck", "s"), pair("box", "s"), pair("nut", "s")], "parents first");
    }

    #[tokio::test]
    async fn what_waits_in_the_cache_wins_over_the_database() {
        let here = ["planet-1:0:0:0"];
        let cache = DualCache::new();
        cache.insert(item("changed", PLANET, 1.0, "new"));
        cache.insert(item("new", PLANET, 1.0, "new"));
        cache.insert(item("moved away", PLANET, 9_000.0, "new"));
        cache.insert(item("moved in", PLANET, 1.0, "new"));
        cache.insert(item("put in the truck", "truck", 0.0, "new"));
        cache.insert(item("deleted", PLANET, 1.0, "new"));
        let rows = vec![
            item("changed", PLANET, 1.0, "old"),
            item("moved away", PLANET, 1.0, "old"),
            item("moved in", PLANET, 9_000.0, "old"),
            item("truck", PLANET, 1.0, "old"),
            item("put in the truck", PLANET, 1.0, "old"),
            item("deleted", PLANET, 1.0, "old"),
        ];
        // The same while they are being written, one being deleted meanwhile.
        for flushing in [false, true] {
            if flushing {
                cache.start_flush();
                cache.remove("deleted");
            }
            let mut got = read(&here, rows.clone(), &cache).await;
            assert_eq!(got.pop(), Some(pair("put in the truck", "new")), "after the truck");
            got.sort();
            let mut expected = vec![pair("changed", "new"), pair("moved in", "new"), pair("new", "new"), pair("truck", "old")];
            if !flushing {
                expected.insert(1, pair("deleted", "new"));
            }
            assert_eq!(got, expected, "flushing: {flushing}");
        }
    }

    #[tokio::test]
    async fn many_places_are_asked_for_in_groups_and_a_loop_ends() {
        let places: Vec<String> = (0..250).map(|x| format!("planet-1:{x}:0:0")).collect();
        let places: Vec<&str> = places.iter().map(String::as_str).collect();
        let mut rows: Vec<Item> = (0..250).map(|i| item(&format!("box {i}"), PLANET, 2048.0 * i as f64, "s")).collect();
        // Two boxes each in the other: in no cell, and no endless read from one of them.
        rows.push(item("a", "b", 0.0, "s"));
        rows.push(item("b", "a", 0.0, "s"));
        assert_eq!(read(&places, rows.clone(), &DualCache::new()).await.len(), 250);
        assert_eq!(read(&["in:a"], rows, &DualCache::new()).await, vec![pair("b", "s"), pair("a", "s")]);
    }
}
