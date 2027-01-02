//! The place of an item: where it stands, as text, so that what surrounds a player can be read
//! without the rest of the table (9.5 million items at the first test: Horizon cannot hold them).
//!
//! - `<planet>:<x>:<y>:<z>`: on a planet or a moon, in the cell x, y, z of [`CELL_SIZE`] metres. A
//!   position is local to the parent, so these are that body's own coordinates;
//! - `space:<x>:<y>:<z>`: in open space, without a parent;
//! - `in:<parent>`: in another item (a truck, a building, a player).
//!
//! Horizon builds the same texts from the points its game servers publish (horizonserver,
//! ds_genericprops/src/streaming/mod.rs): change both together, and [`PLACES_VERSION`] with them.

use std::{
    collections::HashMap,
    sync::RwLock,
    time::{Duration, Instant},
};

use anyhow::Context;
use futures::{Stream, StreamExt, TryStreamExt};
use scylla::{client::session::Session, statement::unprepared::Statement};
use tracing::info;

use crate::{
    db::queries::{stream_all_items, stream_items_of_type, Queries, ITEMS_PAGE_SIZE, WRITES_IN_FLIGHT},
    websocket::messages::{Item, Vec3},
};

/// Side of a cell, in metres.
pub const CELL_SIZE: f64 = 2048.0;

/// What the stored places were computed with. Changing it (or deleting the `places` row of the
/// `meta` table) places every item again at the next start.
pub const PLACES_VERSION: &str = "1";

/// The items by place, whole: a place is read in one query.
pub const PLACES_VIEW: &str = "items_by_place";

/// Most places one query may ask for (ScyllaDB's `max-partition-key-restrictions-per-query`).
pub const PLACES_PER_QUERY: usize = 100;

const SPACE: &str = "space";

/// How long, after a start, the previous version of this service may still write items without a
/// place: during a rollout it flushes its cache when Kubernetes stops it, which takes up to 30 s.
const PREVIOUS_VERSION_GONE: Duration = Duration::from_secs(60);

/// Times a place is written again before giving up, 1 s then 2 s... apart: placing millions of
/// items keeps ScyllaDB busy, and a write then times out now and then.
const SET_PLACE_RETRIES: u64 = 5;

/// Types without a place: Horizon gets the worlds and the weather from other services, and a
/// player by its own uuid when they connect.
const NOT_PLACED: &[&str] = &["planet", "star", "player", "weather_system"];

/// The bodies items stand on: uuid → what the places there start with.
#[derive(Default)]
pub struct Bodies(RwLock<HashMap<String, String>>);

impl Bodies {
    /// Takes note of an item that is a body. True when it was not known yet.
    pub fn learn(&self, object_type: &str, uuid: &str) -> bool {
        let start = match object_type {
            "planet" => uuid,
            // The origin of open space: what hangs from it is there.
            "star" => SPACE,
            _ => return false,
        };
        self.0.write().unwrap().insert(uuid.to_string(), start.to_string()).is_none()
    }

    pub fn place_of(&self, item: &Item) -> Option<String> {
        self.place(&item.object_type, item.parent_id.as_deref(), item.position.as_ref())
    }

    /// The place of an item of `object_type`, None for a type that has none.
    pub fn place(&self, object_type: &str, parent_id: Option<&str>, position: Option<&Vec3>) -> Option<String> {
        if NOT_PLACED.contains(&object_type) {
            return None;
        }
        let Some(parent) = parent_id.filter(|p| !p.is_empty()) else {
            return Some(cell(SPACE, position));
        };
        Some(match self.0.read().unwrap().get(parent) {
            Some(start) => cell(start, position),
            None => inside(parent),
        })
    }
}

/// The place of what is in the item `uuid`.
pub fn inside(uuid: &str) -> String {
    format!("in:{uuid}")
}

/// The item whose inside `place` is, None for a cell.
pub fn container(place: &str) -> Option<&str> {
    place.strip_prefix("in:")
}

fn cell(start: &str, position: Option<&Vec3>) -> String {
    let index = |v: f64| (v / CELL_SIZE).floor() as i64;
    let (x, y, z) = position.map_or((0, 0, 0), |p| (index(p.x), index(p.y), index(p.z)));
    format!("{start}:{x}:{y}:{z}")
}

// ─── Schema ─────────────────────────────────────────────────────────────────

