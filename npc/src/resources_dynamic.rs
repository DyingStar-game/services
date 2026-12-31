//! Client for the `resourcesDynamic` service — the authority on each planet's
//! rotation period (`rotation_h`). We fetch the whole planet catalogue over its
//! REST API once at startup (and refresh periodically), then resolve each NPC's
//! planet to its rotation period locally.
//!
//! We deliberately do NOT ask resourcesDynamic for the time-of-day each tick:
//! its rotation phase is a pure function of wall-clock time with no epoch offset
//! (`spinAngle = 2π · unix_seconds / (rotation_h · 3600)`), so once we know
//! `rotation_h` the [`PlanetClock`](crate::clock::PlanetClock) computes the hour
//! locally and drift-free. resourcesDynamic is only the source of the parameter.

use std::{collections::HashMap, sync::Arc, time::Duration};

use serde::Deserialize;
use tokio::sync::RwLock;
use tracing::{info, warn};

use crate::solar::Orbit;

/// Resolved rotation parameters for one planet.
#[derive(Debug, Clone)]
pub struct PlanetInfo {
    pub uuid: Option<String>,
    /// Rotation period in hours — the length of one planetary day.
    pub rotation_h: f64,
    /// Its way round its star, when that is known.
    pub orbit: Option<Orbit>,
}

/// One planet row as returned by `GET /api/planets`. drizzle serialises the
/// schema's JS property names, so keys are camelCase (`internalName`,
/// `rotationH`).
#[derive(Debug, Deserialize)]
struct PlanetRow {
    #[serde(default)]
    uuid: Option<String>,
    name: String,
    #[serde(rename = "internalName")]
    internal_name: String,
    #[serde(rename = "rotationH")]
    rotation_h: f64,
    #[serde(default, rename = "systemId")]
    system_id: Option<i64>,
    #[serde(flatten)]
    elements: Option<Elements>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Elements {
    periapsis_au: f64,
    apoapsis_au: f64,
    inc_rad: f64,
    node_rad: f64,
    arg_peri_rad: f64,
    mean_anomaly_rad: f64,
    tilt_rad: f64,
    mass_kg: f64,
}

impl Elements {
    fn around(self, star_kg: f64) -> Orbit {
        Orbit {
            periapsis_au: self.periapsis_au,
            apoapsis_au: self.apoapsis_au,
            inc: self.inc_rad,
            node: self.node_rad,
            arg_peri: self.arg_peri_rad,
            mean_anomaly: self.mean_anomaly_rad,
            tilt: self.tilt_rad,
            mass_kg: self.mass_kg,
            star_kg,
        }
    }
}

/// `GET /api/systems/{id}`: its star's mass is all we want.
#[derive(Debug, Deserialize)]
struct SystemResponse {
    data: SystemRow,
}

#[derive(Debug, Deserialize)]
struct SystemRow {
    #[serde(default)]
    stars: Vec<StarRow>,
}

#[derive(Debug, Deserialize)]
struct StarRow {
    #[serde(rename = "massKg")]
    mass_kg: f64,
}

#[derive(Debug, Deserialize)]
struct PlanetsResponse {
    #[serde(default)]
    data: Vec<PlanetRow>,
}

/// Lookup of planets by `name` and `internal_name` (both lowercased), so a
/// roster can reference either `"Tarsis 4"` or `"tarsis_4"`.
#[derive(Debug, Default)]
pub struct PlanetCatalog {
    by_key: HashMap<String, PlanetInfo>,
}

impl PlanetCatalog {
    /// `stars`: the mass (kg) of the star of each system.
    fn from_rows(rows: Vec<PlanetRow>, stars: &HashMap<i64, f64>) -> Self {
        let mut by_key = HashMap::new();
        for r in rows {
            let star = r.system_id.and_then(|id| stars.get(&id));
            let orbit = r.elements.zip(star).map(|(e, kg)| e.around(*kg));
            let info = PlanetInfo { uuid: r.uuid.clone(), rotation_h: r.rotation_h, orbit };
            by_key.insert(r.name.to_lowercase(), info.clone());
            by_key.insert(r.internal_name.to_lowercase(), info);
        }
        Self { by_key }
    }

