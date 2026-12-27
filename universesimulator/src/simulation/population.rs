//! Tick step of the population engine (observation mode): ageing, births, deaths and migrations of the
//! cohorts, replayed hourly with a capped catch-up. It reads nothing of the economy and writes nothing to it
//! (`couple_economy` is a later lot): a village that is not active is frozen, since only active villages are read.

use std::collections::HashMap;

use time::OffsetDateTime;
use uuid::Uuid;

use super::{crowd_economy::Ledgers, TickReport};
use crate::db::{catalog::Federation, population as db, world};
use crate::error::Result;
use crate::population::{clock, migration, rng::Rng, roster::{Post, Roster}, vital, Cohorts, Settings};

pub async fn run(st: &crate::state::AppState, federations: &[Federation], now: OffsetDateTime, report: &mut TickReport) -> Result<()> {
    let state = db::state(&st.pool).await?;
    if !state.enabled {
        return Ok(());
    }
    let layers = db::load_settings(&st.pool).await?;
    let global = Settings::layered(&[&layers.default]);
    let plan = clock::plan(state.last_step_at, now, &global);
    if plan.steps == 0 {
        if state.last_step_at.is_none() {
            db::save_clock(&mut *st.pool.acquire().await?, state.years, plan.new_last_step_at).await?;
        }
        // No step is due, but a village the engine has not founded yet (new, or started over at a test tier) is
        // founded now: it must not wait up to an hour to have inhabitants.
        if !db::has_unfounded_village(&st.pool).await? {
            return Ok(());
        }
    }

    let mut cohorts = db::load_cohorts(&st.pool).await?;
    let first_step = (state.years / plan.years_per_step).round() as u64;
    let mut villages = Vec::new();
    let mut edges = Vec::new();
    for fed in federations {
        villages.extend(world::active_villages(&st.pool, fed.id).await?);
        edges.extend(world::route_edges(&st.pool, fed.id).await?);
    }
    let settings: Vec<Settings> = villages.iter().map(|v| layers.for_village(v.id, v.village_type.as_deref())).collect();
    // Starting cohorts: once, from the population the world file gives; never rewritten from it afterwards.
    let fresh: Vec<bool> = villages.iter().map(|v| !cohorts.contains_key(&v.id)).collect();
    let mut rosters_db = db::load_rosters(&st.pool).await?;
    let mut current: Vec<Cohorts> = villages.iter().zip(&settings).map(|(v, s)| *cohorts.entry(v.id).or_insert_with(|| Cohorts::initial(v.population, s))).collect();
    // Notables: founded with the village's first cohorts; the fund starts with its provisional share per head.
    let mut rosters: Vec<Roster> = villages
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let mut r = rosters_db.remove(&v.id).unwrap_or_default();
            if fresh[i] && r.people.is_empty() {
                let mut rng = Rng::for_step(state.seed, v.id.as_u128(), u64::MAX);
                r.people = Roster::found(current[i].adult, state.years, &settings[i], &mut rng);
                r.anonymous_share = (settings[i].get("fund_start_per_capita") * v.population as f64).round() as i64;
            }
            for name in crate::population::posts::slots(&settings[i]) {
                if !r.posts.iter().any(|p| p.name == name) {
                    r.posts.push(Post { name, holder: None, vacant_since_years: Some(state.years), dirty: true });
                }
            }
            r
        })
        .collect();
    let index: HashMap<Uuid, usize> = villages.iter().enumerate().map(|(i, v)| (v.id, i)).collect();
    let links: Vec<migration::Link> = edges
        .iter()
        .filter_map(|e| Some(migration::Link { from: *index.get(&e.from)?, to: *index.get(&e.to)?, distance_m: e.distance_m }))
        .collect();
    let mut flows = vec![db::Flows::default(); villages.len()];
    let day_of = |step: u64| (state.years + (step - first_step + 1) as f64 * plan.years_per_step).floor() as i64;
    let mut last_day = day_of(first_step);

    let step_game_hours = global.get("step_hours") * st.cfg.sim_time_scale;
    let mut ledgers = Ledgers::load(&st.pool, federations, &villages, &settings, step_game_hours, plan.steps).await?;

    // Everything this tick writes is one transaction: a reader sees the cohorts and the clock of the same step.
    let mut tx = st.pool.begin().await?;
    for n in 0..plan.steps {
        let step = first_step + n;
        for (i, v) in villages.iter().enumerate() {
            let mut rng = Rng::for_step(state.seed, v.id.as_u128(), step);
            let out = vital::step(&mut current[i], &settings[i], vital::Factors::default(), plan.years_per_step, &mut rng);
            let mut roster_rng = Rng::for_step(state.seed ^ 0x5ca1_ab1e, v.id.as_u128(), step);
            rosters[i].step(&out, current[i].adult, state.years + (n + 1) as f64 * plan.years_per_step, &settings[i], &mut roster_rng);
            ledgers.step(v.id, &current[i], &mut rosters[i].anonymous_share, &settings[i]);
            flows[i].births += out.births;
            flows[i].deaths += out.deaths;
            flows[i].arrivals += out.arrivals;
            flows[i].departures += out.departures;
        }
        if !links.is_empty() {
            let places: Vec<migration::Place> = villages.iter().enumerate().map(|(i, v)| migration::Place { id: v.id.as_u128(), adults: current[i].adult, prosperity: 1.0 }).collect();
            for (from, to, people) in migration::plan(&places, &links, &settings[0], plan.years_per_step, state.seed, step) {
                let moved = people.min(current[from].adult);
                current[from].adult -= moved;
                current[to].adult += moved;
                flows[from].departures += moved;
                flows[to].arrivals += moved;
            }
        }
        let day = day_of(step);
        if day != last_day || n + 1 == plan.steps {
            let date = (now.date()).saturating_sub(time::Duration::days((plan.steps - 1 - n) as i64 / 24));
            for (i, v) in villages.iter().enumerate() {
                db::record_day(&mut tx, date, v.id, &current[i], &flows[i]).await?;
                flows[i] = db::Flows::default();
            }
            last_day = day;
        }
    }
    for (i, v) in villages.iter().enumerate() {
        db::save_cohorts(&mut tx, v.id, &current[i]).await?;
        db::save_roster(&mut tx, v.id, &rosters[i]).await?;
    }
    ledgers.save(&mut tx).await?;
    db::save_clock(&mut tx, state.years + plan.steps as f64 * plan.years_per_step, plan.new_last_step_at).await?;
    tx.commit().await?;
    report.population_steps += plan.steps as usize;
    report.population_total = current.iter().map(Cohorts::total).sum();
    Ok(())
}
