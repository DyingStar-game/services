//! What an NPC feels for each player it has met: a score from -100 (distrust) to +100 (trust),
//! one per pair, kept in the client's store (`client::store`), forgotten with the player (R23).
//!
//! Slow to win, quick to lose: talking alone brings it to [`TALK_CAP`] and no further; going
//! beyond takes a kind gesture or a promise kept. The scores gate what the model may offer
//! (friendship, gifts: `llm_turn`) and tell it how it feels (`feeling`).

use std::collections::HashMap;

use crate::npc::state::NpcState;

const PREFIX: &str = "mind:affinity:";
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

pub fn of(state: &NpcState, who: &str) -> i64 {
    state.get(&format!("{PREFIX}{who}")).and_then(|v| v.as_i64()).unwrap_or(0)
}

/// Adds `delta` (bounded). Returns the new score.
pub fn add(state: &NpcState, who: &str, delta: i64) -> i64 {
    let now = (of(state, who) + delta).clamp(MIN, MAX);
    state.set(format!("{PREFIX}{who}"), serde_json::json!(now));
    now
}

/// One more exchange: it earns nothing past [`TALK_CAP`] (and never lifts a distrust of which it is not the cause).
pub fn talked(state: &NpcState, who: &str) {
    if of(state, who) < TALK_CAP {
        add(state, who, TALK);
    }
}

/// Every score, by player.
pub fn all(state: &NpcState) -> HashMap<String, i64> {
    state
        .snapshot()
        .board
        .into_iter()
        .filter_map(|(k, v)| Some((k.strip_prefix(PREFIX)?.to_string(), v.as_i64()?)))
        .filter(|(_, n)| *n != 0)
        .collect()
}

/// Puts back what was kept from an earlier session.
pub fn restore(state: &NpcState, kept: &HashMap<String, i64>) {
    for (who, n) in kept {
        state.set(format!("{PREFIX}{who}"), serde_json::json!(n.clamp(&MIN, &MAX)));
    }
}

/// What the model is told, or nothing while the NPC has no opinion.
pub fn feeling(score: i64, name: &str) -> Option<String> {
    let how = match score {
        i64::MIN..=-51 => "tu ne lui fais pas confiance du tout",
        -50..=-21 => "tu te méfies de lui",
        -20..=-6 => "tu es sur tes gardes avec lui",
        -5..=14 => return None,
        15..=34 => "tu l'apprécies plutôt",
        35..=69 => "tu l'apprécies beaucoup",
        _ => "tu as toute confiance en lui",
    };
    Some(format!("Ce que tu ressens pour {name} : {how}."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn talking_alone_stops_at_the_cap_and_kindness_goes_further() {
        let st = NpcState::new();
        for _ in 0..50 {
            talked(&st, "a");
        }
        assert_eq!(of(&st, "a"), TALK_CAP);
        add(&st, "a", KIND);
        assert_eq!(of(&st, "a"), TALK_CAP + KIND);
    }

    #[test]
    fn rudeness_costs_more_than_kindness_earns_and_scores_stay_bounded() {
        let st = NpcState::new();
        add(&st, "a", KIND);
        assert!(add(&st, "a", RUDE) < 0);
        assert_eq!(add(&st, "a", -1000), MIN);
        assert_eq!(add(&st, "b", 1000), MAX);
    }

    #[test]
    fn scores_are_kept_per_player_and_come_back() {
        let st = NpcState::new();
        add(&st, "a", 20);
        add(&st, "b", -10);
        let kept = all(&st);
        let again = NpcState::new();
        restore(&again, &kept);
        assert_eq!((of(&again, "a"), of(&again, "b"), of(&again, "c")), (20, -10, 0));
    }

    #[test]
    fn the_model_is_told_how_it_feels_only_when_it_feels_something() {
        assert_eq!(feeling(0, "Alice"), None);
        assert!(feeling(40, "Alice").unwrap().contains("beaucoup"));
        assert!(feeling(-30, "Alice").unwrap().contains("méfies"));
    }
}
