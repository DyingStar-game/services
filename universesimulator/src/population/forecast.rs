//! What a village becomes over the days to come (ADR 0024): the engine's own steps (`vital`, `economy`) and its flows
//! played ahead in memory. Pure: nothing is read nor written here, so that a setting can be tried before it is saved.
//!
//! Left out on purpose, being the business of others or of chance: migrations between villages, the notables' own wealth,
//! and the missions under way. What players bring is an assumption of the caller's (`Good::delivered_per_day`).

use uuid::Uuid;

use super::{economy::{self, Need, Purse, Staff}, rng::Rng, vital, Cohorts, Settings};

/// The settings that can be tried: those the economy of a village reads. The clock and the demography are the planet's.
pub const LEVERS: &[&str] = &[
    "crowd_activity_floor",
    "crowd_fund_days",
    "crowd_spend_share_day",
    "executive_import_share",
    "lodging_itinerant_night",
    "lodging_refugee_month",
    "lodging_resident_month",
    "pay_executive_day",
    "pay_foreman_hour",
    "pay_itinerant_day",
    "pay_refugee_coupon_share",
    "pay_refugee_day",
    "pay_worker_hour",
    "work_hours_per_day",
];

/// The most points of a curve: a week, hour by hour. Longer forecasts are thinned out.
const MAX_POINTS: u64 = 168;

/// A good of the village, all its warehouses summed.
#[derive(Debug, Clone, PartialEq)]
pub struct Good {
    pub resource: Uuid,
    pub available: f64,
    /// What the depots hold at most; `None`: no limit.
    pub capacity: Option<f64>,
    /// Every flow of it, in units a game hour (negative: consumed).
    pub rate_per_hour: f64,
    /// The part of the consumption that is work (positive): without it, less is done.
    pub work_per_hour: f64,
    pub price: f64,
    /// What players are supposed to bring, in units a real day.
    pub delivered_per_day: f64,
}