/// Creates the `place` column, the view by place and the `meta` table where they are missing. On a
/// table that already holds items, [`place_existing_items`] then fills the column.
pub async fn create_schema(session: &Session, keyspace: &str) -> anyhow::Result<()> {
    // No `ADD COLUMN IF NOT EXISTS` in ScyllaDB 6.2.
    let has_column = session
        .query_unpaged(
            "SELECT column_name FROM system_schema.columns \
             WHERE keyspace_name = ? AND table_name = 'items' AND column_name = 'place'",
            (keyspace,),
        )
        .await
        .context("Failed to read the columns of items")?
        .into_rows_result()
        .context("system_schema.columns returned no rows")?
        .rows_num()
        > 0;
    if !has_column {
        session
            .query_unpaged(format!("ALTER TABLE {keyspace}.items ADD place TEXT"), ())
            .await
            .context("Failed to add the place column")?;
    }

    // Synchronous: a flushed item leaves the cache once written, the view must have it by then.
    session
        .query_unpaged(
            format!(
                "CREATE MATERIALIZED VIEW IF NOT EXISTS {keyspace}.{PLACES_VIEW} AS \
                 SELECT * FROM {keyspace}.items WHERE place IS NOT NULL AND uuid IS NOT NULL \
                 PRIMARY KEY (place, uuid) WITH synchronous_updates = true"
            ),
            (),
        )
        .await
        .context("Failed to create the view by place")?;

    session
        .query_unpaged(
            format!("CREATE TABLE IF NOT EXISTS {keyspace}.meta (key TEXT PRIMARY KEY, value TEXT)"),
            (),
        )
        .await
        .context("Failed to create the meta table")?;
    Ok(())
}

/// The bodies of the database. Without the `object_def` index, by reading the whole table.
pub async fn load_bodies(
    session: &Session,
    queries: &Queries,
    keyspace: &str,
    type_index_built: bool,
) -> anyhow::Result<Bodies> {
    let bodies = Bodies::default();
    if type_index_built {
        for object_type in ["planet", "star"] {
            let mut items = stream_items_of_type(session, queries, object_type).await?;
            while let Some(item) = items.next().await {
                bodies.learn(&item.object_type, &item.uuid);
            }
        }
    } else {
        let mut items = stream_all_items(session, keyspace).await?;
        while let Some(item) = items.next().await {
            bodies.learn(&item.object_type, &item.uuid);
        }
    }
    info!("{} planet(s), moon(s) and star(s) known", bodies.0.read().unwrap().len());
    Ok(bodies)
}

// ─── Placing the items written before places existed ─────────────────────────

/// Gives every item its place, unless the database says it was done with [`PLACES_VERSION`].
///
/// Read again until a pass finds nothing to write, [`PREVIOUS_VERSION_GONE`] after the start at the
/// earliest. Going back to a version without places and forward again needs the `places` row of the
/// `meta` table deleted: it would not be done again otherwise.
pub async fn place_existing_items(
    session: &Session,
    queries: &Queries,
    keyspace: &str,
    bodies: &Bodies,
) -> anyhow::Result<()> {
    if stored_version(session, keyspace).await?.as_deref() == Some(PLACES_VERSION) {
        return Ok(());
    }
    info!("Placing the items of the database (once): nothing can be read by place until it ends");
    let statement =
        Statement::new(format!("SELECT {PLACED_COLUMNS} FROM {keyspace}.items")).with_page_size(ITEMS_PAGE_SIZE);
    let mut scan = session.prepare(statement).await.context("Failed to prepare the placing scan")?;
    scan.set_is_idempotent(true);
    let began = Instant::now();
    loop {
        let started = Instant::now();
        let rows = session
            .execute_iter(scan.clone(), ())
            .await
            .context("Failed to read the items to place")?
            .rows_stream::<PlacedRow>()
            .context("Failed to create typed rows stream")?
            .map_err(|e| anyhow::Error::new(e).context("Failed to read an item to place"));
        let (read, written) = place_rows(session, queries, bodies, rows).await?;
        info!("Placed {written} of {read} item(s) in {:?}", started.elapsed());
        if read == 0 || (written == 0 && began.elapsed() >= PREVIOUS_VERSION_GONE) {
            break;
        }
        tokio::time::sleep(PREVIOUS_VERSION_GONE.saturating_sub(began.elapsed())).await;
    }
    session
        .query_unpaged(
            format!("INSERT INTO {keyspace}.meta (key, value) VALUES ('places', ?)"),
            (PLACES_VERSION,),
        )
        .await
        .context("Failed to record that the items are placed")?;
    Ok(())
}

