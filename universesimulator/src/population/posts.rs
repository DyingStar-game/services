//! Posts (mayor, merchant, a trade...). A post is not inherited: when its holder dies it stays vacant for a delay,
//! then it is filled among the village's adult notables, by a draw or by the sovereign power's appointment
//! (`post_<kind>_filling`), or by hand. A kind may have several posts (`post_<kind>` = how many), one holder each.

use super::{rng::Rng, Settings};

/// The kinds of post a village may have (a trade is a post). A trade the game really has (the storekeeper of a
/// depot) goes here, with its two settings `post_<kind>` and `post_<kind>_filling`.
pub const KINDS: &[&str] = &["mayor", "merchant", "storekeeper"];

/// Most posts of one kind in a village.
pub const MAX_SLOTS: usize = 50;

/// The kind of a post, without its slot number: `storekeeper_3` -> `storekeeper`. A kind with several posts
/// (`post_storekeeper` = 5) has `storekeeper`, `storekeeper_2`, ... `storekeeper_5`.
pub fn kind_of(name: &str) -> &str {
    match name.rsplit_once('_') {
        Some((kind, n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => kind,
        _ => name,
    }
}

/// Name of the `slot`-th post (from 1) of a kind.
pub fn slot_name(kind: &str, slot: usize) -> String {
    if slot <= 1 { kind.to_string() } else { format!("{kind}_{slot}") }
}

/// A post name a village may have: a known kind, and a slot written the one way (`storekeeper`, `storekeeper_2`).
pub fn is_post(name: &str) -> bool {
    let kind = kind_of(name);
    let slot = name.strip_prefix(kind).and_then(|r| r.strip_prefix('_')).map_or(Some(1), |n| n.parse().ok());
    KINDS.contains(&kind) && slot.is_some_and(|n| (1..=MAX_SLOTS).contains(&n) && slot_name(kind, n) == name)
}

/// The posts a village with these settings has.
pub fn slots(s: &Settings) -> impl Iterator<Item = String> + '_ {
    KINDS.iter().flat_map(move |&kind| {
        let count = (s.get(&format!("post_{kind}")).round().max(0.0) as usize).min(MAX_SLOTS);
        (1..=count).map(move |slot| slot_name(kind, slot))
    })
}

/// How a post of this name is filled.
pub fn filling(s: &Settings, post: &str) -> Filling {
    let key = format!("post_{}_filling", kind_of(post));
    if Settings::is_known(&key) { Filling::from_setting(s.get(&key)) } else { Filling::Draw }
}

pub fn weights(s: &Settings) -> Weights {
    Weights { character: s.get("post_weight_character"), seniority: s.get("post_weight_seniority"), wealth: s.get("post_weight_wealth") }
}

/// The holder a filling gives, among the candidates.
pub fn choose(how: Filling, candidates: &[Candidate], w: Weights, rng: &mut Rng) -> Option<u128> {
    match how {
        Filling::Appointment => appoint(candidates, w),
        // An election is not written yet: the village draws until it is.
        Filling::Draw | Filling::Election => pick(candidates, w, rng),
    }
}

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

    #[test]
    fn slots_are_named_and_read_back() {
        assert_eq!(slot_name("storekeeper", 1), "storekeeper");
        assert_eq!(slot_name("storekeeper", 3), "storekeeper_3");
        assert_eq!(kind_of("storekeeper_3"), "storekeeper");
        assert_eq!(kind_of("storekeeper"), "storekeeper");
        assert_eq!(kind_of("a_b"), "a_b");
        for ok in ["mayor", "storekeeper", "storekeeper_2", "storekeeper_50"] {
            assert!(is_post(ok), "{ok}");
        }
        for bad in ["pirate", "storekeeper_1", "storekeeper_0", "storekeeper_x", "storekeeper_02", "storekeeper_51", "mayor_999x"] {
            assert!(!is_post(bad), "{bad}");
        }
    }

    #[test]
    fn every_kind_has_its_count_and_its_filling_setting() {
        for k in KINDS {
            assert!(Settings::is_known(&format!("post_{k}")) && Settings::is_known(&format!("post_{k}_filling")), "{k}");
        }
        let s = Settings::layered(&[&[("post_storekeeper".to_string(), 3.0)].into()]);
        assert_eq!(slots(&s).collect::<Vec<_>>(), ["mayor", "merchant", "storekeeper", "storekeeper_2", "storekeeper_3"]);
        assert_eq!(filling(&s, "mayor"), Filling::Appointment);
        assert_eq!(filling(&s, "storekeeper_2"), Filling::Draw);
    }
}
