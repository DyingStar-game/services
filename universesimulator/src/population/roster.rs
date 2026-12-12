//! The notables of one village and what a demographic step does to them: deaths drawn from the cohorts' deaths,
//! births that may be notables (one notable parent is enough, by setting), estates, and posts. Pure: the tick
//! step loads a roster, runs this, and writes back what changed.
//!
//! Notables are a subset of the cohorts, tracked one by one; their stage comes from their age. The cohorts stay
//! the truth for totals: a notable count above its cohort's is clamped, never the other way round.

use std::collections::HashMap;

use super::posts::{self, Candidate, Filling, Weights};
use super::rng::Rng;
use super::succession::{self, Notable, NotableId};
use super::{vital::Outcome, Settings};

#[derive(Debug, Clone, PartialEq)]
pub struct Person {
    pub id: u128,
    pub born_years: f64,
    pub died_years: Option<f64>,
    pub parents: [Option<u128>; 2],
    pub wealth: i64,
    pub character: f64,
    /// Not yet in the database.
    pub is_new: bool,
    /// Changed this run (wealth, death): to write back.
    pub dirty: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Post {
    pub name: String,
    pub holder: Option<u128>,
    pub vacant_since_years: Option<f64>,
    pub dirty: bool,
}

#[derive(Debug, Default)]
pub struct Roster {
    pub people: Vec<Person>,
    pub posts: Vec<Post>,
    /// Anonymous share of the village fund (everyone who is not a notable).
    pub anonymous_share: i64,
    /// Total that left for the commune (no heir).
    pub to_commune: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Child,
    Adult,
    Elder,
}

fn stage_at(age: f64, s: &Settings) -> Stage {
    if age < s.get("child_years") {
        Stage::Child
    } else if age < s.get("child_years") + s.get("adult_years") {
        Stage::Adult
    } else {
        Stage::Elder
    }
}

impl Roster {
    fn alive(&self) -> impl Iterator<Item = &Person> {
        self.people.iter().filter(|p| p.died_years.is_none())
    }

    #[cfg(test)]
    pub fn alive_count(&self) -> usize {
        self.alive().count()
    }

    #[cfg(test)]
    pub fn shares(&self) -> i64 {
        self.alive().map(|p| p.wealth).sum::<i64>() + self.anonymous_share
    }

    fn in_stage(&self, stage: Stage, now: f64, s: &Settings) -> Vec<usize> {
        self.people.iter().enumerate().filter(|(_, p)| p.died_years.is_none() && stage_at(now - p.born_years, s) == stage).map(|(i, _)| i).collect()
    }

    /// Founders of a village with its first cohorts: `notable_start_share` of its adults, ages spread over the
    /// adult stage, characters drawn.
    pub fn found(adults: i64, now: f64, s: &Settings, rng: &mut Rng) -> Vec<Person> {
        let n = (adults as f64 * s.get("notable_start_share")).round() as i64;
        (0..n)
            .map(|_| Person {
                id: ((rng.next_u64() as u128) << 64) | rng.next_u64() as u128,
                born_years: now - s.get("child_years") - rng.unit() * s.get("adult_years"),
                died_years: None,
                parents: [None, None],
                wealth: 0,
                character: rng.unit(),
                is_new: true,
                dirty: true,
            })
            .collect()
    }

    /// One step: `out` is what the cohorts did (its deaths and births), `adults` their adult count after it.
    pub fn step(&mut self, out: &Outcome, adults: i64, now: f64, s: &Settings, rng: &mut Rng) {
        // Deaths: of the people who died in a stage, a notable one with the notables' share of that stage.
        for (k, stage) in [Stage::Child, Stage::Adult, Stage::Elder].into_iter().enumerate() {
            let pool = self.in_stage(stage, now, s);
            if pool.is_empty() || out.deaths_by_stage[k] == 0 || out.before[k] <= 0 {
                continue;
            }
            let share = (pool.len() as f64 / out.before[k] as f64).min(1.0);
            let mut dying = rng.binomial(out.deaths_by_stage[k], share).min(pool.len() as i64);
            let mut pool = pool;
            while dying > 0 {
                let pick = (rng.unit() * pool.len() as f64) as usize % pool.len();
                let i = pool.swap_remove(pick);
                self.die(i, now);
                dying -= 1;
            }
        }
        // Births: a notable if one of the two parents is (at random among the adults), by setting.
        let notable_adults: Vec<usize> = self.in_stage(Stage::Adult, now, s);
        if out.births > 0 && !notable_adults.is_empty() && adults > 0 {
            let q = (notable_adults.len() as f64 / adults as f64).min(1.0);
            let any_parent = 1.0 - (1.0 - q) * (1.0 - q);
            for _ in 0..out.births {
                if rng.unit() >= any_parent {
                    continue;
                }
                if !succession::newborn_is_notable(1, s.get("notable_inherit_probability"), rng.unit()) {
                    continue;
                }
                let parent = self.people[notable_adults[(rng.unit() * notable_adults.len() as f64) as usize % notable_adults.len()]].id;
                let mutation = s.get("notable_mutation");
                let character = (self.people.iter().find(|p| p.id == parent).map(|p| p.character).unwrap_or(0.5) + mutation * (rng.unit() - 0.5)).clamp(0.0, 1.0);
                self.people.push(Person {
                    id: ((rng.next_u64() as u128) << 64) | rng.next_u64() as u128,
                    born_years: now,
                    died_years: None,
                    parents: [Some(parent), None],
                    wealth: 0,
                    character,
                    is_new: true,
                    dirty: true,
                });
            }
        }
        self.fill_posts(now, s, rng);
    }