/// Places again what was recorded as being in `body`, learned after them: on its ground instead.
pub async fn place_again_on(
    session: &Session,
    queries: &Queries,
    bodies: &Bodies,
    body: &str,
) -> anyhow::Result<usize> {
    let rows = session
        .execute_iter(queries.uuids_at.clone(), (inside(body),))
        .await
        .context("Failed to read what is in a body")?
        .rows_stream::<(String,)>()
        .context("Failed to create typed rows stream")?
        .map_err(|e| anyhow::Error::new(e).context("Failed to read an item in a body"))
        // From the table: the view cannot tell when a place was written.
        .map_ok(|(uuid,)| async move {
            session
                .execute_unpaged(&queries.placed_item, (uuid,))
                .await
                .context("Failed to execute placed_item")?
                .into_rows_result()
                .context("placed_item returned no rows")?
                .maybe_first_row::<PlacedRow>()
                .context("Failed to deserialise placed_item row")
        })
        .try_buffer_unordered(WRITES_IN_FLIGHT)
        .try_filter_map(|row| std::future::ready(Ok(row)));
    let (_, written) = place_rows(session, queries, bodies, rows).await?;
    Ok(written)
}

async fn stored_version(session: &Session, keyspace: &str) -> anyhow::Result<Option<String>> {
    Ok(session
        .query_unpaged(format!("SELECT value FROM {keyspace}.meta WHERE key = 'places'"), ())
        .await
        .context("Failed to read the meta table")?
        .into_rows_result()
        .context("The meta table returned no rows")?
        .maybe_first_row::<(Option<String>,)>()
        .context("Failed to deserialise the meta table")?
        .and_then(|(value,)| value))
}

/// What [`place_rows`] needs to know of an item.
pub const PLACED_COLUMNS: &str =
    "uuid, object_def, parent_id, position, WRITETIME(object_def), place, WRITETIME(place)";

type PlacedRow =
    (String, Option<String>, Option<String>, Option<String>, Option<i64>, Option<String>, Option<i64>);

/// Writes the place of the items whose place is not the right one. Returns how many were read and
/// written.
async fn place_rows(
    session: &Session,
    queries: &Queries,
    bodies: &Bodies,
    rows: impl Stream<Item = anyhow::Result<PlacedRow>>,
) -> anyhow::Result<(usize, usize)> {
    let (mut read, mut written) = (0usize, 0usize);
    let mut reported = Instant::now();
    let results = rows
        .map_ok(|row| async move {
            match place_to_write(bodies, &row) {
                Some((place, timestamp)) => {
                    set_place(session, queries, &row.0, place.as_deref(), timestamp).await?;
                    Ok(1)
                }
                None => Ok(0),
            }
        })
        .try_buffer_unordered(WRITES_IN_FLIGHT);
    let mut results = std::pin::pin!(results);
    while let Some(wrote) = results.try_next().await? {
        read += 1;
        written += wrote;
        if reported.elapsed() >= Duration::from_secs(30) {
            reported = Instant::now();
            info!("Placing the items: {read} read, {written} written");
        }
    }
    Ok((read, written))
}

async fn set_place(
    session: &Session,
    queries: &Queries,
    uuid: &str,
    place: Option<&str>,
    timestamp: i64,
) -> anyhow::Result<()> {
    let mut retries = 0;
    while let Err(e) = session.execute_unpaged(&queries.set_place, (timestamp, place, uuid)).await {
        retries += 1;
        if retries > SET_PLACE_RETRIES {
            return Err(anyhow::Error::new(e).context(format!("Failed to place item {uuid}")));
        }
        tokio::time::sleep(Duration::from_secs(retries)).await;
    }
    Ok(())
}

