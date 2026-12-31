//! The demographic clock: distinct from `SIM_TIME_SCALE`, hourly steps, capped catch-up
//! (1 year = 1 day => the longest catch-up, 24 steps, is one year).

use time::{Duration, OffsetDateTime};

use super::Settings;

/// What to run now: the number of steps to replay and the new `last_step_at`.
#[derive(Debug, PartialEq)]
pub struct Plan {
    pub steps: u64,
    pub new_last_step_at: OffsetDateTime,
    /// Demographic years in one step.
    pub years_per_step: f64,
}

pub fn plan(last_step_at: Option<OffsetDateTime>, now: OffsetDateTime, s: &Settings) -> Plan {
    let step_h = s.get("step_hours").max(1.0 / 3600.0);
    let years_per_step = step_h / s.get("hours_per_year").max(step_h);
    let Some(last) = last_step_at else {
        // First run: starts the clock, no catch-up.
        return Plan { steps: 0, new_last_step_at: now, years_per_step };
    };
    let elapsed_h = ((now - last).as_seconds_f64() / 3600.0).max(0.0);
    let due = (elapsed_h / step_h).floor() as u64;
    let steps = due.min(s.get("max_catchup_steps").max(0.0) as u64);
    // When the service was down longer than the cap, the rest is dropped, not replayed later.
    let new_last = if due > steps { now } else { last + Duration::seconds_f64(steps as f64 * step_h * 3600.0) };
    Plan { steps, new_last_step_at: new_last, years_per_step }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(h: i64) -> OffsetDateTime {
        OffsetDateTime::UNIX_EPOCH + Duration::hours(h)
    }

    #[test]
    fn first_run_only_starts_the_clock() {
        let p = plan(None, t(5), &Settings::default());
        assert_eq!((p.steps, p.new_last_step_at), (0, t(5)));
        assert!((p.years_per_step - 1.0 / 24.0).abs() < 1e-12);
    }

    #[test]
    fn whole_steps_only_and_remainder_kept() {
        let now = t(3) + Duration::minutes(40);
        let p = plan(Some(t(0)), now, &Settings::default());
        assert_eq!(p.steps, 3);
        assert_eq!(p.new_last_step_at, t(3));
    }

    #[test]
    fn catch_up_is_capped_and_the_rest_dropped() {
        let p = plan(Some(t(0)), t(24 * 10), &Settings::default());
        assert_eq!(p.steps, 24);
        assert_eq!(p.new_last_step_at, t(24 * 10));
    }

    #[test]
    fn nothing_due_nothing_moves() {
        let p = plan(Some(t(0)), t(0) + Duration::minutes(30), &Settings::default());
        assert_eq!((p.steps, p.new_last_step_at), (0, t(0)));
    }
}
