//! Taking shelter from a storm: the siren of the village (`world::alarm`) comes before the NPC's own life, whether a mind
//! or an action profile drives it. It goes to the nearest of its home and its work place, waits there for the end, then
//! takes up its life again, not at the same moment as everyone else.
//!
//! What does not give way: a moderator's hold, a manual task, a body lent to a citizen (it warns, the game decides when it
//! goes), an NPC aboard a vehicle (sheltered in the cab; it goes once it is out). A box in hands is put down first.
//! The brain (`super::brain`) runs this at its tick; what is decided here is kept free of it.

use std::time::{Duration, Instant};

use tokio::task::JoinHandle;

use crate::{
    actions::{
        depot_store_item::SHELF_BOX_IN_HANDS_KEY, depot_store_reception_to_temp_area::BOX_IN_HANDS_KEY, vehicle_access,
    },
    hash::stable_hash,
    horizon::messages::Vec3,
    mind::exec,
    npc::{
        spec::NpcSpec,
        state::{NpcState, NpcStatus},
    },
    world::{alarm::Alarm, view::WorldView},
};

/// Told before it leaves whoever it talks with, it lets this pass.
const WARN: Duration = Duration::from_secs(3);
/// A walk just stopped is let go of by the gateway before another is asked.
const RELEASE: Duration = Duration::from_millis(500);
/// How long a box in hands may delay it.
const PUT_DOWN: Duration = Duration::from_secs(60);
/// Before it tries again to reach a refuge.
const RETRY: Duration = Duration::from_secs(3);
/// NPCs come out within this once the alarm is over.
const COME_OUT_S: u64 = 60;
/// A walk that brought it nearer by less than this did not work: the other refuge.
const PROGRESS_M: f64 = 5.0;

pub const DOING: &str = "tu te mets à l'abri de la tempête";

/// A point of a frame.
type Point = (String, Vec3);

pub enum Stage {
    /// It goes at that time.
    Leaving(Instant),
    /// On its way, from that far.
    Going(JoinHandle<bool>, Point, f64),
    Inside,
    /// The alarm is over; it takes up its life again at that time.
    ComingOut(Instant),
}

pub struct Shelter {
    pub stage: Stage,
    /// The refuge that could not be reached last.
    avoid: Option<Point>,
}

impl Drop for Shelter {
    fn drop(&mut self) {
        if let Stage::Going(h, ..) = &self.stage {
            h.abort();
        }
    }
}

/// What the brain has to do now.
#[derive(Debug, PartialEq)]
pub enum Step {
    /// Nothing: it stays sheltered (or on its way).
    Hold,
    /// Walk there (`Shelter::going`).
    Walk(Point, f64),
    /// It is over: its own life again.
    Over,
}

impl Shelter {
    pub fn new(warned: bool, now: Instant) -> Self {
        Self { stage: Stage::Leaving(now + if warned { WARN } else { RELEASE }), avoid: None }
    }

    pub fn going(&mut self, walk: JoinHandle<bool>, to: Point, from_m: f64) {
        self.stage = Stage::Going(walk, to, from_m);
    }

