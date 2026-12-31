//! What happens in a village now and then: an officer's visit, a convoy of refugees. Drawn from the village's seed and
//! the clock, beside what people planned (ADR 0028): every machine that asks gets the same answer.

use super::{rng::Rng, Settings};

/// What a village lives through at some moment.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Events {
    /// An officer of the power's police is there with their patrols, or is about to come: from and to, in hours since
    /// the epoch. Told [`AHEAD_H`] before, so that every machine changes the village's day at the same moment.
    pub inspection: Option<(f64, f64)>,
    /// The last convoy of refugees, or the next one from [`CONVOY_AHEAD_H`] before it.
    pub convoy: Option<Convoy>,
}

/// It brings people to the village and takes as many away: those who came with the one before.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Convoy {
    /// Hours since the epoch. The game has it pass at a fixed hour of the village's day that this moment is in.
    pub at: f64,
    /// Its rank since the epoch: who it brought are known by it.
    pub number: u64,
    /// Until then the village talks of it (hours since the epoch).
    pub until: f64,
}

/// What people planned for a village: when each begins, hours since the epoch. The convoys: all there ever were.
#[derive(Debug, Clone, Default)]
pub struct Planned {
    pub inspections: Vec<f64>,
    pub convoys: Vec<f64>,
}

/// How long before it (hours) an inspection is told.
pub const AHEAD_H: f64 = 2.0;

/// The same for a convoy: more than a day of any village, whose people live that whole day otherwise.
pub const CONVOY_AHEAD_H: f64 = 48.0;

/// When the inspection of a window of `every_h` hours begins.
fn inspection_from(seed: i64, village: u128, window: f64, every_h: f64) -> f64 {
    (window + Rng::for_step(seed, village ^ 0x0ca9_0000, window as u64).unit()) * every_h
}

/// The moment of the convoy of a window: in its first half, so that two never come so close that one would be told
/// before the other has passed.
fn convoy_at(seed: i64, village: u128, window: f64, every_h: f64) -> f64 {
    (window + Rng::for_step(seed, village ^ 0x0c04_0000, window as u64).unit() / 2.0) * every_h
}

/// When the last inspection began, `ahead_h` hours from now at the latest. There is one in each window of `every_h`
/// hours, at a moment of its own.
fn last(seed: i64, village: u128, now_h: f64, every_h: f64, ahead_h: f64) -> Option<f64> {
    if every_h <= 0.0 {
        return None;
    }
    let window = ((now_h + ahead_h) / every_h).floor();
    [window, window - 1.0]
        .into_iter()
        .filter(|w| *w >= 0.0)
        .map(|w| inspection_from(seed, village, w, every_h))
        .find(|from| *from <= now_h + ahead_h)
}

/// The last convoy, or the one about to come.
fn convoy(seed: i64, village: u128, now_h: f64, s: &Settings, planned: &[f64]) -> Option<Convoy> {
    let every_h = s.get("event_convoy_every_days") * 24.0;
    if every_h <= 0.0 {
        return None;
    }
    let ahead_h = CONVOY_AHEAD_H.min(every_h / 4.0);
    let window = ((now_h + ahead_h) / every_h).floor();
    let moment = |w: f64| convoy_at(seed, village, w, every_h);
    let w = [window, window - 1.0].into_iter().filter(|w| *w >= 0.0).find(|w| moment(*w) <= now_h + ahead_h)?;
    let at = moment(w);
    let last = planned.iter().copied().filter(|p| *p <= now_h + CONVOY_AHEAD_H).fold(at, f64::max);
    // Each convoy ranks one after the one before it, drawn or planned: those who came with that one leave with it.
    let number = w as u64 + planned.iter().filter(|p| **p <= last).count() as u64;
    Some(Convoy { at: last, number, until: last + s.get("event_convoy_fade_days").max(0.0) * 24.0 })
}

