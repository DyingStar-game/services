//! What each player received from one NPC over the last day: the cap per player and day holds
//! whatever the model is told and whatever the player says.

use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

/// The window over which what a player may receive from one NPC is counted.
pub const PAY_WINDOW: Duration = Duration::from_secs(24 * 3600);

/// Player -> (first gift of their current window, total given in it).
#[derive(Default)]
pub struct PayLedger(Mutex<HashMap<String, (Instant, u64)>>);

impl PayLedger {
    /// What `player` may still receive under `cap` in the current window.
    pub fn left(&self, cap: u64, player: &str) -> u64 {
        let paid = match self.0.lock().unwrap().get(player) {
            Some((since, total)) if since.elapsed() < PAY_WINDOW => *total,
            _ => 0,
        };
        cap.saturating_sub(paid)
    }

    pub fn note(&self, player: &str, amount: u64) {
        let mut map = self.0.lock().unwrap();
        let e = map.entry(player.to_string()).or_insert((Instant::now(), 0));
        if e.0.elapsed() >= PAY_WINDOW {
            *e = (Instant::now(), 0);
        }
        e.1 += amount;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_player_receives_at_most_the_cap_per_window() {
        let l = PayLedger::default();
        assert_eq!(l.left(50, "alice"), 50);
        l.note("alice", 50);
        assert_eq!(l.left(50, "alice"), 0);
        assert_eq!(l.left(50, "bob"), 50, "another player is not concerned");
        assert_eq!(l.left(120, "alice"), 70);
        // A day later the count starts over.
        l.0.lock().unwrap().get_mut("alice").unwrap().0 -= PAY_WINDOW + Duration::from_secs(1);
        assert_eq!(l.left(120, "alice"), 120);
        l.note("alice", 10);
        assert_eq!(l.left(120, "alice"), 110, "a new window starts at the next gift");
    }
}