    fn die(&mut self, i: usize, now: f64) {
        let dead = self.people[i].clone();
        let all: Vec<Notable> = self
            .alive()
            .map(|p| Notable { id: NotableId(p.id), alive: true, parents: [p.parents[0].map(NotableId), p.parents[1].map(NotableId)], wealth: p.wealth })
            .collect();
        let me = Notable { id: NotableId(dead.id), alive: false, parents: [None, None], wealth: dead.wealth };
        let estate = succession::distribute(&me, &all, 0, 1.0, 0.0);
        let mut wealth: HashMap<NotableId, i64> = HashMap::new();
        for (id, amount) in &estate.to_heirs {
            wealth.insert(*id, *amount);
        }
        self.to_commune += estate.to_commune;
        self.anonymous_share += estate.to_anonymous;
        for (id, amount) in estate.to_heirs {
            if let Some(h) = self.people.iter_mut().find(|p| p.id == id.0) {
                h.wealth += amount;
                h.dirty = true;
            }
        }
        let p = &mut self.people[i];
        p.wealth = 0;
        p.died_years = Some(now);
        p.dirty = true;
        for post in self.posts.iter_mut().filter(|x| x.holder == Some(dead.id)) {
            // A post is not inherited: it goes vacant, the village chooses after the delay.
            post.holder = None;
            post.vacant_since_years = Some(now);
            post.dirty = true;
        }
    }

