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

/// Weighted draw among the adult candidates; `None` if there is none (the post stays vacant).
pub fn pick(candidates: &[Candidate], w: Weights, rng: &mut Rng) -> Option<u128> {
    let max_wealth = candidates.iter().map(|c| c.wealth).max().unwrap_or(0).max(1) as f64;
    let max_seniority = candidates.iter().map(|c| c.seniority_years).fold(0.0, f64::max).max(1e-9);
    let scored: Vec<(u128, f64)> = candidates
        .iter()
        .filter(|c| c.adult)
        .map(|c| {
            let score = w.character * c.character.clamp(0.0, 1.0) + w.seniority * (c.seniority_years / max_seniority) + w.wealth * (c.wealth.max(0) as f64 / max_wealth);
            // A small floor so that every adult notable has a chance, whatever the weights.
            (c.id, score.max(0.0) + 0.01)
        })
        .collect();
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
}
