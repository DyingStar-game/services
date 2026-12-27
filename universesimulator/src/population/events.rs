//! What happens in a village now and then: an officer's visit, a convoy of refugees. Drawn from the village's seed and
//! the clock alone: nothing is stored, and every machine that asks gets the same answer.

use super::{rng::Rng, Settings};

/// What a village lives through at some moment.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Events {
    /// An officer of the power's police is there with their patrols, or is about to come: from and to, in hours since
    /// the epoch. Told [`AHEAD_H`] before, so that every machine changes the village's day at the same moment.
    pub inspection: Option<(f64, f64)>,
    /// How recent the last convoy of refugees is: 1 when it arrives, 0 once its people are of the village.
    pub convoy: f64,
}

/// How long before it (hours) an inspection is told.
pub const AHEAD_H: f64 = 2.0;

/// When the last event of this kind began, `ahead_h` hours from now at the latest. There is one in each window of `every_h`
/// hours, at a moment of its own.
fn last(seed: i64, village: u128, salt: u128, now_h: f64, every_h: f64, ahead_h: f64) -> Option<f64> {
    if every_h <= 0.0 {
        return None;
    }
    let window = ((now_h + ahead_h) / every_h).floor();
    [window, window - 1.0]
        .into_iter()
        .filter(|w| *w >= 0.0)
        .map(|w| (w + Rng::for_step(seed, village ^ salt, w as u64).unit()) * every_h)
        .find(|from| *from <= now_h + ahead_h)
}

/// `now_h`: hours since the epoch.
pub fn at(seed: i64, village: u128, now_h: f64, s: &Settings) -> Events {
    let inspection = last(seed, village, 0x0ca9_0000, now_h, s.get("event_inspection_every_days") * 24.0, AHEAD_H);
    let convoy = last(seed, village, 0x0c04_0000, now_h, s.get("event_convoy_every_days") * 24.0, 0.0);
    let fades = s.get("event_convoy_fade_days").max(0.01) * 24.0;
    Events {
        inspection: inspection.map(|from| (from, from + s.get("event_inspection_hours"))).filter(|(_, to)| now_h < *to),
        convoy: convoy.map_or(0.0, |from| (1.0 - (now_h - from) / fades).max(0.0)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn settings(l: &[(&str, f64)]) -> Settings {
        Settings::layered(&[&l.iter().map(|(k, v)| (k.to_string(), *v)).collect::<HashMap<_, _>>()])
    }

    #[test]
    fn an_inspection_comes_about_as_often_as_said_and_not_everywhere_at_once() {
        let s = settings(&[("event_inspection_every_days", 7.0), ("event_inspection_hours", 12.0)]);
        let there = |v, h: i32| at(1, v, h as f64, &s).inspection.is_some_and(|(from, _)| from <= h as f64);
        let hours = |v| (0..24 * 700).filter(|h| there(v, *h)).count();
        assert!((1000..1400).contains(&hours(1)), "{} of 1200 hours", hours(1));
        let both = (0..24 * 700).filter(|h| there(1, *h) && there(2, *h)).count();
        assert!(both < 400);
        let told = (0..24 * 700).filter(|h| at(1, 1, *h as f64, &s).inspection.is_some()).count();
        assert!(told > hours(1), "told ahead");
    }

    #[test]
    fn a_convoy_fades_until_the_next() {
        let s = settings(&[("event_convoy_every_days", 10.0), ("event_convoy_fade_days", 3.0)]);
        let all: Vec<f64> = (0..24 * 60).map(|h| at(1, 3, h as f64, &s).convoy).collect();
        assert!(all.iter().any(|c| *c > 0.95) && all.contains(&0.0));
        assert!(all.windows(2).all(|w| w[1] <= w[0] || w[1] > 0.95), "it only grows when one arrives");
    }

    #[test]
    fn none_when_turned_off() {
        let s = settings(&[("event_inspection_every_days", 0.0), ("event_convoy_every_days", 0.0)]);
        assert!((0..2000).all(|h| at(1, 1, h as f64, &s) == Events::default()));
    }
}
