//! What an NPC feels for each player it has met: a score from -100 (distrust) to +100 (trust),
//! one per pair, kept in the client's store (`client::store`), forgotten with the player (R23).
//!
//! Slow to win, quick to lose, and paced by **time** so that one long chat buys nothing:
//! - talking alone brings it to [`TALK_CAP`] and no further; beyond takes a kind gesture or a promise kept;
//! - a player can gain at most [`DAY_CAP`] points in any **sliding 24 hours** with one NPC;
//! - it stops at the threshold of each tier ([`TIERS`]) until 24 hours have passed since the last tier was
//!   crossed: at most one tier a day, whatever is said. Losses are never slowed.
//!
//! The scores gate what the model may offer (friendship, gifts: `llm_turn`) and tell it how it feels.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::{clock::unix_s, npc::state::NpcState};

const PREFIX: &str = "mind:affinity:";
/// Most a player can earn with one NPC in any 24 hours.
pub const DAY_CAP: i64 = 10;
/// Tiers: each is crossed on a day of its own.
pub const TIERS: [i64; 4] = [20, 40, 60, 80];
const DAY_S: u64 = 86_400;
pub const MIN: i64 = -100;
pub const MAX: i64 = 100;
/// Talking, with no kindness, never brings the score beyond this.
pub const TALK_CAP: i64 = 15;
/// One more exchange.
pub const TALK: i64 = 1;
/// A sincere kind word (compliment, apology, warm thanks).
pub const KIND: i64 = 4;
/// An insult, a threat, a mockery: it costs more than kindness earns.
pub const RUDE: i64 = -8;
/// A promise kept to this player.
pub const PROMISE_KEPT: i64 = 10;

/// What is kept per player.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub score: i64,
    /// Gains of the last 24 hours, as `[unix seconds, points]` (at most [`DAY_CAP`] points, so few entries).
    #[serde(default)]
    pub gains: Vec<[i64; 2]>,
    /// Exchanges with this player, ever (a friendship needs enough of them).
    #[serde(default)]
    pub talks: u64,
    /// Unix seconds when a tier was last crossed.
    #[serde(default)]
    pub tier_at: u64,
    /// Its first impression (`prior`) is made.
    #[serde(default)]
    pub primed: bool,
}

impl Entry {
    /// What was earned in the 24 hours up to `now`.
    pub fn gained_at(&self, now: u64) -> i64 {
        self.gains.iter().filter(|[at, _]| now.saturating_sub(*at as u64) < DAY_S).map(|[_, n]| n).sum()
    }

    fn gained(&self) -> i64 {
        self.gains.iter().map(|[_, n]| n).sum()
    }
}

fn entry(state: &NpcState, who: &str) -> Entry {
    state.get(&format!("{PREFIX}{who}")).and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
}

fn put(state: &NpcState, who: &str, e: &Entry) {
    if let Ok(v) = serde_json::to_value(e) {
        state.set(format!("{PREFIX}{who}"), v);
    }
}

pub fn of(state: &NpcState, who: &str) -> i64 {
    entry(state, who).score
}

/// Adds `delta`. Gains are paced (see the module); losses are not. Returns the new score.
pub fn add(state: &NpcState, who: &str, delta: i64) -> i64 {
    add_at(state, who, delta, unix_s())
}

pub fn add_at(state: &NpcState, who: &str, delta: i64, now: u64) -> i64 {
    let mut e = entry(state, who);
    if delta <= 0 {
        e.score = (e.score + delta).clamp(MIN, MAX);
    } else {
        e.gains.retain(|[at, _]| now.saturating_sub(*at as u64) < DAY_S);
        let allowed = delta.min(DAY_CAP - e.gained()).max(0);
        let mut next = (e.score + allowed).min(MAX);
        // A tier is crossed only a day after the previous one.
        if let Some(t) = TIERS.iter().copied().find(|t| e.score < *t && next >= *t) {
            if now.saturating_sub(e.tier_at) < DAY_S {
                next = t - 1;
            } else {
                e.tier_at = now;
            }
        }
        if next > e.score {
            e.gains.push([now as i64, next - e.score]);
        }
        e.score = next;
    }
    put(state, who, &e);
    e.score
}