    fn fill_posts(&mut self, now: f64, s: &Settings, rng: &mut Rng) {
        let w = Weights { character: s.get("post_weight_character"), seniority: s.get("post_weight_seniority"), wealth: s.get("post_weight_wealth") };
        let delay = s.get("post_vacancy_years");
        let candidates: Vec<Candidate> = self
            .alive()
            .map(|p| Candidate { id: p.id, adult: stage_at(now - p.born_years, s) == Stage::Adult, character: p.character, seniority_years: (now - p.born_years - s.get("child_years")).max(0.0), wealth: p.wealth })
            .collect();
        // Who holds a slot of which kind: the same notable does not fill two slots of one trade.
        let mut held: Vec<(String, u128)> = self.posts.iter().filter_map(|p| Some((super::settings::post_base(&p.name).to_string(), p.holder?))).collect();
        for post in self.posts.iter_mut().filter(|x| x.holder.is_none()) {
            let base = super::settings::post_base(&post.name).to_string();
            let candidates: Vec<Candidate> = candidates.iter().filter(|c| !held.contains(&(base.clone(), c.id))).copied().collect();
            let since = *post.vacant_since_years.get_or_insert(now);
            if posts::due(since, now, delay) {
                let key = format!("post_{base}_filling");
                let filling = if Settings::is_known(&key) { Filling::from_setting(s.get(&key)) } else { Filling::Draw };
                let chosen = match filling {
                    Filling::Appointment => posts::appoint(&candidates, w),
                    // An election is not written yet: the village draws until it is.
                    Filling::Draw | Filling::Election => posts::pick(&candidates, w, rng),
                };
                if let Some(id) = chosen {
                    post.holder = Some(id);
                    held.push((base, id));
                    post.vacant_since_years = None;
                }
            }
            post.dirty = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::population::vital::{self, Cohorts, Factors};

    fn settings(extra: &[(&str, f64)]) -> Settings {
        Settings::layered(&[&extra.iter().map(|(k, v)| (k.to_string(), *v)).collect()])
    }

    fn village(seed: u64, s: &Settings, years: u32) -> (Roster, Cohorts) {
        let mut rng = Rng::new(seed);
        let mut c = Cohorts::initial(500, s);
        let mut r = Roster { people: Roster::found(c.adult, 0.0, s, &mut rng), posts: vec![Post { name: "mayor".into(), holder: None, vacant_since_years: None, dirty: false }], ..Default::default() };
        let mut now = 0.0;
        for _ in 0..years * 24 {
            now += 1.0 / 24.0;
            let out = vital::step(&mut c, s, Factors::default(), 1.0 / 24.0, &mut rng);
            r.step(&out, c.adult, now, s, &mut rng);
        }
        (r, c)
    }

    #[test]
    fn founders_are_a_share_of_the_adults() {
        let s = settings(&[("notable_start_share", 0.1)]);
        let f = Roster::found(300, 0.0, &s, &mut Rng::new(1));
        assert_eq!(f.len(), 30);
        assert!(f.iter().all(|p| p.born_years < 0.0 && p.is_new));
    }

    #[test]
    fn same_seed_same_roster() {
        let s = settings(&[("notable_start_share", 0.05)]);
        let (a, _) = village(3, &s, 20);
        let (b, _) = village(3, &s, 20);
        assert_eq!(a.people, b.people);
    }

    #[test]
    fn with_a_parent_enough_the_status_spreads_and_the_setting_stops_it() {
        let spread = settings(&[("notable_start_share", 0.05)]);
        let kept = settings(&[("notable_start_share", 0.05), ("notable_inherit_probability", 0.0)]);
        let (a, ca) = village(5, &spread, 60);
        let (b, cb) = village(5, &kept, 60);
        let share = |r: &Roster, c: &Cohorts| r.alive_count() as f64 / c.total() as f64;
        assert!(share(&a, &ca) > share(&b, &cb), "{} vs {}", share(&a, &ca), share(&b, &cb));
        assert!(share(&b, &cb) < 0.05, "no inheritance: the founders only dwindle");
    }

    #[test]
    fn money_is_moved_never_created_when_notables_die() {
        let s = settings(&[("notable_start_share", 0.1), ("death_rate_adult", 0.2)]);
        let mut rng = Rng::new(2);
        let mut c = Cohorts::initial(300, &s);
        let mut r = Roster { people: Roster::found(c.adult, 0.0, &s, &mut rng), ..Default::default() };
        for p in &mut r.people {
            p.wealth = 100;
        }
        let total = r.shares() + r.to_commune;
        let mut now = 0.0;
        for _ in 0..24 * 20 {
            now += 1.0 / 24.0;
            let out = vital::step(&mut c, &s, Factors::default(), 1.0 / 24.0, &mut rng);
            r.step(&out, c.adult, now, &s, &mut rng);
            assert_eq!(r.shares() + r.to_commune, total, "at {now}");
        }
        assert!(r.people.iter().any(|p| p.died_years.is_some()));
    }

    #[test]
    fn a_post_is_vacant_after_its_holder_dies_then_drawn_again() {
        let s = settings(&[("notable_start_share", 0.1), ("post_vacancy_years", 0.05)]);
        let mut rng = Rng::new(9);
        let mut r = Roster { people: Roster::found(200, 0.0, &s, &mut rng), posts: vec![Post { name: "mayor".into(), holder: None, vacant_since_years: None, dirty: false }], ..Default::default() };
        r.fill_posts(0.0, &s, &mut rng);
        assert_eq!(r.posts[0].holder, None, "vacant until the delay passes");
        r.fill_posts(0.1, &s, &mut rng);
        let first = r.posts[0].holder.expect("filled after the delay");
        let i = r.people.iter().position(|p| p.id == first).unwrap();
        r.die(i, 0.2);
        assert_eq!(r.posts[0].holder, None, "not inherited");
        r.fill_posts(0.3, &s, &mut rng);
        let next = r.posts[0].holder.expect("a new one is chosen");
        assert_ne!(next, first);
    }

    #[test]
    fn a_trade_with_several_slots_never_gives_two_of_them_to_one_notable() {
        let s = settings(&[("post_vacancy_years", 0.0), ("notable_start_share", 0.2)]);
        let mut rng = Rng::new(3);
        let slot = |n: usize| Post { name: super::super::settings::slot_name("storekeeper", n), holder: None, vacant_since_years: Some(0.0), dirty: false };
        let mut r = Roster { people: Roster::found(200, 0.0, &s, &mut rng), posts: (1..=5).map(slot).collect(), ..Default::default() };
        r.fill_posts(0.5, &s, &mut rng);
        let mut holders: Vec<u128> = r.posts.iter().filter_map(|p| p.holder).collect();
        assert_eq!(holders.len(), 5, "five slots, five holders");
        holders.sort();
        holders.dedup();
        assert_eq!(holders.len(), 5, "all different");
    }
}
