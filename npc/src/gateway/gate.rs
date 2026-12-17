//! Is this act or skill allowed now? The gateway decides with it; the client
//! asks itself first, so a model's mistake does not cost a round trip. The
//! gateway never relies on the client having asked.

use std::time::Instant;

use super::{act::Act, order::WorldCheck, skill::Skill};
use crate::world::view::WorldView;

/// Token bucket.
pub struct Bucket {
    per_s: f64,
    burst: f64,
    left: f64,
    at: Instant,
}

impl Bucket {
    pub fn new(per_s: f64, burst: f64) -> Self {
        Self { per_s, burst, left: burst, at: Instant::now() }
    }

    pub fn take(&mut self, now: Instant) -> bool {
        self.left = (self.left + now.duration_since(self.at).as_secs_f64() * self.per_s).min(self.burst);
        self.at = now;
        let ok = self.left >= 1.0;
        if ok {
            self.left -= 1.0;
        }
        ok
    }
}

/// What bears on the NPC at this moment.
#[derive(Debug, Clone, Copy, Default)]
pub struct Situation {
    pub silenced: bool,
    /// A moderator drives it.
    pub held: bool,
    /// A skill is under way.
    pub busy: bool,
    /// Vehicle skills are granted.
    pub vehicles: bool,
}

pub struct Gate {
    say: Bucket,
    other: Bucket,
}

/// What an admin sets for a token's clients; `None`: the gateway's own.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Limits {
    pub writes_per_hour: Option<i32>,
    pub say_per_minute: Option<i32>,
}

impl Default for Gate {
    fn default() -> Self {
        Self { say: Bucket::new(1.0, 3.0), other: Bucket::new(5.0, 10.0) }
    }
}

impl Gate {
    /// The default, with the sentences per minute a token sets (the burst: a tenth, at least 3).
    pub fn with_limits(l: &Limits) -> Self {
        let mut g = Self::default();
        if let Some(n) = l.say_per_minute {
            g.say = Bucket::new(f64::from(n) / 60.0, (f64::from(n) / 10.0).max(3.0));
        }
        g
    }

    pub fn act(
        &mut self,
        act: &Act,
        world: &WorldView,
        bounds: &dyn WorldCheck,
        now: &Situation,
    ) -> Result<(), &'static str> {
        let bucket = if act.is_speech() { &mut self.say } else { &mut self.other };
        if !bucket.take(Instant::now()) {
            return Err("too many acts");
        }
        if act.is_speech() && now.silenced {
            return Err("silenced");
        }
        if let super::act::Act::Say { text, .. } = act {
            if super::speech_filter::SpeechFilter::global().blocks(text) {
                return Err("blocked words");
            }
        }
        if !act.is_speech() && now.held {
            return Err("held by moderation");
        }
        if !act.is_speech() && now.busy {
            return Err("busy");
        }
        if act.needs_vehicles() && !now.vehicles {
            return Err("vehicles not granted");
        }
        act.check(world, bounds)
    }

    pub fn skill(&mut self, skill: &Skill, world: &WorldView, now: &Situation) -> Result<(), &'static str> {
        if !self.other.take(Instant::now()) {
            return Err("too many acts");
        }
        if !now.vehicles {
            return Err("vehicles not granted");
        }
        if now.held {
            return Err("held by moderation");
        }
        if now.busy && *skill != Skill::Brake {
            return Err("busy");
        }
        skill.check(world)
    }
}

/// Bounds as a client can know them: it perceives only part of the world, so a
/// frame it has not seen is left to the gateway.
pub struct Perceived<'a, B: WorldCheck> {
    pub world: &'a WorldView,
    pub bounds: B,
}

impl<B: WorldCheck> WorldCheck for Perceived<'_, B> {
    fn place_known(&self, id: &str) -> bool {
        self.bounds.place_known(id)
    }

    fn in_bounds(&self, p: &crate::horizon::messages::Vec3, frame: Option<&str>) -> bool {
        let unseen = frame.is_some_and(|f| {
            !f.is_empty() && !self.world.objects.contains_key(f) && self.world.my_parent().as_deref() != Some(f)
        });
        unseen || self.bounds.in_bounds(p, frame)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_token_sets_how_often_its_npcs_speak() {
        let (t, mut slow) =
            (Instant::now(), Gate::with_limits(&Limits { say_per_minute: Some(6), ..Default::default() }));
        // 6 a minute: a burst of 3, then one every ten seconds.
        let mut said = 0;
        for _ in 0..5 {
            if slow.say.take(t) {
                said += 1;
            }
        }
        assert_eq!(said, 3);
        assert!(!slow.say.take(t + Duration::from_secs(5)));
        assert!(slow.say.take(t + Duration::from_secs(11)));
        let mut normal = Gate::default();
        assert!((0..3).all(|_| normal.say.take(t)) && !normal.say.take(t), "the default: a burst of 3");
    }
    use crate::{horizon::messages::Vec3, world::state::PlayerState};

    struct Nowhere;
    impl WorldCheck for Nowhere {
        fn place_known(&self, _: &str) -> bool {
            false
        }
        fn in_bounds(&self, _: &Vec3, _: Option<&str>) -> bool {
            false
        }
    }

    #[test]
    fn the_bucket_refills() {
        let mut b = Bucket::new(1.0, 2.0);
        let t = Instant::now();
        assert!(b.take(t) && b.take(t) && !b.take(t));
        assert!(b.take(t + Duration::from_secs(1)));
    }

    #[test]
    fn the_situation_rules_before_the_world() {
        let w = WorldView::new("me".into());
        w.players.insert("a".into(), PlayerState::new("a".into()));
        let say = Act::Say { to: "a".into(), text: "hi".into() };
        let ack = Act::AckArrived { frame: "f".into() };
        let free = Situation { vehicles: true, ..Default::default() };
        let mut g = Gate::default();
        assert!(g.act(&say, &w, &Nowhere, &free).is_ok());
        assert_eq!(g.act(&say, &w, &Nowhere, &Situation { silenced: true, ..free }), Err("silenced"));
        assert_eq!(g.act(&ack, &w, &Nowhere, &Situation { held: true, ..free }), Err("held by moderation"));
        assert_eq!(g.act(&ack, &w, &Nowhere, &Situation { busy: true, ..free }), Err("busy"));
        assert_eq!(g.skill(&Skill::Exit, &w, &Situation { vehicles: false, ..free }), Err("vehicles not granted"));
        assert_eq!(g.skill(&Skill::Exit, &w, &Situation { busy: true, ..free }), Err("busy"));
        assert_eq!(g.skill(&Skill::Brake, &w, &Situation { busy: true, ..free }), Err("not at the wheel"));
    }

    #[test]
    fn a_client_leaves_frames_it_has_not_seen_to_the_gateway() {
        let w = WorldView::new("me".into());
        w.objects.insert("seen".into(), crate::world::state::ObjectState::new("seen".into(), "building".into()));
        let b = Perceived { world: &w, bounds: Nowhere };
        assert!(b.in_bounds(&Vec3::default(), Some("elsewhere")));
        assert!(!b.in_bounds(&Vec3::default(), Some("seen")) && !b.in_bounds(&Vec3::default(), None));
    }
}