/// A first impression from what the game says of a stranger (`reputation` of Social, and the sum of their
/// `standing`): a bad name makes the NPC wary, a good one barely warms it (at most +[`PRIOR_MAX`], below every tier).
pub fn prior(reputation: i64, standing_total: i64) -> i64 {
    let rep = if reputation < 0 { reputation.max(PRIOR_MIN) } else { (reputation / 10).min(5) };
    let standing = if standing_total >= 100 { 5 } else { 0 };
    (rep + standing).clamp(PRIOR_MIN, PRIOR_MAX)
}

pub const PRIOR_MIN: i64 = -30;
pub const PRIOR_MAX: i64 = 10;

/// Whether the NPC still has to form its first impression of `who`.
pub fn unprimed(state: &NpcState, who: &str) -> bool {
    !entry(state, who).primed
}

/// Makes the first impression, once. Not counted in the day's gain.
pub fn prime(state: &NpcState, who: &str, score: i64) {
    let mut e = entry(state, who);
    if e.primed {
        return;
    }
    e.primed = true;
    e.score = (e.score + score).clamp(MIN, MAX);
    put(state, who, &e);
}

/// One more exchange: counted, and it earns nothing past [`TALK_CAP`].
pub fn talked(state: &NpcState, who: &str) {
    let mut e = entry(state, who);
    e.talks += 1;
    put(state, who, &e);
    if e.score < TALK_CAP {
        add(state, who, TALK);
    }
}

/// Exchanges so far with `who`.
pub fn talks(state: &NpcState, who: &str) -> u64 {
    entry(state, who).talks
}

/// Every entry, by player.
pub fn all(state: &NpcState) -> HashMap<String, Entry> {
    state
        .snapshot()
        .board
        .into_iter()
        .filter_map(|(k, v)| Some((k.strip_prefix(PREFIX)?.to_string(), serde_json::from_value::<Entry>(v).ok()?)))
        .filter(|(_, e)| *e != Entry::default())
        .collect()
}

/// Puts back what was kept from an earlier session.
pub fn restore(state: &NpcState, kept: &HashMap<String, Entry>) {
    for (who, e) in kept {
        put(state, who, &Entry { score: e.score.clamp(MIN, MAX), ..e.clone() });
    }
}

/// How a score is felt, by band, lowest first: the highest score of the band, its id (the studio words it,
/// `npc.feel.<id>`), and what the model is told (none: no opinion yet).
pub const FEELINGS: [(i64, &str, Option<&str>); 7] = [
    (-51, "distrust", Some("tu ne lui fais pas confiance du tout")),
    (-21, "wary", Some("tu te méfies de lui")),
    (-6, "guarded", Some("tu es sur tes gardes avec lui")),
    (14, "neutral", None),
    (34, "fond", Some("tu l'apprécies plutôt")),
    (69, "close", Some("tu l'apprécies beaucoup")),
    (MAX, "trust", Some("tu as toute confiance en lui")),
];

/// The band of [`FEELINGS`] a score falls in.
pub fn band(score: i64) -> &'static (i64, &'static str, Option<&'static str>) {
    FEELINGS.iter().find(|(top, ..)| score <= *top).unwrap_or(&FEELINGS[FEELINGS.len() - 1])
}

/// What the model is told, or nothing while the NPC has no opinion.
pub fn feeling(score: i64, name: &str) -> Option<String> {
    band(score).2.map(|how| format!("Ce que tu ressens pour {name} : {how}."))
}

#[cfg(test)]
mod tests {
    use super::*;

    const D: u64 = DAY_S;

    #[test]
    fn talking_alone_goes_no_further_than_the_daily_cap() {
        let st = NpcState::new();
        for _ in 0..50 {
            talked(&st, "a");
        }
        assert_eq!(of(&st, "a"), DAY_CAP.min(TALK_CAP));
        assert_eq!(talks(&st, "a"), 50, "every exchange is counted, earning or not");
    }

    #[test]
    fn the_cap_slides_with_the_clock_not_with_the_calendar() {
        let st = NpcState::new();
        // 23:00 on a day: the cap is reached.
        let evening = 5 * D + 23 * 3600;
        for _ in 0..30 {
            add_at(&st, "a", KIND, evening);
        }
        assert_eq!(of(&st, "a"), DAY_CAP);
        // After midnight, only two hours later: nothing more (a calendar day would have reset).
        add_at(&st, "a", KIND, 6 * D + 3600);
        assert_eq!(of(&st, "a"), DAY_CAP);
        // 24 hours after the gains: it goes on.
        add_at(&st, "a", KIND, evening + D);
        assert_eq!(of(&st, "a"), DAY_CAP + KIND);
    }