/// `now_h`: hours since the epoch.
pub fn at(seed: i64, village: u128, now_h: f64, s: &Settings, planned: &Planned) -> Events {
    let inspection = last(seed, village, now_h, s.get("event_inspection_every_days") * 24.0, AHEAD_H);
    Events {
        inspection: inspection
            .into_iter()
            .chain(planned.inspections.iter().copied().filter(|from| *from <= now_h + AHEAD_H))
            .map(|from| (from, from + s.get("event_inspection_hours")))
            .filter(|(_, to)| now_h < *to)
            .min_by(|a, b| a.0.total_cmp(&b.0)),
        convoy: convoy(seed, village, now_h, s, &planned.convoys),
    }
}

/// The windows of `every_h` hours met between two moments, from `before_h` hours earlier.
fn windows(from_h: f64, to_h: f64, every_h: f64, before_h: f64) -> impl Iterator<Item = f64> {
    let first = ((from_h - before_h) / every_h).floor().max(0.0) as u64;
    let end = if every_h > 0.0 && to_h >= from_h { (to_h / every_h).floor() as u64 + 1 } else { first };
    (first..end).map(|w| w as f64)
}

/// The inspections under way between two moments (hours since the epoch), from and to, with the settings of today.
pub fn inspections(seed: i64, village: u128, from_h: f64, to_h: f64, s: &Settings) -> Vec<(f64, f64)> {
    let (every, lasts) = (s.get("event_inspection_every_days") * 24.0, s.get("event_inspection_hours"));
    windows(from_h, to_h, every, lasts)
        .map(|w| inspection_from(seed, village, w, every))
        .map(|from| (from, from + lasts))
        .filter(|(from, to)| *from <= to_h && *to > from_h)
        .collect()
}

