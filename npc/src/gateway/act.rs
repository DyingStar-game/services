//! What a client may make its NPC do. Typed and closed: the gateway builds the
//! game message itself, a client never sends one.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::order::WorldCheck;
use crate::{actions::vehicle_access, horizon::messages::Vec3, world::view::WorldView};

const MAX_SAY: usize = 300;
/// A look is 58 bytes plus 2 per slider moved and 3 per garment worn, in base64url: well under this.
pub const MAX_APPEARANCE: usize = 2048;
/// The emotes of the game's wheel (`EmoteCatalog`) an NPC may play: gestures that say a feeling. Not those that
/// change its posture (`sit`, `lay`), not the gag ones (`tpose`, `zombie`), not the gameplay ones.
/// The hand raised to who arrives.
pub const WAVE: &str = "wave";
pub const EMOTES: [&str; 9] = [WAVE, "yes", "no", "surprise", "celebration", "crying", "rage", "dance", "drink"];
/// Within reach of a hand (a box, a shelf), with slack for the view's lag.
pub const REACH_M: f64 = 6.0;
/// A kiosk is pressed from within its garage.
const KIOSK_RANGE_M: f64 = 60.0;
/// A depot's reception is taken from within its grounds.
const DEPOT_RANGE_M: f64 = 80.0;
/// Another NPC is invited to talk from this close.
pub const INVITE_RANGE_M: f64 = 40.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum Act {
    Say {
        to: String,
        text: String,
    },
    /// Walk there; Godot finds the way.
    GoTo {
        frame: String,
        position: Vec3,
    },
    Face {
        frame: String,
        position: Vec3,
    },
    AckArrived {
        frame: String,
    },
    /// Use a thing within reach: take a box, put it down (the game decides).
    Interact {
        target: String,
    },
    /// Tilt the head, radians (to aim at a box).
    Look {
        pitch: f64,
    },
    /// Press a garage's truck kiosk (vehicles must be granted).
    KioskSpawn {
        garage: String,
        kiosk: String,
    },
    /// Take a depot's reception counter (the game grants it only when free).
    ClaimReception {
        depot: String,
    },
    /// Hand a depot's reception counter back (a no-op unless it holds it).
    ReleaseReception {
        depot: String,
    },
    /// Let another NPC know it comes to talk to it: not a game message, the
    /// gateway hands it to that NPC's client (`ServerMessage::Invited`).
    Invite {
        to: String,
    },
    /// Wear a look (`CharacterAppearance.encode()`, base64url): how a notable the game knows takes its face when
    /// it is embodied. The game validates it and replicates it; the gateway only bounds its shape.
    SetAppearance {
        appearance: String,
    },
    /// Be this citizen of the village's crowd for good, in their place (the game decides, `CrowdBorrowServer.settle`).
    CrowdSettle {
        village: String,
        citizen: i64,
    },
    /// Play an emote of the game's wheel, seen by everyone around (`key`: one of [`EMOTES`]).
    Emote {
        key: String,
    },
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
            "action" => Self::Interact { target: text("target_uuid") },
            // The head, and nothing else of the player's properties.
            "update_property" => {
                let keys = d.as_object()?;
                if keys.len() != 2 {
                    return None;
                }
                Self::Look { pitch: d["head"].as_f64()? }
            }
            "kiosk_spawn" => Self::KioskSpawn { garage: text("target_uuid"), kiosk: text("kiosk") },
            "npc_invite" => Self::Invite { to: text("to") },
            "claim_reception" => Self::ClaimReception { depot: text("uuid") },
            "release_reception" => Self::ReleaseReception { depot: text("uuid") },
            "set_appearance" => Self::SetAppearance { appearance: text("appearance") },
            "crowd_settle" => Self::CrowdSettle { village: text("village"), citizen: d["citizen"].as_i64()? },
            "emote" => Self::Emote { key: text("key") },
            _ => return None,
        })
    }

    /// Needs the vehicles grant.
    pub fn needs_vehicles(&self) -> bool {
        matches!(self, Self::KioskSpawn { .. })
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
            Self::Interact { target } => json!({ "action": "action", "target_uuid": target }),
            Self::Look { pitch } => json!({ "action": "update_property", "head": pitch }),
            Self::KioskSpawn { garage, kiosk } => {
                json!({ "action": "kiosk_spawn", "target_uuid": garage, "kiosk": kiosk })
            }
            Self::ClaimReception { depot } => json!({ "action": "claim_reception", "uuid": depot }),
            Self::ReleaseReception { depot } => json!({ "action": "release_reception", "uuid": depot }),
            Self::SetAppearance { appearance } => json!({ "action": "set_appearance", "appearance": appearance }),
            Self::CrowdSettle { village, citizen } => {
                json!({ "action": "crowd_settle", "village": village, "citizen": citizen })
            }
            Self::Emote { key } => json!({ "action": "emote", "key": key }),
            // Never sent to the game.
            Self::Invite { to } => json!({ "action": "npc_invite", "to": to }),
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
            Self::Interact { target } => {
                if distance_to(world, target).is_none_or(|d| d > REACH_M) {
                    return Err("out of reach");
                }
            }
            Self::Look { pitch } => {
                if !pitch.is_finite() || pitch.abs() > std::f64::consts::FRAC_PI_2 {
                    return Err("pitch");
                }
            }
            Self::Invite { to } => {
                let Some(p) = world.players.get(to).filter(|p| p.is_npc) else { return Err("no NPC to invite") };
                let me = world.my_global_position().ok_or("position unknown")?;
                let at = world.resolve_global(p.position, p.parent_id.as_deref()).ok_or("position unknown")?;
                let d = ((at.x - me.x).powi(2) + (at.y - me.y).powi(2) + (at.z - me.z).powi(2)).sqrt();
                if d > INVITE_RANGE_M {
                    return Err("too far to invite");
                }
            }
            Self::ClaimReception { depot } => {
                if distance_to(world, depot).is_none_or(|d| d > DEPOT_RANGE_M) {
                    return Err("depot out of reach");
                }
            }
            Self::ReleaseReception { depot } => {
                if depot.is_empty() || depot.len() > 200 || depot.chars().any(char::is_control) {
                    return Err("depot");
                }
            }
            Self::Emote { key } => {
                if !EMOTES.contains(&key.as_str()) {
                    return Err("emote");
                }
            }
            Self::CrowdSettle { village, citizen } => {
                if uuid::Uuid::parse_str(village).is_err() || !(0..1_000_000).contains(citizen) {
                    return Err("citizen");
                }
            }
            Self::SetAppearance { appearance } => {
                let url_safe = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
                if appearance.is_empty() || appearance.len() > MAX_APPEARANCE || !appearance.chars().all(url_safe) {
                    return Err("appearance");
                }
            }
            Self::KioskSpawn { garage, kiosk } => {
                if kiosk.is_empty() || kiosk.len() > 200 || kiosk.chars().any(char::is_control) {
                    return Err("kiosk");
                }
                if distance_to(world, garage).is_none_or(|d| d > KIOSK_RANGE_M) {
                    return Err("garage out of reach");
                }
            }
        }
        Ok(())
    }
}

