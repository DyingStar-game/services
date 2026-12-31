//! Ageing, births and deaths of one place for one step. Whole people only, drawn at random.

use super::rng::Rng;
use super::Settings;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cohorts {
    pub child: i64,
    pub adult: i64,
    pub elder: i64,
}

impl Cohorts {
    pub fn total(&self) -> i64 {
        self.child + self.adult + self.elder
    }

    /// Starting split of a village's `population` (a settled population: shares follow the stage lengths
    /// and the dying elders' short life, so it does not collapse on day one).
    pub fn initial(population: i64, s: &Settings) -> Self {
        let child_years = s.get("child_years");
        let adult_years = s.get("adult_years");
        let elder_years = 1.0 / s.get("death_rate_elder").max(0.01);
        let total_years = child_years + adult_years + elder_years;
        let child = (population as f64 * child_years / total_years).round() as i64;
        let elder = (population as f64 * elder_years / total_years).round() as i64;
        Self { child, adult: (population - child - elder).max(0), elder }
    }
}

/// Factors from the rest of the world; `1.0` = neutral (a resource that does not exist yet is neutral).
#[derive(Debug, Clone, Copy)]
pub struct Factors {
    pub food: f64,
    pub prosperity: f64,
}

impl Default for Factors {
    fn default() -> Self {
        Self { food: 1.0, prosperity: 1.0 }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub births: i64,
    pub deaths: i64,
    /// Deaths by stage (child, adult, elder), and the cohorts' sizes they were drawn from.
    pub deaths_by_stage: [i64; 3],
    pub before: [i64; 3],
    pub arrivals: i64,
    pub departures: i64,
}

/// Probability of at least one event in `years` for a yearly `rate`.
fn probability(rate: f64, years: f64) -> f64 {
    1.0 - (-rate.max(0.0) * years).exp()
}

/// One step of `years` demographic years. Order: deaths, ageing, births (a newborn does not die or age
/// in the step it is born).
pub fn step(c: &mut Cohorts, s: &Settings, f: Factors, years: f64, rng: &mut Rng) -> Outcome {
    let mut out = Outcome::default();
    let famine = (1.0 - f.food).clamp(0.0, 1.0) * s.get("famine_death_rate");
    out.before = [c.child, c.adult, c.elder];
    for (stage, (count, rate)) in [
        (&mut c.child, s.get("death_rate_child")),
        (&mut c.adult, s.get("death_rate_adult")),
        (&mut c.elder, s.get("death_rate_elder")),
    ]
    .into_iter()
    .enumerate()
    {
        let died = rng.binomial(*count, probability(rate + famine, years));
        *count -= died;
        out.deaths += died;
        out.deaths_by_stage[stage] = died;
    }
    let grown = rng.binomial(c.child, probability(1.0 / s.get("child_years").max(0.1), years));
    let aged = rng.binomial(c.adult, probability(1.0 / s.get("adult_years").max(0.1), years));
    c.child -= grown;
    c.adult += grown - aged;
    c.elder += aged;
    let weight = |w: f64, factor: f64| 1.0 + w * (factor - 1.0);
    let birth_rate = s.get("birth_rate") * weight(s.get("birth_food_weight"), f.food).max(0.0) * weight(s.get("birth_prosperity_weight"), f.prosperity).max(0.0);
    let born = rng.poisson(c.adult as f64 * birth_rate * years);
    c.child += born;
    out.births = born;
    // Arrivals and departures from outside the graph (cities are not simulated).
    let left = rng.binomial(c.adult, probability(s.get("external_departure_rate"), years));
    c.adult -= left;
    let came = rng.poisson(s.get("external_arrivals_per_year") * years);
    c.adult += came;
    out.departures = left;
    out.arrivals = came;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initial_split_adds_up() {
        let c = Cohorts::initial(250, &Settings::default());
        assert_eq!(c.total(), 250);
        assert!(c.child > 0 && c.adult > c.child && c.elder > 0);
    }

    #[test]
    fn same_seed_same_history_and_no_negative_count() {
        let s = Settings::default();
        let run = || {
            let (mut c, mut r) = (Cohorts::initial(250, &s), Rng::new(9));
            for _ in 0..24 * 60 {
                step(&mut c, &s, Factors::default(), 1.0 / 24.0, &mut r);
                assert!(c.child >= 0 && c.adult >= 0 && c.elder >= 0);
            }
            c
        };
        assert_eq!(run(), run());
    }

    #[test]
    fn a_village_stays_in_order_of_magnitude_over_a_century() {
        let s = Settings::default();
        let (mut c, mut r) = (Cohorts::initial(1000, &s), Rng::new(1));
        for _ in 0..24 * 100 {
            step(&mut c, &s, Factors::default(), 1.0 / 24.0, &mut r);
        }
        assert!((400..2500).contains(&c.total()), "{c:?}");
    }

    #[test]
    fn famine_kills_only_when_food_is_short_and_the_weight_is_set() {
        let mut s = Settings::layered(&[&[("famine_death_rate".to_string(), 5.0)].into()]);
        let neutral = Factors::default();
        let (mut a, mut b) = (Cohorts::initial(1000, &s), Cohorts::initial(1000, &s));
        let (mut ra, mut rb) = (Rng::new(2), Rng::new(2));
        let (mut da, mut db) = (0, 0);
        for _ in 0..24 * 30 {
            da += step(&mut a, &s, neutral, 1.0 / 24.0, &mut ra).deaths;
            db += step(&mut b, &s, Factors { food: 0.0, prosperity: 1.0 }, 1.0 / 24.0, &mut rb).deaths;
        }
        assert!(db * 2 > da * 3, "famine {db} vs neutral {da}");
        s = Settings::default();
        let mut c = Cohorts::initial(1000, &s);
        let d = step(&mut c, &s, Factors { food: 0.0, prosperity: 1.0 }, 1.0, &mut Rng::new(2)).deaths;
        let mut c2 = Cohorts::initial(1000, &s);
        assert_eq!(d, step(&mut c2, &s, Factors::default(), 1.0, &mut Rng::new(2)).deaths);
    }

    #[test]
    fn external_arrivals_feed_a_village_that_does_not_renew() {
        let s = Settings::layered(&[&[("birth_rate".to_string(), 0.0), ("external_arrivals_per_year".to_string(), 100.0)].into()]);
        let (mut c, mut r) = (Cohorts::initial(100, &s), Rng::new(5));
        let came: i64 = (0..24 * 20).map(|_| step(&mut c, &s, Factors::default(), 1.0 / 24.0, &mut r).arrivals).sum();
        assert!(came > 1000, "{came}");
    }
}