    /// Rotation parameters for a planet named `key` (its `name` or
    /// `internal_name`, case-insensitive), if known.
    pub fn get(&self, key: &str) -> Option<&PlanetInfo> {
        self.by_key.get(&key.to_lowercase())
    }

    /// Rotation period for `key`, falling back to `fallback` when the planet (or
    /// the whole catalogue) is unknown — so NPCs keep running even if
    /// resourcesDynamic is unreachable.
    pub fn rotation_h_or(&self, key: &str, fallback: f64) -> f64 {
        self.get(key).map(|p| p.rotation_h).unwrap_or(fallback)
    }

    fn len(&self) -> usize {
        // Two keys per planet (name + internal_name).
        self.by_key.len() / 2
    }
}

/// Fetch the planet catalogue from `GET {http_base}/api/planets`.
async fn fetch(http_base: &str) -> anyhow::Result<PlanetCatalog> {
    let url = format!("{}/api/planets", http_base.trim_end_matches('/'));
    let resp: PlanetsResponse = get(&url).await?;
    let mut stars = HashMap::new();
    for id in resp.data.iter().filter_map(|r| r.system_id) {
        if stars.contains_key(&id) {
            continue;
        }
        // Without it the clocks count the planet's turns, as before: no reason to lose the catalogue.
        match get::<SystemResponse>(&format!("{}/api/systems/{id}", http_base.trim_end_matches('/'))).await {
            Ok(s) => stars.extend(s.data.stars.first().map(|star| (id, star.mass_kg))),
            Err(e) => warn!(system = id, error = %e, "no star for this system: its planets' clocks ignore the sun"),
        }
    }
    Ok(PlanetCatalog::from_rows(resp.data, &stars))
}

async fn get<T: serde::de::DeserializeOwned>(url: &str) -> anyhow::Result<T> {
    Ok(reqwest::Client::new()
        .get(url)
        .timeout(Duration::from_secs(10))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?)
}

/// A shared, periodically-refreshed planet catalogue. Cheap to clone (`Arc`).
#[derive(Clone)]
pub struct PlanetCatalogHandle {
    inner: Arc<RwLock<PlanetCatalog>>,
}

impl PlanetCatalogHandle {
    /// Build a handle and populate it once from resourcesDynamic. A failed fetch
    /// is non-fatal: the catalogue stays empty and callers fall back to the
    /// configured default rotation period.
    pub async fn bootstrap(http_base: &str) -> Self {
        let catalog = match fetch(http_base).await {
            Ok(c) => {
                info!(planets = c.len(), base = %http_base, "loaded planet catalogue from resourcesDynamic");
                c
            }
            Err(e) => {
                warn!(error = %e, base = %http_base, "could not load planet catalogue; using fallback rotation period");
                PlanetCatalog::default()
            }
        };
        Self { inner: Arc::new(RwLock::new(catalog)) }
    }

    /// An empty catalogue (every lookup falls back), without any fetch.
    #[cfg(test)]
    pub fn empty() -> Self {
        Self { inner: Arc::new(RwLock::new(PlanetCatalog::default())) }
    }

    /// Rotation period for `planet_key`, or `fallback` when unknown.
    pub async fn rotation_h_or(&self, planet_key: &str, fallback: f64) -> f64 {
        self.inner.read().await.rotation_h_or(planet_key, fallback)
    }

    /// The way of `planet_key` round its star, when it is known.
    pub async fn orbit(&self, planet_key: &str) -> Option<Orbit> {
        self.inner.read().await.get(planet_key).and_then(|p| p.orbit)
    }

