//! Population cost by tier, with no database and no network: how long the pure engine takes to play the
//! steps of a day for a whole world at a given population per village, and what the notables weigh.
//!
//! `cargo test --release population::perf -- --ignored --nocapture`
//!
//! Tiers and sizes come from the environment so a run can be pushed further without touching the code:
//! `POP_TIERS=250,1000,5000,20000,65000` (inhabitants per village), `POP_VILLAGES=118`, `POP_STEPS=24`
//! (one-hour steps), `POP_NOTABLE_SHARE=0.01`.

use std::time::Instant;

use super::{
    rng::Rng,
    roster::{Post, Roster},
    vital::{self, Cohorts, Factors},
    Settings,
};

fn env<T: std::str::FromStr>(name: &str, default: T) -> T {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

struct Row {
    tier: i64,
    inhabitants: i64,
    notables: usize,
    ms_per_step_world: f64,
    ms_worst_step: f64,
    notables_kb: f64,
}

fn run_tier(tier: i64, villages: usize, steps: u64, share: f64) -> Row {
    let s = Settings::layered(&[&[("notable_start_share".to_string(), share), ("post_storekeeper".to_string(), 5.0)].into()]);
    let years_per_step = 1.0 / s.get("hours_per_year"); // one hour of a demographic year
    let mut world: Vec<(Cohorts, Roster, Rng)> = (0..villages)
        .map(|v| {
            let mut rng = Rng::new(v as u64 + 1);
            let cohorts = Cohorts::initial(tier, &s);
            let people = Roster::found(cohorts.adult, 0.0, &s, &mut rng);
            let posts = super::posts::slots(&s).map(|name| Post { name, holder: None, vacant_since_years: Some(0.0), dirty: true }).collect();
            (cohorts, Roster { people, posts, ..Default::default() }, rng)
        })
        .collect();
    let (mut total, mut worst) = (0.0f64, 0.0f64);
    for step in 0..steps {
        let started = Instant::now();
        let now = (step + 1) as f64 * years_per_step;
        for (cohorts, roster, rng) in world.iter_mut() {
            let out = vital::step(cohorts, &s, Factors::default(), years_per_step, rng);
            roster.step(&out, cohorts.adult, now, &s, rng);
        }
        let ms = started.elapsed().as_secs_f64() * 1000.0;
        total += ms;
        worst = worst.max(ms);
    }
    let notables: usize = world.iter().map(|(_, r, _)| r.alive_count()).sum();
    let bytes: usize = world.iter().map(|(_, r, _)| r.people.len() * std::mem::size_of_val(&r.people[..1.min(r.people.len())])).sum();
    Row {
        tier,
        inhabitants: world.iter().map(|(c, _, _)| c.total()).sum(),
        notables,
        ms_per_step_world: total / steps.max(1) as f64,
        ms_worst_step: worst,
        notables_kb: bytes as f64 / 1024.0,
    }
}

#[test]
#[ignore = "a measurement, not a test: run it by hand, in release"]
fn population_tiers() {
    let tiers: Vec<i64> = std::env::var("POP_TIERS")
        .ok()
        .map(|v| v.split(',').filter_map(|t| t.trim().parse().ok()).collect())
        .unwrap_or_else(|| vec![250, 1_000, 5_000, 20_000, 65_000]);
    let (villages, steps, share) = (env("POP_VILLAGES", 118usize), env("POP_STEPS", 24u64), env("POP_NOTABLE_SHARE", 0.01f64));
    println!("\n{villages} villages, {steps} one-hour steps, {:.1} % of the adults are notables", share * 100.0);
    println!("{:>10} {:>12} {:>9} {:>16} {:>16} {:>12}", "per village", "inhabitants", "notables", "ms/step (world)", "worst step (ms)", "roster (kB)");
    for tier in tiers {
        let r = run_tier(tier, villages, steps, share);
        println!("{:>10} {:>12} {:>9} {:>16.2} {:>16.2} {:>12.0}", r.tier, r.inhabitants, r.notables, r.ms_per_step_world, r.ms_worst_step, r.notables_kb);
    }
}
