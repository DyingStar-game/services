//! What a village becomes over the days to come, as it is set and as it could be (ADR 0024). Writes nothing: any
//! moderation role may ask.

use std::collections::{BTreeMap, HashMap};

use axum::{extract::{Path, State}, Json};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::db::{catalog, population as db, world};
use crate::error::{AppError, Result};
use crate::population::{forecast::{self, Good, Point, Start}, Cohorts, Settings};
use crate::simulation::crowd_economy::WORK_SOURCE;
use crate::state::AppState;

const DEFAULT_DAYS: u32 = 7;
const MAX_DAYS: u32 = 30;
const MAX_DELIVERIES: usize = 100;

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct ForecastBody {
    pub days: Option<u32>,
    /// Settings to try, among `forecast::LEVERS`.
    pub settings: HashMap<String, f64>,
    /// What players would bring, in units a day, by resource.
    pub deliveries: HashMap<Uuid, f64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Forecast {
    pub village_id: Uuid,
    pub days: u32,
    /// Whether the crowd earns and spends here (`crowd_economy`); if not, only its number and its goods move.
    pub paid: bool,
    /// What can be tried, and what it is worth in this village today.
    pub levers: BTreeMap<&'static str, f64>,
    /// The goods the village consumes or produces, in the order of the points' `stocks`.
    pub goods: Vec<GoodView>,
    pub current: Vec<PointView>,
    /// The same village with what was asked; absent when nothing was.
    pub tried: Option<Vec<PointView>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GoodView {
    pub resource_id: Uuid,
    pub rate_per_hour: f64,
    pub available: i64,
    pub capacity: Option<i64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PointView {
    pub hour: f64,
    pub population: i64,
    pub fund: i64,
    pub activity: f64,
    pub hardship: f64,
    pub stocks: Vec<i64>,
}

impl From<Point> for PointView {
    fn from(p: Point) -> Self {
        Self { hour: p.hour, population: p.population, fund: p.fund, activity: p.activity, hardship: p.hardship, stocks: p.stocks }
    }
}

fn check(body: &ForecastBody) -> Result<u32> {
    let days = body.days.unwrap_or(DEFAULT_DAYS);
    if !(1..=MAX_DAYS).contains(&days) {
        return Err(AppError::BadRequest(format!("days must be between 1 and {MAX_DAYS}")));
    }
    if let Some(key) = body.settings.keys().find(|k| !forecast::LEVERS.contains(&k.as_str())) {
        return Err(AppError::BadRequest(format!("{key} cannot be tried")));
    }
    let values = || body.settings.values().chain(body.deliveries.values());
    if values().any(|v| !v.is_finite() || *v < 0.0) || body.deliveries.len() > MAX_DELIVERIES {
        return Err(AppError::BadRequest("settings and deliveries must be numbers, 0 or more".into()));
    }
    Ok(days)
}

pub async fn forecast(State(st): State<AppState>, Path(id): Path<Uuid>, body: Option<Json<ForecastBody>>) -> Result<Json<Forecast>> {
    let body = body.map(|Json(b)| b).unwrap_or_default();
    let days = check(&body)?;
    let village = world::get_village(&st.pool, id).await?.ok_or_else(|| AppError::NotFound(format!("village {id}")))?;
    let layers = db::load_settings(&st.pool).await?;
    let settings = layers.for_village(id, village.village_type.as_deref());
    let start = start(&st, &village, &settings, &Settings::layered(&[&layers.default])).await?;
    if let Some(r) = body.deliveries.keys().find(|r| !start.goods.iter().any(|g| g.resource == **r)) {
        return Err(AppError::BadRequest(format!("the village neither consumes nor produces {r}")));
    }

    let hours = f64::from(days) * 24.0;
    let play = |start: &Start, s: &Settings| forecast::run(start, s, hours).into_iter().map(PointView::from).collect::<Vec<_>>();
    let tried = (!body.settings.is_empty() || !body.deliveries.is_empty()).then(|| {
        let mut other = start.clone();
        for g in &mut other.goods {
            g.delivered_per_day = body.deliveries.get(&g.resource).copied().unwrap_or(0.0);
        }
        play(&other, &settings.with(&body.settings))
    });
    Ok(Json(Forecast {
        village_id: id,
        days,
        paid: settings.get("crowd_economy") >= 1.0,
        levers: forecast::LEVERS.iter().map(|k| (*k, settings.get(k))).collect(),
        goods: start
            .goods
            .iter()
            .map(|g| GoodView { resource_id: g.resource, rate_per_hour: g.rate_per_hour, available: g.available as i64, capacity: g.capacity.map(|c| c as i64) })
            .collect(),
        current: play(&start, &settings),
        tried,
    }))
}

/// The village as it is now. [planet]: the settings of the engine's clock, the same for every village.
async fn start(st: &AppState, village: &world::Village, s: &Settings, planet: &Settings) -> Result<Start> {
    let state = db::state(&st.pool).await?;
    let purse = db::load_purses(&st.pool).await?.remove(&village.id).unwrap_or_default();
    let fund = db::list_economy(&st.pool, Some(village.id)).await?.first().map_or(0, |e| e.fund);
    let step_hours = planet.get("step_hours").max(1.0 / 60.0);
    let years_per_step = step_hours / planet.get("hours_per_year").max(step_hours);
    Ok(Start {
        village: village.id,
        cohorts: db::load_cohorts(&st.pool).await?.remove(&village.id).unwrap_or_else(|| Cohorts::initial(village.population, s)),
        fund,
        purse,
        goods: goods(st, village).await?,
        seed: state.seed,
        first_step: (state.years / years_per_step).round() as u64,
        years_per_step,
        step_hours,
        time_scale: st.cfg.sim_time_scale,
    })
}

/// The goods that move by themselves in the village: a stock without a flow would be a flat line.
async fn goods(st: &AppState, village: &world::Village) -> Result<Vec<Good>> {
    let price: HashMap<Uuid, f64> = catalog::list_resources(&st.pool).await?.into_iter().map(|r| (r.id, r.base_price)).collect();
    let mut goods: BTreeMap<Uuid, Good> = BTreeMap::new();
    for f in world::list_flows(&st.pool, Some(village.id), None).await? {
        let g = goods.entry(f.resource_id).or_insert_with(|| Good {
            resource: f.resource_id,
            available: 0.0,
            capacity: Some(0.0),
            rate_per_hour: 0.0,
            work_per_hour: 0.0,
            price: price.get(&f.resource_id).copied().unwrap_or(0.0),
            delivered_per_day: 0.0,
        });
        g.rate_per_hour += f.rate_per_hour;
        if f.source == WORK_SOURCE {
            g.work_per_hour += (-f.rate_per_hour).max(0.0);
        }
    }
    for l in world::list_stock_levels(&st.pool, None, Some(village.id)).await? {
        if let Some(g) = goods.get_mut(&l.resource_id) {
            g.available += l.available() as f64;
        }
    }
    let mut limits: HashMap<Uuid, Option<f64>> = HashMap::new();
    for c in world::list_capacities(&st.pool, None, Some(village.id), None).await? {
        let sum = limits.entry(c.resource_id).or_insert(Some(0.0));
        // One depot without a limit is enough for the village to have none.
        *sum = sum.zip(c.capacity).map(|(a, b)| a + b as f64);
    }
    Ok(goods.into_values().map(|g| Good { capacity: limits.get(&g.resource).copied().flatten(), ..g }).collect())
}