    /// Spawn a background task that re-fetches the catalogue every `interval`,
    /// swapping it in on success and leaving the previous one on failure.
    pub fn spawn_refresh(&self, http_base: String, interval: Duration) {
        let inner = Arc::clone(&self.inner);
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(interval);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            ticker.tick().await; // consume the immediate first tick
            loop {
                ticker.tick().await;
                match fetch(&http_base).await {
                    Ok(c) => {
                        let n = c.len();
                        *inner.write().await = c;
                        info!(planets = n, "refreshed planet catalogue");
                    }
                    Err(e) => warn!(error = %e, "planet catalogue refresh failed; keeping previous"),
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> PlanetCatalog {
        PlanetCatalog::from_rows(
            vec![
                PlanetRow {
                    uuid: Some("uuid-4".into()),
                    name: "Tarsis 4".into(),
                    internal_name: "tarsis_4".into(),
                    rotation_h: 25.0,
                    system_id: None,
                    elements: None,
                },
                PlanetRow {
                    uuid: Some("uuid-3".into()),
                    name: "Tarsis 3".into(),
                    internal_name: "tarsis_3".into(),
                    rotation_h: 24.0,
                    system_id: None,
                    elements: None,
                },
            ],
            &HashMap::new(),
        )
    }

    #[test]
    fn resolves_by_name_and_internal_name_case_insensitively() {
        let c = catalog();
        assert_eq!(c.get("Tarsis 4").unwrap().rotation_h, 25.0);
        assert_eq!(c.get("tarsis_4").unwrap().rotation_h, 25.0);
        assert_eq!(c.get("TARSIS_4").unwrap().rotation_h, 25.0);
        assert_eq!(c.get("tarsis_3").unwrap().rotation_h, 24.0);
    }

    #[test]
    fn falls_back_when_unknown() {
        let c = catalog();
        assert_eq!(c.rotation_h_or("tarsis_4", 99.0), 25.0);
        assert_eq!(c.rotation_h_or("no_such_planet", 99.0), 99.0);
        assert_eq!(PlanetCatalog::default().rotation_h_or("tarsis_4", 25.0), 25.0);
    }

    #[test]
    fn parses_rest_payload_shape() {
        let raw = r#"{"success":true,"count":1,"data":[
            {"id":5,"uuid":"abc","name":"Tarsis 4","internalName":"tarsis_4",
             "tidalLocked":false,"tiltRad":0.26,"rotationH":25.0}
        ]}"#;
        let resp: PlanetsResponse = serde_json::from_str(raw).unwrap();
        let c = PlanetCatalog::from_rows(resp.data, &HashMap::new());
        assert_eq!(c.get("tarsis_4").unwrap().rotation_h, 25.0);
        assert_eq!(c.get("tarsis_4").unwrap().uuid.as_deref(), Some("abc"));
    }

    /// As the service sends it (27 December 2026): the planet and its star make the hour of the sun.
    #[test]
    fn a_planet_and_its_star_give_its_orbit() {
        let raw = r#"{"data":[{"id":2,"uuid":"f9","systemId":1,"name":"SandBox","internalName":"tarsis_3",
            "massKg":4.7059360000000005e24,"periapsisAu":0.5335,"apoapsisAu":0.5665,"incRad":0.02617993877991494,
            "nodeRad":1.9198621771937625,"argPeriRad":0.7853981633974483,"meanAnomalyRad":0.3490658503988659,
            "tiltRad":0.2617993877991494,"rotationH":25}]}"#;
        let rows = || serde_json::from_str::<PlanetsResponse>(raw).unwrap().data;
        let star: SystemResponse =
            serde_json::from_str(r#"{"data":{"id":1,"stars":[{"massKg":1.5088184e30}]}}"#).unwrap();
        let known = PlanetCatalog::from_rows(rows(), &HashMap::from([(1, star.data.stars[0].mass_kg)]));
        let shift = |o: Orbit| o.solar_shift(40.0, 1_798_382_109.0);
        let read = known.get("tarsis_3").unwrap().orbit.expect("both are known");
        assert!((shift(read) - shift(crate::solar::SANDBOX)).abs() < 1e-6, "{read:?}");
        assert_eq!(PlanetCatalog::from_rows(rows(), &HashMap::new()).get("tarsis_3").unwrap().orbit, None);
    }
}