    pub fn step(&mut self, me: &str, alarm: Option<Alarm>, refuges: &[(Point, f64)], now: Instant) -> Step {
        if alarm.is_none() {
            if let Stage::ComingOut(at) = self.stage {
                return if now >= at { Step::Over } else { Step::Hold };
            }
            // Whatever way it was still on, it stops there.
            if let Stage::Going(h, ..) = &self.stage {
                h.abort();
            }
            self.stage = Stage::ComingOut(now + come_out_after(me));
            return Step::Hold;
        }
        match &mut self.stage {
            Stage::Inside => Step::Hold,
            // The siren again before it was out.
            Stage::ComingOut(_) => {
                self.stage = Stage::Leaving(now);
                Step::Hold
            }
            Stage::Going(h, to, from_m) => {
                if !h.is_finished() {
                    return Step::Hold;
                }
                if futures_util::FutureExt::now_or_never(h).and_then(|r| r.ok()).unwrap_or(false) {
                    self.stage = Stage::Inside;
                    return Step::Hold;
                }
                // A long way takes several walks; one that led nowhere, the other refuge.
                let left = refuges.iter().find(|(p, _)| p == to).map(|(_, d)| *d);
                self.avoid = left.is_none_or(|d| d > *from_m - PROGRESS_M).then(|| to.clone());
                self.stage = Stage::Leaving(now + RETRY);
                Step::Hold
            }
            Stage::Leaving(at) if now < *at => Step::Hold,
            Stage::Leaving(_) => {
                let to = refuges.iter().find(|(p, _)| Some(p) != self.avoid.as_ref()).or(refuges.first());
                match to {
                    Some((_, d)) if *d <= exec::AT_M => {
                        self.stage = Stage::Inside;
                        Step::Hold
                    }
                    Some((p, d)) => Step::Walk(p.clone(), *d),
                    // Out of sight for now.
                    None => {
                        self.stage = Stage::Leaving(now + RETRY);
                        Step::Hold
                    }
                }
            }
        }
    }
}

/// How long after the end this NPC comes out: its own, so a village does not empty its houses in one instant.
fn come_out_after(me: &str) -> Duration {
    Duration::from_millis((stable_hash(&["shelter", me]) >> 32) % (COME_OUT_S * 1000))
}

/// Where it may shelter, the nearest first, and how far each is.
pub fn refuges(spec: &NpcSpec, world: &WorldView, state: &NpcState) -> Vec<(Point, f64)> {
    let mut all: Vec<(Point, f64)> = ["home", "work"]
        .into_iter()
        .filter_map(|p| {
            let (frame, at) = exec::place(p, spec, world, state)?;
            let d = exec::distance_to(world, &frame, at)?;
            Some(((frame, at), d))
        })
        .collect();
    all.sort_by(|a, b| a.1.total_cmp(&b.1));
    all
}

/// May it leave what it is doing? `since`: when the siren started for it.
pub fn free_to_go(world: &WorldView, state: &NpcState, since: Instant, now: Instant) -> bool {
    if vehicle_access::aboard(world).is_some() || state.status() == NpcStatus::Driving {
        return false;
    }
    let carrying = [SHELF_BOX_IN_HANDS_KEY, BOX_IN_HANDS_KEY].iter().any(|k| state.get(k).is_some());
    !carrying || now.saturating_duration_since(since) >= PUT_DOWN
}

