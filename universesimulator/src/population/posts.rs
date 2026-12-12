#![allow(dead_code)] // Pure rules, wired to the tick with the notables tables (next step).
//! Posts (mayor, merchant...). A post is not inherited: when its holder dies it stays vacant for a delay, then
//! the village picks a new one by a weighted draw among its adult notables. The weights are settings.

use super::rng::Rng;

#[derive(Debug, Clone, Copy)]
pub struct Candidate {
    pub id: u128,
    pub adult: bool,
    /// Traits scored 0..1 (character), seniority in years, and share of the fund.
    pub character: f64,
    pub seniority_years: f64,
    pub wealth: i64,
}

#[derive(Debug, Clone, Copy)]
pub struct Weights {
    pub character: f64,
    pub seniority: f64,
    pub wealth: f64,
}

impl Default for Weights {
    fn default() -> Self {
        Self { character: 1.0, seniority: 1.0, wealth: 1.0 }
    }
}

/// True once a vacant post may be filled.
pub fn due(vacant_since_years: f64, now_years: f64, delay_years: f64) -> bool {
    now_years - vacant_since_years >= delay_years
}

/// How a vacant post is filled (`post_<name>_filling`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filling {
    /// The village draws among its notables, the score only tilts the chance.
    Draw,
    /// The sovereign power names the best-scored adult notable: no chance.
    Appointment,
    /// A vote of the villagers: not written yet, drawn like `Draw` until it is.
    Election,
}

impl Filling {
    pub fn from_setting(v: f64) -> Self {
        match v.round() as i64 {
            1 => Self::Appointment,
            2 => Self::Election,
            _ => Self::Draw,
        }
    }
}

fn scored(candidates: &[Candidate], w: Weights) -> Vec<(u128, f64)> {
    let max_wealth = candidates.iter().map(|c| c.wealth).max().unwrap_or(0).max(1) as f64;
    let max_seniority = candidates.iter().map(|c| c.seniority_years).fold(0.0, f64::max).max(1e-9);
    candidates
        .iter()
        .filter(|c| c.adult)
        .map(|c| (c.id, w.character * c.character.clamp(0.0, 1.0) + w.seniority * (c.seniority_years / max_seniority) + w.wealth * (c.wealth.max(0) as f64 / max_wealth)))
        .collect()
}

/// The best-scored adult candidate; on a tie, the lowest id (so the choice is the same on every run).
pub fn appoint(candidates: &[Candidate], w: Weights) -> Option<u128> {
    scored(candidates, w).into_iter().max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0))).map(|s| s.0)
}

/// Weighted draw among the adult candidates; `None` if there is none (the post stays vacant).
pub fn pick(candidates: &[Candidate], w: Weights, rng: &mut Rng) -> Option<u128> {
    // A small floor so that every adult notable has a chance, whatever the weights.
    let scored: Vec<(u128, f64)> = scored(candidates, w).into_iter().map(|(id, score)| (id, score.max(0.0) + 0.01)).collect();
    let total: f64 = scored.iter().map(|s| s.1).sum();
    if scored.is_empty() {
        return None;
    }
    let mut pick = rng.unit() * total;
    scored.iter().find(|(_, s)| {
        pick -= s;
        pick < 0.0
    }).or(scored.last()).map(|s| s.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(id: u128, adult: bool, character: f64, wealth: i64) -> Candidate {
        Candidate { id, adult, character, seniority_years: 10.0, wealth }
    }

    #[test]
    fn the_delay_is_respected() {
        assert!(!due(1.0, 1.5, 1.0) && due(1.0, 2.0, 1.0));
    }

    #[test]
    fn nobody_adult_leaves_the_post_vacant() {
        assert_eq!(pick(&[c(1, false, 1.0, 10)], Weights::default(), &mut Rng::new(1)), None);
        assert_eq!(pick(&[], Weights::default(), &mut Rng::new(1)), None);
    }

    #[test]
    fn children_are_never_picked_and_the_draw_is_replayable() {
        let cs = [c(1, false, 1.0, 1000), c(2, true, 0.5, 10), c(3, true, 0.5, 10)];
        for seed in 0..50 {
            let a = pick(&cs, Weights::default(), &mut Rng::new(seed));
            assert!(matches!(a, Some(2) | Some(3)));
            assert_eq!(a, pick(&cs, Weights::default(), &mut Rng::new(seed)));
        }
    }

    #[test]
    fn weights_tilt_the_draw() {
        let cs = [c(1, true, 1.0, 0), c(2, true, 0.0, 0)];
        let w = Weights { character: 10.0, seniority: 0.0, wealth: 0.0 };
        let wins = (0..2000).filter(|s| pick(&cs, w, &mut Rng::new(*s)) == Some(1)).count();
        assert!(wins > 1800, "{wins}");
        let flat = Weights { character: 0.0, seniority: 0.0, wealth: 0.0 };
        let wins = (0..2000).filter(|s| pick(&cs, flat, &mut Rng::new(*s)) == Some(1)).count();
        assert!((800..1200).contains(&wins), "{wins}");
    }

    #[test]
    fn an_appointment_takes_the_best_score_and_is_the_same_every_time() {
        let cs = [c(1, true, 0.2, 10), c(2, true, 0.9, 10), c(3, false, 1.0, 1000), c(4, true, 0.9, 10)];
        for _ in 0..5 {
            assert_eq!(appoint(&cs, Weights { character: 1.0, seniority: 0.0, wealth: 0.0 }), Some(2), "tie: lowest id; a child is never named");
        }
        assert_eq!(appoint(&[c(1, false, 1.0, 1)], Weights::default()), None);
    }

    #[test]
    fn the_filling_comes_from_the_setting() {
        assert_eq!(Filling::from_setting(0.0), Filling::Draw);
        assert_eq!(Filling::from_setting(1.0), Filling::Appointment);
        assert_eq!(Filling::from_setting(2.0), Filling::Election);
    }
}
