//! The `quiet` flag (`NPC_GATEWAY.md` §6.1).
//!
//! A muted NPC keeps living (routine, movement, listening) but must not emit
//! any speech. Time is passed in as epoch seconds so the rules are
//! deterministic and testable without a clock.

use serde::{Deserialize, Serialize};

use super::Role;

/// Longest silence a moderator may order. Admins are unbounded.
pub const MODERATOR_MAX_MUTE_S: u64 = 3600;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mute {
    /// Epoch seconds; `None` = until lifted.
    pub until_s: Option<u64>,
    pub by: String,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MuteError {
    /// A moderator asked for an unbounded silence.
    DurationRequired,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MuteState {
    current: Option<Mute>,
}

impl MuteState {
    /// A silence read back from storage.
    pub fn restored(current: Option<Mute>) -> Self {
        Self { current }
    }

    /// Mute (replacing any previous silence: last order wins). Returns the
    /// effective record, with a moderator's duration capped.
    pub fn quiet(
        &mut self,
        now_s: u64,
        role: Role,
        by: &str,
        reason: Option<&str>,
        duration_s: Option<u64>,
        moderator_cap_s: u64,
    ) -> Result<Mute, MuteError> {
        let until_s = match (role, duration_s) {
            (Role::Moderator, None) => return Err(MuteError::DurationRequired),
            (Role::Moderator, Some(d)) => Some(now_s.saturating_add(d.min(moderator_cap_s))),
            (Role::Admin, d) => d.map(|d| now_s.saturating_add(d)),
        };
        let m = Mute { until_s, by: by.to_string(), reason: reason.map(str::to_string) };
        self.current = Some(m.clone());
        Ok(m)
    }

    /// Lift the silence; returns whether one was active.
    pub fn unquiet(&mut self, now_s: u64) -> bool {
        let was = self.active(now_s).is_some();
        self.current = None;
        was
    }

    /// The silence in force at `now_s`, if any (expired ones read as none).
    pub fn active(&self, now_s: u64) -> Option<&Mute> {
        self.current.as_ref().filter(|m| m.until_s.is_none_or(|u| now_s < u))
    }

    pub fn is_muted(&self, now_s: u64) -> bool {
        self.active(now_s).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moderator_needs_a_duration_and_is_capped() {
        let mut s = MuteState::default();
        assert_eq!(
            s.quiet(100, Role::Moderator, "m", None, None, 600),
            Err(MuteError::DurationRequired)
        );
        let m = s.quiet(100, Role::Moderator, "m", None, Some(99_999), 600).unwrap();
        assert_eq!(m.until_s, Some(700));
    }

    #[test]
    fn admin_may_mute_until_lifted() {
        let mut s = MuteState::default();
        s.quiet(100, Role::Admin, "a", Some("spam"), None, 600).unwrap();
        assert!(s.is_muted(u64::MAX - 1));
        assert!(s.unquiet(5));
        assert!(!s.is_muted(5));
        assert!(!s.unquiet(5));
    }

    #[test]
    fn silence_expires_and_last_order_wins() {
        let mut s = MuteState::default();
        s.quiet(0, Role::Moderator, "m1", None, Some(10), 600).unwrap();
        assert!(s.is_muted(9));
        assert!(!s.is_muted(10));
        s.quiet(0, Role::Moderator, "m2", None, Some(50), 600).unwrap();
        assert_eq!(s.active(20).unwrap().by, "m2");
    }
}