/// What it says before it leaves, in the player's language when the game told it.
pub fn warning(alarm: Alarm, lang: Option<&str>) -> &'static str {
    match (alarm, lang.is_some_and(|l| l.starts_with("en"))) {
        (Alarm::Warning, false) => "La sirène ! Une tempête arrive, il faut s'abriter. On se reparle après.",
        (Alarm::During, false) => "La tempête est là, ne restons pas dehors ! On se reparle après.",
        (Alarm::Warning, true) => "The siren! A storm is coming, take shelter. We'll talk later.",
        (Alarm::During, true) => "The storm is on us, don't stay outside! We'll talk later.",
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::world::alarm::tests::standing;

    fn at(x: f64) -> Point {
        ("planet".into(), Vec3 { x, y: 0.0, z: 0.0 })
    }

    async fn walked(ok: bool) -> JoinHandle<bool> {
        let h = tokio::spawn(async move { ok });
        while !h.is_finished() {
            tokio::task::yield_now().await;
        }
        h
    }

    #[tokio::test]
    async fn it_warns_goes_waits_and_comes_out_in_its_own_time() {
        let (t0, on) = (Instant::now(), Some(Alarm::Warning));
        let near = [(at(50.0), 50.0), (at(90.0), 90.0)];
        let mut s = Shelter::new(true, t0);
        assert_eq!(s.step("me", on, &near, t0), Step::Hold, "it just warned");
        assert_eq!(s.step("me", on, &near, t0 + WARN), Step::Walk(at(50.0), 50.0), "then the nearest");
        s.going(walked(true).await, at(50.0), 50.0);
        assert_eq!(s.step("me", on, &near, t0 + WARN), Step::Hold);
        assert!(matches!(s.stage, Stage::Inside));
        let end = t0 + Duration::from_secs(300);
        assert_eq!(s.step("me", Some(Alarm::During), &near, end), Step::Hold);
        assert_eq!(s.step("me", None, &near, end), Step::Hold, "not at once");
        assert_eq!(s.step("me", None, &near, end + Duration::from_secs(COME_OUT_S)), Step::Over);
        assert_ne!(come_out_after("me"), come_out_after("other"));
    }

    #[tokio::test]
    async fn a_siren_that_starts_again_sends_it_back() {
        let t0 = Instant::now();
        let near = [(at(50.0), 50.0)];
        let mut s = Shelter::new(false, t0);
        s.step("me", None, &near, t0);
        assert!(matches!(s.stage, Stage::ComingOut(_)));
        s.step("me", Some(Alarm::Warning), &near, t0);
        assert_eq!(s.step("me", Some(Alarm::Warning), &near, t0), Step::Walk(at(50.0), 50.0));
    }

    #[tokio::test]
    async fn a_long_way_is_walked_on_and_a_blocked_one_changed() {
        let (t0, on) = (Instant::now(), Some(Alarm::Warning));
        let mut s = Shelter::new(false, t0);
        // 120 s of walk brought it from 400 m to 160 m.
        s.going(walked(false).await, at(400.0), 400.0);
        let left = [(at(400.0), 160.0), (at(900.0), 900.0)];
        s.step("me", on, &left, t0);
        assert_eq!(s.step("me", on, &left, t0 + RETRY), Step::Walk(at(400.0), 160.0));
        s.going(walked(false).await, at(400.0), 160.0);
        s.step("me", on, &left, t0);
        assert_eq!(s.step("me", on, &left, t0 + RETRY), Step::Walk(at(900.0), 900.0), "no nearer: the other one");
        // Only one, and blocked: it tries again.
        s.going(walked(false).await, at(900.0), 900.0);
        let only = [(at(900.0), 900.0)];
        s.step("me", on, &only, t0);
        assert_eq!(s.step("me", on, &only, t0 + RETRY), Step::Walk(at(900.0), 900.0));
    }

    #[test]
    fn a_box_in_hands_is_put_down_first_but_not_for_ever() {
        let (w, s, t0) = (standing(), NpcState::new(), Instant::now());
        assert!(free_to_go(&w, &s, t0, t0));
        for key in [SHELF_BOX_IN_HANDS_KEY, BOX_IN_HANDS_KEY] {
            s.set(key, json!("box"));
            assert!(!free_to_go(&w, &s, t0, t0), "{key}");
            assert!(free_to_go(&w, &s, t0, t0 + PUT_DOWN));
            s.remove(key);
        }
        s.set_status(NpcStatus::Driving);
        assert!(!free_to_go(&w, &s, t0, t0 + PUT_DOWN), "never thrown out of a cab");
    }

    #[test]
    fn it_shelters_at_the_nearest_of_its_home_and_its_work() {
        let spec: NpcSpec = serde_json::from_value(json!({
            "uuid": "me",
            "home": { "uuid": "", "position": { "x": 300.0, "y": 0.0, "z": 0.0 } },
            "place_where_work": { "uuid": "", "position": { "x": 40.0, "y": 0.0, "z": 0.0 } },
        }))
        .unwrap();
        let r = refuges(&spec, &standing(), &NpcState::new());
        assert_eq!(r.iter().map(|x| x.1).collect::<Vec<_>>(), [40.0, 300.0]);
    }
}
