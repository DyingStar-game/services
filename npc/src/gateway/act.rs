//! What a client may make its NPC do. Typed and closed: the gateway builds the
//! game message itself, a client never sends one.

use std::time::Instant;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::order::WorldCheck;
use crate::{actions::vehicle_access, horizon::messages::Vec3, world::view::WorldView};

const MAX_SAY: usize = 300;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum Act {
    Say { to: String, text: String },
    /// Walk there; Godot finds the way.
    GoTo { frame: String, position: Vec3 },
    Face { frame: String, position: Vec3 },
    AckArrived { frame: String },
}

impl Act {
    /// The act behind a message an action sends, on the client's side. `None`:
    /// not something a client may do.
    pub fn from_message(v: &Value) -> Option<Self> {
        if v["namespace"] != "player" || v["event"] != "client_action" {
            return None;
        }
        let d = &v["data"];
        let text = |k: &str| d[k].as_str().unwrap_or_default().to_string();
        let position = || serde_json::from_value(d["position"].clone()).ok();
        Some(match d["action"].as_str()? {
            "dialog" => Self::Say { to: text("to"), text: text("text") },
            "npc_go_to_position" => Self::GoTo { frame: text("uuid"), position: position()? },
            "npc_face_position" => Self::Face { frame: text("uuid"), position: position()? },
            "npc_arrived_ack" => Self::AckArrived { frame: text("uuid") },
            _ => return None,
        })
    }

    /// The game message, built on the gateway's side.
    pub fn to_message(&self, my_uuid: &str) -> Value {
        match self {
            Self::Say { to, text } => json!({ "action": "dialog", "to": to, "text": text, "uuid": my_uuid }),
            Self::GoTo { frame, position } => {
                json!({ "action": "npc_go_to_position", "uuid": frame, "position": position })
            }
            Self::Face { frame, position } => {
                json!({ "action": "npc_face_position", "uuid": frame, "position": position })
            }
            Self::AckArrived { frame } => json!({ "action": "npc_arrived_ack", "uuid": frame }),
        }
    }

    pub fn is_speech(&self) -> bool {
        matches!(self, Self::Say { .. })
    }

    /// Check the act against what its NPC perceives.
    pub fn check(&self, world: &WorldView, bounds: &dyn WorldCheck) -> Result<(), &'static str> {
        match self {
            Self::Say { to, text } => {
                let n = text.trim().chars().count();
                if n == 0 || n > MAX_SAY || text.chars().any(char::is_control) {
                    return Err("text");
                }
                if !world.players.contains_key(to) {
                    return Err("listener out of view");
                }
            }
            Self::GoTo { frame, position } | Self::Face { frame, position } => {
                if !(position.x.is_finite() && position.y.is_finite() && position.z.is_finite()) {
                    return Err("position");
                }
                if matches!(self, Self::GoTo { .. }) && vehicle_access::aboard(world).is_some() {
                    return Err("aboard a vehicle");
                }
                if !bounds.in_bounds(position, Some(frame)) {
                    return Err("out of bounds");
                }
            }
            Self::AckArrived { .. } => {}
        }
        Ok(())
    }
}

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

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::world::state::PlayerState;

    struct Anywhere;
    impl WorldCheck for Anywhere {
        fn place_known(&self, _: &str) -> bool {
            true
        }
        fn in_bounds(&self, p: &Vec3, _: Option<&str>) -> bool {
            p.x < 100.0
        }
    }

    #[test]
    fn messages_of_the_actions_round_trip_and_others_do_not_exist() {
        for d in [
            json!({"action": "dialog", "to": "a", "text": "t", "uuid": "me"}),
            json!({"action": "npc_go_to_position", "uuid": "f", "position": {"x":1.0,"y":2.0,"z":3.0}}),
            json!({"action": "npc_arrived_ack", "uuid": "f"}),
        ] {
            let m = json!({"namespace": "player", "event": "client_action", "data": d});
            assert_eq!(Act::from_message(&m).unwrap().to_message("me"), d);
        }
        for a in ["update_property", "enter_vehicle", "vehicle_input", "kiosk_spawn"] {
            let m = json!({"namespace": "player", "event": "client_action", "data": {"action": a}});
            assert_eq!(Act::from_message(&m), None);
            assert!(serde_json::from_value::<Act>(json!({"do": a})).is_err());
        }
    }

    #[test]
    fn acts_are_checked_against_the_npcs_own_view() {
        let w = WorldView::new("me".into());
        let say = |to: &str, text: &str| Act::Say { to: to.into(), text: text.into() }.check(&w, &Anywhere);
        assert!(say("alice", "hi").is_err(), "not in view");
        w.players.insert("alice".into(), PlayerState::new("alice".into()));
        assert!(say("alice", "hi").is_ok());
        assert!(say("alice", "  ").is_err() && say("alice", "a\u{7}").is_err());
        assert!(say("alice", &"x".repeat(MAX_SAY + 1)).is_err());
        let go = |x| Act::GoTo { frame: "f".into(), position: Vec3 { x, y: 0.0, z: 0.0 } }.check(&w, &Anywhere);
        assert!(go(1.0).is_ok() && go(500.0).is_err() && go(f64::NAN).is_err());
    }

    #[test]
    fn the_bucket_refills() {
        let mut b = Bucket::new(1.0, 2.0);
        let t = Instant::now();
        assert!(b.take(t) && b.take(t) && !b.take(t));
        assert!(b.take(t + Duration::from_secs(1)));
    }
}