/// The place to give a stored item and the timestamp to write it with, None when it has it.
///
/// Written as of the item itself, so that whatever happened to it since it was read wins: a move
/// brings its own place, and a deleted item does not come back as a row holding only a place. Just
/// after the place it had, if any: at the same timestamp, ScyllaDB keeps the larger text.
fn place_to_write(bodies: &Bodies, row: &PlacedRow) -> Option<(Option<String>, i64)> {
    let (_, object_type, parent_id, position, written_at, stored, stored_at) = row;
    let position: Option<Vec3> = position.as_deref().and_then(|p| serde_json::from_str(p).ok());
    let place = bodies.place(object_type.as_deref()?, parent_id.as_deref(), position.as_ref());
    if place == *stored {
        return None;
    }
    let written_at = (*written_at)?;
    Some((place, stored_at.map_or(written_at, |at| written_at.max(at + 1))))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLANET: &str = "4b1f0c9e-0000-4000-8000-000000000001";

    fn bodies() -> Bodies {
        let bodies = Bodies::default();
        assert!(bodies.learn("planet", PLANET));
        assert!(!bodies.learn("planet", PLANET), "known");
        assert!(bodies.learn("star", "sun"));
        assert!(!bodies.learn("crate_container", "a box"));
        bodies
    }

    fn at(x: f64, y: f64, z: f64) -> Option<Vec3> {
        Some(Vec3 { x, y, z })
    }

    fn place(parent: Option<&str>, position: Option<Vec3>) -> Option<String> {
        bodies().place("crate_container", parent, position.as_ref())
    }

    #[test]
    fn an_item_on_a_planet_is_in_a_cell_of_it() {
        assert_eq!(place(Some(PLANET), at(0.0, 2047.9, 2048.0)), Some(format!("{PLANET}:0:0:1")));
        // Below zero the cells keep their size: -1 m is in the cell before 0.
        assert_eq!(place(Some(PLANET), at(-0.1, -2048.0, -2048.1)), Some(format!("{PLANET}:-1:-1:-2")));
        assert_eq!(place(Some(PLANET), at(6_378_137.0, 0.0, -6.0)), Some(format!("{PLANET}:3114:0:-1")));
        assert_eq!(place(Some(PLANET), None), Some(format!("{PLANET}:0:0:0")), "no position: its origin");
    }

    #[test]
    fn open_space_has_its_own_cells() {
        assert_eq!(place(None, at(0.0, -1.5e11, 1.0)).as_deref(), Some("space:0:-73242188:0"));
        assert_eq!(place(Some(""), at(1.0, 1.0, 1.0)).as_deref(), Some("space:0:0:0"), "an empty parent is none");
        assert_eq!(place(Some("sun"), at(1.0, 1.0, 1.0)).as_deref(), Some("space:0:0:0"));
    }

    #[test]
    fn an_item_in_another_is_there_wherever_that_one_goes() {
        let truck = place(Some("truck"), at(1e6, 1.0, 1.0)).unwrap();
        assert_eq!(truck, "in:truck");
        assert_eq!(container(&truck), Some("truck"));
        assert_eq!(container(&format!("{PLANET}:0:0:0")), None);
    }

    #[test]
    fn worlds_weather_and_players_have_no_place() {
        for object_type in NOT_PLACED {
            assert_eq!(bodies().place(object_type, Some(PLANET), None), None, "{object_type}");
        }
    }

    fn row(position: f64, place: Option<&str>, place_at: Option<i64>) -> PlacedRow {
        let position = format!(r#"{{"x":{position},"y":0.0,"z":0.0}}"#);
        ("u".into(), Some("crate_container".into()), Some(PLANET.into()), Some(position), Some(1_000), place.map(String::from), place_at)
    }

    #[test]
    fn only_the_items_without_their_right_place_are_written() {
        let here = format!("{PLANET}:0:0:0");
        let bodies = bodies();
        assert_eq!(place_to_write(&bodies, &row(5.0, None, None)), Some((Some(here.clone()), 1_000)), "as of the item");
        assert_eq!(place_to_write(&bodies, &row(5.0, Some(&here), Some(1_000))), None);
        // Cells of another size (PLACES_VERSION): after the place it had.
        assert_eq!(place_to_write(&bodies, &row(5.0, Some("old"), Some(1_000))), Some((Some(here.clone()), 1_001)));
        // Moved by a version of this service that did not know places: as of the move.
        assert_eq!(place_to_write(&bodies, &row(5.0, Some("old"), Some(10))), Some((Some(here), 1_000)));
        // What is left of a row: nothing to place.
        let mut ghost = row(5.0, Some("old"), Some(10));
        ghost.1 = None;
        assert_eq!(place_to_write(&bodies, &ghost), None);
    }
}