/// How far an object the NPC sees is, `None` if it does not see it.
fn distance_to(world: &WorldView, id: &str) -> Option<f64> {
    let o = world.objects.get(id)?;
    let at = world.resolve_global(o.position, o.parent_id.as_deref())?;
    let me = world.my_global_position()?;
    Some(((at.x - me.x).powi(2) + (at.y - me.y).powi(2) + (at.z - me.z).powi(2)).sqrt())
}

#[cfg(test)]
mod tests {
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
        for d in [
            json!({"action": "action", "target_uuid": "box"}),
            json!({"action": "update_property", "head": 0.3}),
            json!({"action": "kiosk_spawn", "target_uuid": "garage", "kiosk": "Kiosk"}),
            json!({"action": "claim_reception", "uuid": "depot"}),
            json!({"action": "release_reception", "uuid": "depot"}),
            json!({"action": "set_appearance", "appearance": "B2-_x"}),
            json!({"action": "emote", "key": "dance"}),
        ] {
            let m = json!({"namespace": "player", "event": "client_action", "data": d});
            assert_eq!(Act::from_message(&m).unwrap().to_message("me"), d);
        }
        // Any other property of the player stays the game's.
        let m = json!({"namespace": "player", "event": "client_action", "data": {"action": "update_property", "head": 0.1, "is_npc": false}});
        assert_eq!(Act::from_message(&m), None);
        for a in ["update_property", "enter_vehicle", "vehicle_input", "vehicle_door"] {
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
        let settle = |v: &str, citizen| Act::CrowdSettle { village: v.into(), citizen }.check(&w, &Anywhere);
        assert!(settle("4d4cd92f-75c1-49d7-9aa9-462b4b486e2f", 3826).is_ok());
        assert!(settle("M0001", 3826).is_err() && settle("4d4cd92f-75c1-49d7-9aa9-462b4b486e2f", -1).is_err());
        let look = |a: &str| Act::SetAppearance { appearance: a.into() }.check(&w, &Anywhere);
        assert!(look("B2-_xyZ09").is_ok());
        assert!(look("").is_err() && look("a b").is_err() && look("a=").is_err() && look("é").is_err());
        assert!(look(&"A".repeat(MAX_APPEARANCE)).is_ok() && look(&"A".repeat(MAX_APPEARANCE + 1)).is_err());
        let go = |x| Act::GoTo { frame: "f".into(), position: Vec3 { x, y: 0.0, z: 0.0 } }.check(&w, &Anywhere);
        assert!(go(1.0).is_ok() && go(500.0).is_err() && go(f64::NAN).is_err());

        let here = |x: f64| Vec3 { x, y: 0.0, z: 0.0 };
        w.apply(&crate::horizon::messages::GorcFrame {
            kind: crate::horizon::messages::GorcKind::UpdateProperty,
            channel: 0,
            object_id: "me".into(),
            object_type: "player".into(),
            player_id: None,
            timestamp: None,
            sub_event: None,
            data: json!({ "position": here(0.0), "parent_id": "" }),
        });
        for (id, x) in [("near", 2.0), ("far", 20.0)] {
            let mut o = crate::world::state::ObjectState::new(id.into(), "item".into());
            o.position = here(x);
            w.objects.insert(id.into(), o);
        }
        let take = |t: &str| Act::Interact { target: t.into() }.check(&w, &Anywhere);
        assert!(take("near").is_ok() && take("far").is_err() && take("unseen").is_err());
        // A depot's counter: taken from its grounds only; handed back from anywhere.
        let claim = |t: &str| Act::ClaimReception { depot: t.into() }.check(&w, &Anywhere);
        assert!(claim("far").is_ok() && claim("unseen").is_err());
        assert!(Act::ReleaseReception { depot: "unseen".into() }.check(&w, &Anywhere).is_ok());
        assert!(Act::Look { pitch: 0.4 }.check(&w, &Anywhere).is_ok());
        assert!(Act::Look { pitch: 3.0 }.check(&w, &Anywhere).is_err());
        for (id, x, npc) in [("npc_near", 10.0, true), ("npc_far", 90.0, true), ("player", 5.0, false)] {
            let mut p = PlayerState::new(id.into());
            p.position = here(x);
            p.is_npc = npc;
            w.players.insert(id.into(), p);
        }
        let invite = |to: &str| Act::Invite { to: to.into() }.check(&w, &Anywhere);
        assert!(invite("npc_near").is_ok());
        assert!(invite("npc_far").is_err() && invite("player").is_err() && invite("ghost").is_err(), "an NPC, near");
        let m = json!({"namespace": "player", "event": "client_action", "data": {"action": "npc_invite", "to": "npc_near"}});
        assert_eq!(Act::from_message(&m), Some(Act::Invite { to: "npc_near".into() }));
        let kiosk = |k: &str| Act::KioskSpawn { garage: "far".into(), kiosk: k.into() }.check(&w, &Anywhere);
        assert!(kiosk("Kiosk").is_ok() && kiosk("").is_err());
    }
}