    #[test]
    fn a_gain_spread_over_the_day_still_counts_against_the_cap() {
        let st = NpcState::new();
        for h in 0..24u64 {
            add_at(&st, "a", 3, 7 * D + h * 3600);
        }
        // 3 points an hour for 24 hours: never more than 10 in any 24 hours, so 10 + what slid out.
        let e = entry(&st, "a");
        assert!(e.gained_at(7 * D + 23 * 3600) <= DAY_CAP);
        assert!(e.score <= DAY_CAP + 3 * 12, "{}", e.score);
    }

    #[test]
    fn a_tier_is_crossed_once_a_day_at_most() {
        let st = NpcState::new();
        let mut seen = Vec::new();
        for day in 0..12u64 {
            for _ in 0..5 {
                add_at(&st, "a", PROMISE_KEPT, (100 + day) * D);
            }
            seen.push(of(&st, "a"));
        }
        assert_eq!(&seen[..3], &[10, 20, 30]);
        assert!(seen.windows(2).all(|w| w[1] - w[0] <= DAY_CAP));
        for w in seen.windows(2) {
            let crossed = TIERS.iter().filter(|t| w[0] < **t && w[1] >= **t).count();
            assert!(crossed <= 1, "{seen:?}");
        }
    }

    #[test]
    fn a_tier_blocks_until_a_day_has_passed_since_the_last_one() {
        let st = NpcState::new();
        put(&st, "a", &Entry { score: 19, ..Default::default() });
        add_at(&st, "a", 10, 50 * D); // crosses 20
        assert_eq!(of(&st, "a"), 29);
        put(&st, "a", &Entry { score: 39, tier_at: 50 * D, ..Default::default() });
        add_at(&st, "a", 5, 50 * D + 3600); // 40 would be a second tier within the day
        assert_eq!(of(&st, "a"), 39);
        add_at(&st, "a", 5, 51 * D + 10); // a day later
        assert_eq!(of(&st, "a"), 44);
    }

    #[test]
    fn rudeness_is_never_slowed_and_scores_stay_bounded() {
        let st = NpcState::new();
        add_at(&st, "a", KIND, 5 * D);
        assert!(add_at(&st, "a", RUDE, 5 * D) < 0);
        assert!(add_at(&st, "a", RUDE, 5 * D) < add_at(&st, "a", 0, 5 * D) + 1);
        assert_eq!(add(&st, "a", -1000), MIN);
    }

    #[test]
    fn entries_are_kept_per_player_and_come_back() {
        let st = NpcState::new();
        add_at(&st, "a", 8, 7 * D);
        add(&st, "b", -10);
        let kept = all(&st);
        let again = NpcState::new();
        restore(&again, &kept);
        assert_eq!((of(&again, "a"), of(&again, "b"), of(&again, "c")), (8, -10, 0));
        assert_eq!(entry(&again, "a").gained_at(7 * D), 8, "the window's tally comes back too");
    }

    #[test]
    fn a_first_impression_leans_on_the_name_and_never_buys_a_tier() {
        assert_eq!(prior(-100, 0), PRIOR_MIN);
        assert!(prior(-5, 0) < 0);
        assert!(prior(5000, 100_000) <= PRIOR_MAX && prior(5000, 100_000) < TIERS[0]);
        assert_eq!(prior(0, 0), 0);
        let st = NpcState::new();
        assert!(unprimed(&st, "a"));
        prime(&st, "a", -12);
        prime(&st, "a", 40); // once only
        assert_eq!(of(&st, "a"), -12);
        assert!(!unprimed(&st, "a"));
        assert!(all(&st).contains_key("a"));
    }

    #[test]
    fn the_bands_cover_every_score_in_order() {
        assert!(FEELINGS.windows(2).all(|w| w[0].0 < w[1].0));
        assert_eq!(band(MIN).1, "distrust");
        assert_eq!(band(-51).1, "distrust");
        assert_eq!(band(-50).1, "wary");
        assert_eq!(band(0).1, "neutral");
        assert_eq!(band(MAX).1, "trust");
    }

    #[test]
    fn the_model_is_told_how_it_feels_only_when_it_feels_something() {
        assert_eq!(feeling(0, "Alice"), None);
        assert!(feeling(40, "Alice").unwrap().contains("beaucoup"));
        assert!(feeling(-30, "Alice").unwrap().contains("méfies"));
    }
}
