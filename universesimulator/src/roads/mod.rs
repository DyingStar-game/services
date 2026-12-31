//! The roads of the game between the villages (ADR 0025): what a journey really is, for the
//! planner, the rewards and the map. Routes say which villages are neighbours; roads, how far.

pub mod network;
pub mod tiles;

use std::collections::{BTreeSet, HashMap};

use sha2::{Digest, Sha256};
use tracing::{info, warn};
use uuid::Uuid;

use crate::db::{catalog::Federation, roads as db};
use crate::error::{AppError, Result};
use crate::state::AppState;

/// A place on a body, from its centre: a vector of length 1.
pub type Direction = [f64; 3];
/// Two villages, the lowest id first.
pub type Pair = (Uuid, Uuid);

/// To raise when the same roads would give other ways: they are then worked out again.
const REVISION: u32 = 1;
/// Between two villages roads are looked for along the line, this often (radians: 60 km on a planet).
const LOOK_EVERY: f64 = 0.01;

/// A direction, by latitude and longitude in degrees as the game shows them.
pub fn direction(lat: f64, lon: f64) -> Direction {
    let (lat, lon) = (lat.to_radians(), lon.to_radians());
    [lat.cos() * lon.cos(), lat.sin(), lat.cos() * lon.sin()]
}

pub fn metres(a: Direction, b: Direction, radius: f64) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt() * radius
}

fn unit(v: [f64; 3]) -> Option<(Direction, f64)> {
    let length = v.iter().map(|n| n * n).sum::<f64>().sqrt();
    (length > 0.0).then(|| (v.map(|n| n / length), length))
}

/// `lat, lon, lat, lon…` in degrees, to a metre or so.
fn degrees(line: &[Direction]) -> Vec<f64> {
    let rounded = |n: f64| (n * 1e5).round() / 1e5;
    line.iter().flat_map(|[x, y, z]| [rounded(y.clamp(-1.0, 1.0).asin().to_degrees()), rounded(z.atan2(*x).to_degrees())]).collect()
}

/// What is known of the roads of a federation.
#[derive(Default)]
pub struct Known {
    /// Length of the road between two villages.
    pub metres: HashMap<Pair, f64>,
    /// Just worked out, to be written once the routes are.
    fresh: Option<(String, HashMap<Pair, network::Way>)>,
}

/// The roads between `pairs` of villages. `places`: every village of the planet, simulated or not,
/// since roads go through them all. Worked out only when something they depend on has changed; what
/// was known stays when the terrain cannot be read.
pub async fn between(st: &AppState, fed: &Federation, places: &HashMap<Uuid, [f64; 3]>, pairs: &BTreeSet<Pair>) -> Result<Known> {
    let known = Known { metres: db::lengths(&st.pool, fed.id).await?, fresh: None };
    match work_out(st, fed, places, pairs).await {
        Ok(Some((key, ways))) => {
            info!(federation = %fed.code, routes = pairs.len(), roads = ways.len(), "roads between the villages worked out");
            Ok(Known { metres: ways.iter().map(|(pair, way)| (*pair, way.metres)).collect(), fresh: Some((key, ways)) })
        }
        Ok(None) => Ok(known),
        Err(e) => {
            warn!(federation = %fed.code, error = %e, "roads not read: distances stay as they were");
            Ok(known)
        }
    }
}

async fn work_out(st: &AppState, fed: &Federation, places: &HashMap<Uuid, [f64; 3]>, pairs: &BTreeSet<Pair>) -> Result<Option<(String, HashMap<Pair, network::Way>)>> {
    let ground = &fed.planet_internal_name;
    let Some(version) = st.clients.terrain.roads_version(ground).await? else { return Ok(None) };
    let key = key(ground, &version, places, pairs);
    if db::key(&st.pool, fed.id).await?.as_deref() == Some(key.as_str()) {
        return Ok(None);
    }
    let mut radius: f64 = 0.0;
    let mut on_ground = HashMap::new();
    for (id, at) in places {
        if let Some((place, height)) = unit(*at) {
            radius = radius.max(height);
            on_ground.insert(*id, place);
        }
    }
    let pairs: Vec<Pair> = pairs.iter().copied().collect();
    let look: Vec<Direction> = pairs.iter().filter_map(|(a, b)| Some(line(*on_ground.get(a)?, *on_ground.get(b)?))).flatten().collect();
    let roads = st.clients.terrain.roads_near(ground, &look).await?;
    // A tenth of a second for a hundred villages: not on the threads that answer requests.
    let ways = tokio::task::spawn_blocking(move || network::ways(&roads, &on_ground, &pairs, radius))
        .await
        .map_err(|e| AppError::Upstream { service: "terrain", status: 0, code: "ROADS".into(), message: e.to_string() })?;
    Ok(Some((key, ways)))
}

/// Writes what was just worked out on the routes, whoever made them; nothing when nothing changed.
pub async fn keep(st: &AppState, fed: &Federation, known: Known) -> Result<()> {
    let Some((key, ways)) = known.fresh else { return Ok(()) };
    let roads = ways.into_iter().map(|(pair, way)| (pair, way.metres, degrees(&way.line))).collect::<Vec<_>>();
    db::replace(&st.pool, fed.id, &key, &roads).await
}

/// Places on the line from one to the other, both ends included.
fn line(a: Direction, b: Direction) -> Vec<Direction> {
    let steps = (metres(a, b, 1.0) / LOOK_EVERY).ceil().max(1.0) as usize;
    (0..=steps)
        .filter_map(|i| unit(std::array::from_fn(|k| a[k] + (b[k] - a[k]) * i as f64 / steps as f64)))
        .map(|(place, _)| place)
        .collect()
}

fn key(ground: &str, version: &str, places: &HashMap<Uuid, [f64; 3]>, pairs: &BTreeSet<Pair>) -> String {
    let mut sorted: Vec<_> = places.iter().collect();
    sorted.sort_by_key(|(id, _)| **id);
    let digest = Sha256::digest(format!("{REVISION} {ground} {version} {sorted:?} {pairs:?}"));
    digest.iter().map(|b| format!("{b:02x}")).collect()
}
