//! The NPC's timetable. When to do what is the NPC's own business, decided
//! here; the gateway only says what time it is.

use std::{
    collections::{HashMap, HashSet},
    time::Instant,
};

use serde::{Deserialize, Serialize};

use crate::{
    clock::PlanetTime,
    gateway::control::GameClock,
    schedule::{validate_pattern, Activity, Schedule},
};

const PATTERN: &str = "npc";
const ACTIVITIES: [&str; 5] = ["work", "transmission", "meal", "mandatory", "off"];
/// Going somewhere and staying: only makes sense at given hours.
pub const PLACE_ACTIONS: [&str; 4] = ["go_home", "going_to_work", "go_to_meal", "mandatory_activity"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Timetable {
    /// One line per day of the rota, one letter per planetary hour, as in
    /// `config/schedules.yaml`: `T` `t` work, `r` meal, `a` duties, `.` `l` off.
    pub days: Vec<String>,
    /// What may be done in each activity; those left out take the defaults.
    #[serde(default)]
    pub actions: HashMap<String, Vec<String>>,
    /// What may be done at any hour.
    #[serde(default = "always")]
    pub always: Vec<String>,
    /// Leave the game once home and off, until the next hour on.
    #[serde(default = "yes")]
    pub leave_when_off: bool,
}

fn always() -> Vec<String> {
    ["llm_turn", "detect_player_and_greet", "follow_player"].map(String::from).to_vec()
}

fn yes() -> bool {
    true
}

impl Timetable {
    pub fn validate(&self, profile: &[String]) -> Result<(), String> {
        validate_pattern(PATTERN, &self.days)?;
        if let Some(k) = self.actions.keys().find(|k| !ACTIVITIES.contains(&k.as_str())) {
            return Err(format!("schedule.actions: unknown activity '{k}' (one of: {})", ACTIVITIES.join(", ")));
        }
        if let Some(a) = self.actions.values().flatten().find(|a| !profile.contains(a)) {
            return Err(format!("schedule.actions names '{a}', absent from action_profile"));
        }
        Ok(())
    }

    fn schedule(&self, profile: &[String]) -> Schedule {
        let free: Vec<String> = profile.iter().filter(|a| !PLACE_ACTIONS.contains(&a.as_str())).cloned().collect();
        // With a work place, work hours are spent there: the free actions would
        // walk it off.
        let work = if profile.iter().any(|a| a == "going_to_work") { vec!["going_to_work".into()] } else { free };
        let mut actions: HashMap<String, Vec<String>> = HashMap::from([
            ("work".into(), work.clone()),
            ("transmission".into(), work),
            ("meal".into(), vec!["go_to_meal".into()]),
            ("mandatory".into(), vec!["mandatory_activity".into()]),
            ("off".into(), vec!["go_home".into()]),
        ]);
        actions.extend(self.actions.clone());
        actions.insert("always".into(), self.always.clone());
        Schedule::from_parts([(PATTERN.to_string(), self.days.clone())], actions)
    }
}

/// Planetary time, carried on between two words from the gateway.
#[derive(Debug, Clone, Copy)]
pub struct Clock {
    at: Instant,
    told: GameClock,
}

impl Clock {
    pub fn new(told: GameClock) -> Self {
        Self { at: Instant::now(), told }
    }

    /// Planetary seconds per real second.
    pub fn rate(&self) -> f64 {
        self.told.rate
    }

    /// Hours in a planetary day.
    pub fn rotation_h(&self) -> f64 {
        if self.told.rotation_h > 0.0 {
            self.told.rotation_h
        } else {
            25.0
        }
    }

    pub fn now(&self) -> PlanetTime {
        self.after(self.at.elapsed().as_secs_f64())
    }

    fn after(&self, real_s: f64) -> PlanetTime {
        let c = &self.told;
        let rotation = if c.rotation_h > 0.0 { c.rotation_h } else { 25.0 };
        let hours = c.hour + real_s * c.rate / 3600.0;
        let days = (hours / rotation).floor();
        let hour_f = hours - days * rotation;
        let day = (i64::from(c.day) + days as i64).rem_euclid(i64::from(c.rota_days.max(1))) as u32;
        PlanetTime { day, hour: hour_f.floor() as u32, hour_f }
    }
}

pub struct Routine {
    schedule: Schedule,
    leave_when_off: bool,
}

impl Routine {
    pub fn new(t: &Timetable, profile: &[String]) -> Self {
        Self { schedule: t.schedule(profile), leave_when_off: t.leave_when_off }
    }

    pub fn allowed(&self, t: PlanetTime) -> Option<HashSet<String>> {
        self.schedule.allowed_actions_at(PATTERN, t)
    }

    pub fn activity(&self, t: PlanetTime) -> Option<Activity> {
        self.schedule.activity_at(PATTERN, t)
    }

    /// Nothing to do in game now, once home.
    pub fn may_leave(&self, t: PlanetTime) -> bool {
        self.leave_when_off && self.activity(t) == Some(Activity::Off)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(day: u32, hour: f64, rate: f64) -> GameClock {
        GameClock { day, hour, rotation_h: 25.0, rota_days: 5, rate }
    }

    #[test]
    fn time_goes_on_between_two_words_from_the_gateway() {
        let t = Clock::new(told(4, 24.5, 1.0)).after(3600.0);
        assert_eq!((t.day, t.hour), (0, 0), "past midnight of the last day");
        let t = Clock::new(told(1, 3.0, 10.0)).after(3600.0);
        assert_eq!((t.day, t.hour), (1, 13));
        assert_eq!(Clock::new(told(1, 3.0, 0.0)).after(99_999.0).hour, 3, "frozen");
    }

    #[test]
    fn hours_decide_what_may_be_done() {
        let profile: Vec<String> = ["llm_turn", "take_a_walk", "go_home", "go_to_meal"].map(String::from).to_vec();
        let t: Timetable = serde_yaml::from_str("days: ['.TTr.']").unwrap();
        t.validate(&profile).unwrap();
        let r = Routine::new(&t, &profile);
        let at = |hour| PlanetTime { day: 0, hour, hour_f: f64::from(hour) };
        let may = |hour, a: &str| r.allowed(at(hour)).unwrap().contains(a);
        assert!(may(1, "take_a_walk") && !may(1, "go_home") && !may(1, "go_to_meal"));
        assert!(may(3, "go_to_meal") && !may(3, "take_a_walk"));
        assert!(may(4, "go_home") && may(4, "llm_turn"));
        assert!(r.may_leave(at(0)) && !r.may_leave(at(1)));
        let worker: Vec<String> = ["llm_turn", "take_a_walk", "going_to_work"].map(String::from).to_vec();
        let r = Routine::new(&t, &worker);
        assert!(
            r.allowed(at(1)).unwrap().contains("going_to_work") && !r.allowed(at(1)).unwrap().contains("take_a_walk")
        );
        assert!(r.allowed(at(1)).unwrap().contains("llm_turn"), "always");
        let stay: Timetable = serde_yaml::from_str("days: ['.T']\nleave_when_off: false").unwrap();
        assert!(!Routine::new(&stay, &profile).may_leave(at(0)));
    }

    #[test]
    fn a_bad_timetable_is_refused() {
        let profile = vec!["go_home".to_string()];
        for bad in [
            "days: []",
            "days: ['TX']",
            "days: ['TT', 'T']",
            "days: ['T']\nactions: {nap: []}",
            "days: ['T']\nactions: {work: [fly]}",
        ] {
            let t: Timetable = serde_yaml::from_str(bad).unwrap();
            assert!(t.validate(&profile).is_err(), "{bad}");
        }
    }
}