/// The moments of the convoys between two others, likewise.
pub fn convoys(seed: i64, village: u128, from_h: f64, to_h: f64, s: &Settings) -> Vec<f64> {
    let every = s.get("event_convoy_every_days") * 24.0;
    windows(from_h, to_h, every, 0.0).map(|w| convoy_at(seed, village, w, every)).filter(|at| (from_h..=to_h).contains(at)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn settings(l: &[(&str, f64)]) -> Settings {
        Settings::layered(&[&l.iter().map(|(k, v)| (k.to_string(), *v)).collect::<HashMap<_, _>>()])
    }

    fn drawn(seed: i64, village: u128, now_h: f64, s: &Settings) -> Events {
        at(seed, village, now_h, s, &Planned::default())
    }

    #[test]
    fn an_inspection_comes_about_as_often_as_said_and_not_everywhere_at_once() {
        let s = settings(&[("event_inspection_every_days", 7.0), ("event_inspection_hours", 12.0)]);
        let there = |v, h: i32| drawn(1, v, h as f64, &s).inspection.is_some_and(|(from, _)| from <= h as f64);
        let hours = |v| (0..24 * 700).filter(|h| there(v, *h)).count();
        assert!((1000..1400).contains(&hours(1)), "{} of 1200 hours", hours(1));
        let both = (0..24 * 700).filter(|h| there(1, *h) && there(2, *h)).count();
        assert!(both < 400);
        let told = (0..24 * 700).filter(|h| drawn(1, 1, *h as f64, &s).inspection.is_some()).count();
        assert!(told > hours(1), "told ahead");
    }

    #[test]
    fn convoys_come_one_after_the_other_and_are_told_ahead() {
        let s = settings(&[("event_convoy_every_days", 10.0), ("event_convoy_fade_days", 3.0)]);
        let all: Vec<(f64, Convoy)> =
            (24 * 20..24 * 400).filter_map(|h| Some((h as f64, drawn(1, 3, h as f64, &s).convoy?))).collect();
        for w in all.windows(2) {
            let ((h, a), (_, b)) = (w[0], w[1]);
            assert!(a.at <= h + CONVOY_AHEAD_H && a.until == a.at + 72.0);
            assert!(b.number == a.number || (b.number == a.number + 1 && b.at - h > 40.0 && a.at < h), "{a:?} {b:?}");
        }
        assert!(all.last().unwrap().1.number - all[0].1.number >= 36, "none is left out");
        assert_ne!(drawn(1, 3, 5000.0, &s).convoy, drawn(1, 4, 5000.0, &s).convoy, "not everywhere at once");
    }

    #[test]
    fn what_is_foreseen_is_what_comes() {
        let s = settings(&[("event_inspection_every_days", 7.0), ("event_inspection_hours", 12.0), ("event_convoy_every_days", 10.0)]);
        let (from, to) = (5000.0, 5000.0 + 24.0 * 60.0);
        let (inspections, convoys) = (inspections(1, 3, from, to, &s), convoys(1, 3, from, to, &s));
        assert!((8..=10).contains(&inspections.len()) && (5..=7).contains(&convoys.len()), "{inspections:?} {convoys:?}");
        let mut met = (vec![], vec![]);
        for h in 5000..5000 + 24 * 60 {
            let e = drawn(1, 3, h as f64, &s);
            if let Some(i) = e.inspection.filter(|(from, _)| *from <= h as f64 && !met.0.contains(&(*from, from + 12.0))) {
                met.0.push(i);
            }
            if let Some(c) = e.convoy.filter(|c| c.at >= from && c.at <= h as f64 && !met.1.contains(&c.at)) {
                met.1.push(c.at);
            }
        }
        assert_eq!((inspections, convoys), met);
        let off = settings(&[("event_inspection_every_days", 0.0), ("event_convoy_every_days", 0.0)]);
        assert!(super::inspections(1, 3, from, to, &off).is_empty() && super::convoys(1, 3, from, to, &off).is_empty());
    }

    #[test]
    fn none_when_turned_off() {
        let s = settings(&[("event_inspection_every_days", 0.0), ("event_convoy_every_days", 0.0)]);
        assert!((0..2000).all(|h| drawn(1, 1, h as f64, &s) == Events::default()));
    }

    #[test]
    fn what_is_planned_comes_among_what_is_drawn() {
        let s = settings(&[("event_inspection_every_days", 7.0), ("event_inspection_hours", 12.0), ("event_convoy_every_days", 14.0), ("event_convoy_fade_days", 3.0)]);
        let (from, to) = (5000.0, 5000.0 + 24.0 * 80.0);
        // Three days after a convoy, as close as they may be; and an inspection in the longest quiet.
        let after = convoys(1, 3, from, to, &s)[1] + 72.0;
        let quiet = inspections(1, 3, from, to, &s).windows(2).map(|w| (w[0].1, w[1].0)).max_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0))).unwrap();
        let visit = (quiet.0 + quiet.1) / 2.0;
        let planned = Planned { inspections: vec![visit], convoys: vec![after] };
        let all: Vec<(f64, Convoy)> = (5000..5000 + 24 * 80).map(|h| (h as f64, at(1, 3, h as f64, &s, &planned).convoy.unwrap())).collect();
        for w in all.windows(2) {
            let ((h, a), (_, b)) = (w[0], w[1]);
            // None is left out, none comes back, and none is told before the last has passed.
            assert!(b.number == a.number || (b.number == a.number + 1 && a.at < h && b.at > a.at), "{a:?} {b:?}");
        }
        assert!(all.iter().any(|(_, c)| c.at == after));
        let last = drawn(1, 3, to - 1.0, &s).convoy.unwrap();
        assert_eq!(all.last().unwrap().1, Convoy { number: last.number + 1, ..last }, "the next ones rank after it");
        assert_eq!(at(1, 3, visit - 1.0, &s, &planned).inspection, Some((visit, visit + 12.0)), "told ahead");
        assert_eq!(at(1, 3, visit - 3.0, &s, &planned).inspection, None);
        assert_eq!(at(1, 3, visit + 12.5, &s, &planned).inspection, None);
    }
}
