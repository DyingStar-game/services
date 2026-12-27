//! What the citizens of a village earn and spend in one step, by status (reflexions 2026-12-27). Pure: per-cohort
//! arithmetic on the one fund of the village, never a wallet per citizen. Off unless `crowd_economy` is 1, and then
//! every amount is 0 until it is set.
//!
//! The money comes from the sovereign power (wages) and goes back to it (lodging, its shops), or leaves the planet (what
//! executives import): nothing here creates any, each step says what moved ([`Moved`]). Coupons are not money: they pay
//! the power's own services and never enter the fund.

use super::{Cohorts, Settings};

const DAY_H: f64 = 24.0;
/// Days of a lease or of a loan's instalment.
const MONTH_DAYS: f64 = 30.0;

/// How many work under each status. Children never do; the elders as `crowd_elder_work_share` says.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Staff {
    pub itinerant: f64,
    pub refugee: f64,
    /// Paid by the hour: at the production, in the services, and the guards.
    pub worker: f64,
    pub foreman: f64,
    pub executive: f64,
}

/// Shares that never add up to more than everybody.
fn shares<const N: usize>(s: &Settings, keys: [&str; N]) -> [f64; N] {
    let raw = keys.map(|k| s.get(k).clamp(0.0, 1.0));
    let over = raw.iter().sum::<f64>().max(1.0);
    raw.map(|v| v / over)
}

impl Staff {
    /// The game's own order (`CrowdStatus`): the posts of the services first, then the statuses among the rest.
    pub fn of(c: &Cohorts, s: &Settings) -> Self {
        let hands = c.adult.max(0) as f64 + c.elder.max(0) as f64 * s.get("crowd_elder_work_share").clamp(0.0, 1.0);
        let [guard, service, executive] = shares(s, ["service_guard_share", "service_worker_share", "service_executive_share"]);
        let [refugee, worker, foreman] = shares(s, ["status_refugee_share", "status_worker_share", "status_foreman_share"]);
        let production = hands * (1.0 - guard - service - executive).max(0.0);
        Self {
            itinerant: production * (1.0 - refugee - worker - foreman).max(0.0),
            refugee: production * refugee,
            worker: production * worker + hands * (guard + service),
            foreman: production * foreman,
            executive: hands * executive,
        }
    }
}

/// What a village's ledger remembers beside its fund. The totals only grow: with them,
/// `fund + spent + imported - wages` never moves (but for the estates, which the roster counts).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Purse {
    pub coupons: i64,
    pub wages: i64,
    pub spent: i64,
    pub imported: i64,
    /// What the power brought for the work nobody supplied, bought off the planet.
    pub convoys: i64,
    pub coupons_issued: i64,
    pub coupons_spent: i64,
    /// Share of its work the village could do at the last step (0..1): what pay by the task follows.
    pub activity: f64,
    /// Share of their lodging that those paid by the task could not pay at the last step (0..1).
    pub hardship: f64,
}

/// What one step moved, in credits (and coupons).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Moved {
    pub wages: i64,
    pub spent: i64,
    pub imported: i64,
    pub coupons_issued: i64,
    pub coupons_spent: i64,
}

/// A good the industry of a village consumes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Need {
    pub available: i64,
    pub per_hour: f64,
    /// Base price, in credits a unit.
    pub price: f64,
}

/// What a village can do over the `hours` to come: the share of its work, that of the least supplied of its goods (one
/// that consumes none works fully, none works less than its `crowd_activity_floor`); and what the power pays for the
/// goods it brings to that end, in credits. Work is never done with goods nobody brought.
pub fn activity(needs: &[Need], hours: f64, s: &Settings) -> (f64, i64) {
    let floor = s.get("crowd_activity_floor").clamp(0.0, 1.0);
    let used: Vec<(&Need, f64)> = needs.iter().map(|n| (n, n.per_hour * hours)).filter(|(_, u)| *u > 0.0).collect();
    let supplied = |n: &Need, used: f64| (n.available.max(0) as f64 / used).min(1.0);
    let activity = used.iter().map(|(n, u)| supplied(n, *u)).fold(1.0, f64::min).max(floor);
    let brought = used.iter().map(|(n, u)| (activity - supplied(n, *u)).max(0.0) * u * n.price.max(0.0)).sum();
    (activity, whole(brought))
}