/// Where the village stands now, and the clock of the engine.
#[derive(Debug, Clone)]
pub struct Start {
    pub village: Uuid,
    pub cohorts: Cohorts,
    pub fund: i64,
    pub purse: Purse,
    pub goods: Vec<Good>,
    pub seed: i64,
    pub first_step: u64,
    pub years_per_step: f64,
    /// Real hours of a step, and how many game hours pass in a real one.
    pub step_hours: f64,
    pub time_scale: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Point {
    /// Real hours from now.
    pub hour: f64,
    pub population: i64,
    pub fund: i64,
    /// Share of its work the village can do (0..1).
    pub activity: f64,
    /// Share of their lodging that those paid by the task cannot pay (0..1).
    pub hardship: f64,
    /// In the order of `Start::goods`.
    pub stocks: Vec<i64>,
}

/// The village over `hours` real hours under `s`, now included. The same start gives the same births and deaths whatever
/// the settings tried: two curves differ by what was changed, never by luck.
pub fn run(start: &Start, s: &Settings, hours: f64) -> Vec<Point> {
    let steps = (hours / start.step_hours).ceil().max(0.0) as u64;
    let every = steps.div_ceil(MAX_POINTS).max(1);
    let game_hours = start.step_hours * start.time_scale;
    let paid = s.get("crowd_economy") >= 1.0;
    let (mut cohorts, mut fund, mut purse) = (start.cohorts, start.fund, start.purse);
    let mut stocks: Vec<f64> = start.goods.iter().map(|g| g.available.max(0.0)).collect();
    let mut points = vec![point(0.0, &cohorts, fund, &purse, &stocks)];
    for n in 0..steps {
        let mut rng = Rng::for_step(start.seed, start.village.as_u128(), start.first_step + n);
        vital::step(&mut cohorts, s, vital::Factors::default(), start.years_per_step, &mut rng);
        if paid {
            let needs: Vec<Need> = start
                .goods
                .iter()
                .zip(&stocks)
                .filter(|(g, _)| g.work_per_hour > 0.0)
                .map(|(g, held)| Need { available: *held as i64, per_hour: g.work_per_hour, price: g.price })
                .collect();
            let (activity, brought) = economy::activity(&needs, game_hours, s);
            purse.convoys = purse.convoys.saturating_add(brought);
            economy::step(&mut fund, &mut purse, &Staff::of(&cohorts, s), activity, game_hours, s);
        }
        for (g, held) in start.goods.iter().zip(&mut stocks) {
            let moved = g.rate_per_hour * game_hours + g.delivered_per_day.max(0.0) * start.step_hours / 24.0;
            // A depot already over its limit keeps what it has: it only takes no more.
            let limit = g.capacity.unwrap_or(f64::INFINITY).max(*held);
            *held = (*held + moved).clamp(0.0, limit);
        }
        if (n + 1) % every == 0 || n + 1 == steps {
            points.push(point((n + 1) as f64 * start.step_hours, &cohorts, fund, &purse, &stocks));
        }
    }
    points
}

fn point(hour: f64, cohorts: &Cohorts, fund: i64, purse: &Purse, stocks: &[f64]) -> Point {
    Point {
        hour,
        population: cohorts.total(),
        fund,
        activity: purse.activity,
        hardship: purse.hardship,
        stocks: stocks.iter().map(|q| q.floor() as i64).collect(),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn settings(changes: &[(&str, f64)]) -> Settings {
        let base = [
            ("crowd_economy", 1.0),
            ("pay_itinerant_day", 60.0),
            ("pay_worker_hour", 12.0),
            ("lodging_itinerant_night", 15.0),
            ("crowd_spend_share_day", 0.25),
        ];
        let map: HashMap<String, f64> = base.iter().chain(changes).map(|(k, v)| (k.to_string(), *v)).collect();
        Settings::layered(&[&map])
    }

    /// A factory of a thousand people that burns 500 kg an hour and holds ten hours of it.
    fn factory(delivered_per_day: f64) -> Start {
        Start {
            village: Uuid::from_u128(7),
            cohorts: Cohorts::initial(1000, &settings(&[])),
            fund: 0,
            purse: Purse { activity: 1.0, ..Purse::default() },
            goods: vec![Good {
                resource: Uuid::from_u128(1),
                available: 5000.0,
                capacity: Some(100_000.0),
                rate_per_hour: -500.0,
                work_per_hour: 500.0,
                price: 12.0,
                delivered_per_day,
            }],
            seed: 3,
            first_step: 40,
            years_per_step: 1.0 / 24.0,
            step_hours: 1.0,
            time_scale: 1.0,
        }
    }

    #[test]
    fn a_factory_nobody_supplies_stops_when_its_stock_is_out() {
        let points = run(&factory(0.0), &settings(&[]), 24.0);
        assert_eq!(points.len(), 25, "now, then each hour");
        assert_eq!((points[0].stocks[0], points[10].stocks[0], points[24].stocks[0]), (5000, 0, 0));
        assert_eq!((points[10].activity, points[11].activity), (1.0, 0.0));
        assert!(points[24].hardship > 0.0, "no task, no pay, no bunk");
    }

    #[test]
    fn enough_deliveries_keep_it_running() {
        let points = run(&factory(12_000.0), &settings(&[]), 72.0);
        assert!(points.iter().all(|p| p.stocks[0] == 5000 && p.activity == 1.0));
    }

    #[test]
    fn a_setting_changes_what_it_rules_and_nothing_else() {
        let (now, tried) = (run(&factory(0.0), &settings(&[]), 72.0), run(&factory(0.0), &settings(&[("crowd_activity_floor", 0.4)]), 72.0));
        let people = |points: &[Point]| points.iter().map(|p| p.population).collect::<Vec<_>>();
        assert_eq!(people(&now), people(&tried), "the same births and deaths");
        let (now, tried) = (now.last().unwrap(), tried.last().unwrap());
        assert_eq!((now.activity, tried.activity), (0.0, 0.4));
        assert!(tried.fund > now.fund && tried.hardship < now.hardship);
        assert_eq!(now.stocks, tried.stocks, "a floor adds no ingot");
    }

    #[test]
    fn a_full_depot_takes_no_more_and_loses_nothing() {
        let mut start = factory(1e9);
        assert_eq!(run(&start, &settings(&[]), 24.0).last().unwrap().stocks[0], 100_000);
        start.goods[0].available = 150_000.0;
        assert_eq!(run(&start, &settings(&[]), 24.0).last().unwrap().stocks[0], 150_000);
    }

    #[test]
    fn a_long_forecast_is_thinned_out_and_keeps_its_end() {
        let points = run(&factory(0.0), &settings(&[]), 24.0 * 30.0);
        assert!(points.len() as u64 <= MAX_POINTS + 2, "{}", points.len());
        assert_eq!(points.last().unwrap().hour, 720.0);
    }

    #[test]
    fn it_foresees_what_the_engine_then_does() {
        let (start, s) = (factory(0.0), settings(&[("crowd_activity_floor", 0.4)]));
        let whole = run(&start, &s, 48.0);
        // The first day played, then the second from where it ended.
        let mut later = start.clone();
        for n in 0..24 {
            let mut rng = Rng::for_step(start.seed, start.village.as_u128(), start.first_step + n);
            vital::step(&mut later.cohorts, &s, vital::Factors::default(), start.years_per_step, &mut rng);
            let needs = [Need { available: later.goods[0].available as i64, per_hour: 500.0, price: 12.0 }];
            let (activity, _) = economy::activity(&needs, 1.0, &s);
            economy::step(&mut later.fund, &mut later.purse, &Staff::of(&later.cohorts, &s), activity, 1.0, &s);
            later.goods[0].available = (later.goods[0].available - 500.0).max(0.0);
        }
        later.first_step += 24;
        let rest = run(&later, &s, 24.0);
        assert_eq!((rest.last().unwrap().fund, rest.last().unwrap().population), (whole.last().unwrap().fund, whole.last().unwrap().population));
    }

    #[test]
    fn every_lever_is_a_setting() {
        for key in LEVERS {
            assert!(Settings::is_known(key), "{key}");
        }
    }
}