/// Whole credits; a setting out of range (negative, not a number) moves nothing.
fn whole(amount: f64) -> i64 {
    amount.max(0.0).round() as i64
}

/// One step of `hours` game hours on the village's `fund` (its anonymous share: a notable's wealth is not touched).
/// The fund never goes below zero, and never gains above `crowd_fund_days` days of full wages.
pub fn step(fund: &mut i64, purse: &mut Purse, staff: &Staff, activity: f64, hours: f64, s: &Settings) -> Moved {
    let mut moved = Moved::default();
    let days = hours / DAY_H;
    if !(days > 0.0 && days.is_finite()) {
        return moved;
    }
    let rate = |k: &str| s.get(k).max(0.0);
    let share = |k: &str| s.get(k).clamp(0.0, 1.0);
    let activity = activity.clamp(0.0, 1.0);
    let before = *fund;

    // Earned: by the task (what the work allows), or by the hour, whatever is produced.
    let refugees = staff.refugee * rate("pay_refugee_day");
    let coupon_share = share("pay_refugee_coupon_share");
    let by_task = staff.itinerant * rate("pay_itinerant_day") + refugees * (1.0 - coupon_share);
    let by_hour = (staff.worker * rate("pay_worker_hour") + staff.foreman * rate("pay_foreman_hour")) * rate("work_hours_per_day").min(DAY_H);
    let executives = staff.executive * rate("pay_executive_day");
    moved.wages = whole((by_task * activity + by_hour + executives) * days);
    moved.coupons_issued = whole(refugees * coupon_share * activity * days);
    // What executives have brought from other worlds leaves the planet at once.
    moved.imported = whole(executives * share("executive_import_share") * days).min(moved.wages);
    let mut credits = fund.max(&mut 0).saturating_add(moved.wages - moved.imported);
    let mut coupons = purse.coupons.max(0).saturating_add(moved.coupons_issued);

    // Lodging first. Those paid by the task own nothing and are lent nothing here: their bunk (by the night) and a
    // refugee's lease (by the month, coupons first) come out of the pay of the step, or are not paid. The others' loans
    // come out of the fund.
    let monthly = |k: &str| rate(k) / MONTH_DAYS * days;
    let bunks = whole(staff.itinerant * rate("lodging_itinerant_night") * days);
    let bunks_paid = bunks.min(whole(staff.itinerant * rate("pay_itinerant_day") * activity * days));
    let lease = whole(staff.refugee * monthly("lodging_refugee_month"));
    let in_coupons = lease.min(coupons);
    coupons -= in_coupons;
    let lease_paid = (lease - in_coupons).min(whole(refugees * (1.0 - coupon_share) * activity * days));
    let due = bunks.saturating_add(lease);
    let unpaid = due - bunks_paid - in_coupons - lease_paid;
    purse.hardship = if due > 0 { unpaid as f64 / due as f64 } else { 0.0 };
    let loans = whole((staff.worker + staff.foreman) * monthly("lodging_resident_month"));
    let lodging = bunks_paid.saturating_add(lease_paid).saturating_add(loans).min(credits);
    credits -= lodging;

    // Then the power's shops: a share of what is left, a day.
    let bought = 1.0 - (1.0 - share("crowd_spend_share_day")).powf(days);
    let shop = whole(credits as f64 * bought).min(credits);
    credits -= shop;
    let shop_coupons = whole(coupons as f64 * bought).min(coupons);
    coupons -= shop_coupons;

    // The guard against a fund that only grows. It takes back what this step added, never what was there before.
    let full_day = by_task + by_hour + executives;
    let above = (credits - whole(full_day * rate("crowd_fund_days"))).min(credits - before).max(0);
    credits -= above;

    moved.spent = lodging + shop + above;
    moved.coupons_spent = in_coupons + shop_coupons;
    *fund = credits;
    purse.coupons = coupons;
    purse.activity = activity;
    for (total, amount) in [
        (&mut purse.wages, moved.wages),
        (&mut purse.spent, moved.spent),
        (&mut purse.imported, moved.imported),
        (&mut purse.coupons_issued, moved.coupons_issued),
        (&mut purse.coupons_spent, moved.coupons_spent),
    ] {
        *total = total.saturating_add(amount);
    }
    moved
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::population::{rng::Rng, vital};

    /// The amounts proposed in the design note (reflexions 2026-12-27): nobody has decided them yet.
    const PROPOSED: &[(&str, f64)] = &[
        ("crowd_economy", 1.0),
        ("pay_itinerant_day", 60.0),
        ("pay_refugee_day", 60.0),
        ("pay_refugee_coupon_share", 0.5),
        ("pay_worker_hour", 12.0),
        ("pay_foreman_hour", 18.0),
        ("pay_executive_day", 900.0),
        ("executive_import_share", 0.6),
        ("lodging_itinerant_night", 15.0),
        ("lodging_refugee_month", 600.0),
        ("lodging_resident_month", 1200.0),
        ("crowd_spend_share_day", 0.25),
    ];

    fn with(changes: &[(&str, f64)]) -> Settings {
        let map = PROPOSED.iter().chain(changes).map(|(k, v)| (k.to_string(), *v)).collect();
        Settings::layered(&[&map])
    }

    fn village(population: i64, s: &Settings) -> Staff {
        Staff::of(&Cohorts::initial(population, s), s)
    }

    #[test]
    fn every_amount_is_neutral_by_default() {
        let s = Settings::default();
        assert_eq!(s.get("crowd_economy"), 0.0);
        let (mut fund, mut purse) = (500, Purse::default());
        let moved = step(&mut fund, &mut purse, &village(1000, &s), 1.0, 24.0, &s);
        assert_eq!((moved, fund), (Moved::default(), 500), "switched on without amounts, nothing moves");
    }

    #[test]
    fn the_staff_is_everybody_who_works_and_mostly_itinerant() {
        let s = Settings::default();
        let c = Cohorts { child: 100, adult: 800, elder: 200 };
        let staff = Staff::of(&c, &s);
        let all = staff.itinerant + staff.refugee + staff.worker + staff.foreman + staff.executive;
        assert!((all - 1000.0).abs() < 1e-9, "no child works, every elder does: {all}");
        assert!(staff.itinerant / all > 0.8, "the lore's eight in ten: {staff:?}");
        let crowded = Settings::layered(&[&[("status_refugee_share".to_string(), 0.9), ("status_worker_share".to_string(), 0.9)].into()]);
        let staff = Staff::of(&c, &crowded);
        assert!(staff.itinerant.abs() < 1e-9 && staff.refugee > 0.0, "shares above one are brought back: {staff:?}");
    }

    #[test]
    fn activity_follows_the_least_supplied_input() {
        let s = Settings::default();
        let need = |available, per_hour| Need { available, per_hour, price: 12.0 };
        assert_eq!(activity(&[], 1.0, &s), (1.0, 0));
        assert_eq!(activity(&[need(500, 500.0)], 1.0, &s), (1.0, 0));
        assert_eq!(activity(&[need(250, 500.0)], 1.0, &s), (0.5, 0));
        assert_eq!(activity(&[need(500, 500.0)], 4.0, &s).0, 0.25, "a catch-up of four hours needs four hours of goods");
        assert_eq!(activity(&[need(9_999, 1.0), need(0, 500.0)], 1.0, &s).0, 0.0);
        assert_eq!(activity(&[need(-3, 1.0)], 1.0, &s).0, 0.0);
        let floored = with(&[("crowd_activity_floor", 0.4)]);
        assert_eq!(activity(&[need(0, 500.0)], 1.0, &floored), (0.4, 2_400), "200 units brought at 12");
        assert_eq!(activity(&[need(100, 500.0)], 1.0, &floored), (0.4, 1_200), "players brought half of it");
        assert_eq!(activity(&[need(300, 500.0)], 1.0, &floored), (0.6, 0), "above the floor the power brings nothing");
        assert_eq!(activity(&[need(500, 500.0)], 1.0, &floored), (1.0, 0));
    }

    #[test]
    fn an_idle_site_pays_by_the_hour_only() {
        let s = with(&[]);
        let staff = village(1000, &s);
        let paid = |activity| step(&mut 0, &mut Purse::default(), &staff, activity, 24.0, &s);
        let (full, idle) = (paid(1.0), paid(0.0));
        assert_eq!(idle.coupons_issued, 0);
        let hourly = staff.worker * 120.0 + staff.foreman * 180.0 + staff.executive * 900.0;
        assert_eq!(idle.wages, hourly.round() as i64);
        assert!(full.wages > 2 * idle.wages, "{full:?} {idle:?}");
    }

    #[test]
    fn hardship_is_that_of_those_paid_by_the_task() {
        let s = with(&[]);
        let staff = village(1000, &s);
        let hardship = |activity| {
            let mut purse = Purse::default();
            step(&mut 100_000, &mut purse, &staff, activity, 24.0, &s);
            purse.hardship
        };
        assert_eq!(hardship(1.0), 0.0);
        assert_eq!(hardship(0.5), 0.0, "half a day's quota still pays the bunk");
        assert!((0.3..0.8).contains(&hardship(0.1)), "{}", hardship(0.1));
        assert_eq!(hardship(0.0), 1.0, "whatever the others have aside");
    }

    #[test]
    fn money_is_moved_never_made_even_with_absurd_settings() {
        let mut rng = Rng::new(7);
        let keys: Vec<&str> = PROPOSED.iter().map(|p| p.0).chain(["crowd_fund_days", "work_hours_per_day", "status_refugee_share", "service_guard_share"]).collect();
        for _ in 0..2_000 {
            let map = keys.iter().map(|k| (k.to_string(), (rng.unit() - 0.2) * 10f64.powf(rng.unit() * 6.0 - 2.0))).collect();
            let s = Settings::layered(&[&map]);
            let staff = village((rng.unit() * 5_000.0) as i64, &s);
            let start = (rng.unit() * 10_000.0) as i64;
            let (mut fund, mut purse) = (start, Purse::default());
            for _ in 0..20 {
                step(&mut fund, &mut purse, &staff, rng.unit() * 2.0 - 0.5, rng.unit() * 24.0, &s);
                assert!(fund >= 0 && purse.coupons >= 0 && (0.0..=1.0).contains(&purse.hardship), "{fund} {purse:?}");
                assert_eq!(fund + purse.spent + purse.imported - purse.wages, start);
                assert_eq!(purse.coupons + purse.coupons_spent, purse.coupons_issued);
            }
        }
    }

    #[test]
    fn a_fund_that_spends_nothing_is_still_bounded() {
        let s = with(&[("crowd_spend_share_day", 0.0), ("lodging_itinerant_night", 0.0), ("lodging_resident_month", 0.0), ("crowd_fund_days", 10.0)]);
        let staff = village(1000, &s);
        let full_day = step(&mut 0, &mut Purse::default(), &staff, 1.0, 24.0, &with(&[("crowd_fund_days", 1000.0)])).wages;
        let (mut fund, mut purse) = (0, Purse::default());
        for _ in 0..365 {
            step(&mut fund, &mut purse, &staff, 1.0, 24.0, &s);
        }
        assert!(fund <= 10 * full_day + 10, "{fund} for {full_day} a day");
        let mut rich = 100 * full_day;
        step(&mut rich, &mut Purse::default(), &staff, 1.0, 24.0, &s);
        assert_eq!(rich, 100 * full_day, "what was there before the cap is not taken");
    }

    struct Month {
        first: Purse,
        last: Purse,
        fund_mid: i64,
        fund: i64,
        population: i64,
    }

    /// Hour by hour with the living cohorts, as the tick does it.
    fn play(population: i64, days: u64, s: &Settings, seed: u64, activity: impl Fn(u64) -> f64) -> Month {
        let mut rng = Rng::new(seed);
        let mut c = Cohorts::initial(population, s);
        let (mut fund, mut purse) = (0, Purse::default());
        let mut out = Month { first: purse, last: purse, fund_mid: 0, fund: 0, population };
        for h in 0..days * 24 {
            vital::step(&mut c, s, vital::Factors::default(), 1.0 / 24.0, &mut rng);
            step(&mut fund, &mut purse, &Staff::of(&c, s), activity(h), 1.0, s);
            if h + 1 == days * 12 {
                out.fund_mid = fund;
            }
            if h == 23 {
                out.first = purse;
            }
        }
        Month { last: purse, fund, population: c.total(), ..out }
    }

    /// The figures of the design note: `cargo test a_month_of_the_planet -- --nocapture`.
    #[test]
    fn a_month_of_the_planet_settles() {
        let s = with(&[]);
        // Of `CrowdStatus.POSTS`, the factory's scene lacks the bar, the shop and the mine's administration.
        let factory = with(&[("service_worker_share", 0.03), ("service_executive_share", 0.009)]);
        let print = |name: &str, m: &Month| {
            let p = &m.last;
            println!("{name:<34} wages {:>11} spent {:>11} imported {:>10} fund d15 {:>9} d30 {:>9} coupons {:>8} hardship {:.2} people {}", p.wages, p.spent, p.imported, m.fund_mid, m.fund, p.coupons, p.hardship, m.population);
        };
        for (name, people, s) in [("mine 250", 250, &s), ("factory 1000", 1000, &factory)] {
            let staff = village(people, s);
            println!("{name}: {staff:.1?}");
            print(&format!("{name}, supplied"), &play(people, 30, s, 1, |_| 1.0));
        }
        print("factory 1000, half supplied", &play(1000, 30, &factory, 1, |_| 0.5));
        let idle = play(1000, 30, &factory, 1, |h| if h < 9 { 1.0 } else { 0.0 });
        print("factory 1000, nobody delivers", &idle);
        print("factory 1000, a floor of 0.4", &play(1000, 30, &factory, 1, |_| 0.4));
        let world = |days: u64, supplied: f64| {
            let mut sum = Month { first: Purse::default(), last: Purse::default(), fund_mid: 0, fund: 0, population: 0 };
            for v in 0..118u64 {
                let (people, activity, s) = if v < 71 { (250, 1.0, &s) } else { (1000, supplied, &factory) };
                let m = play(people, days, s, v + 1, |_| activity);
                sum.last.wages += m.last.wages;
                sum.last.spent += m.last.spent;
                sum.last.imported += m.last.imported;
                sum.last.coupons += m.last.coupons;
                sum.first.wages += m.first.wages;
                sum.fund_mid += m.fund_mid;
                sum.fund += m.fund;
                sum.population += m.population;
            }
            sum
        };
        let month = world(30, 1.0);
        print("planet, factories supplied", &month);
        println!("planet, first day's wages {}", month.first.wages);
        print("planet, factories idle", &world(30, 0.0));
        print("planet, floor of 0.4 in factories", &world(30, 0.4));
        let half_year = world(180, 1.0);
        print("planet, 180 days", &half_year);
        // Stable: what is held stops growing within the month and stays there, following the population.
        let per_head = |m: &Month| m.fund as f64 / m.population as f64;
        assert!((per_head(&month) / per_head(&half_year) - 1.0).abs() < 0.10, "{} then {}", per_head(&month), per_head(&half_year));
        assert!((month.fund as f64 / month.fund_mid as f64 - 1.0).abs() < 0.10);
        assert!(month.fund < 10 * month.first.wages);
        assert!(idle.fund >= 0);
    }
}
