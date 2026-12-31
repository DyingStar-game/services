//! The storm alarm of a village, as the game replicates it on the village (`alarm`): the siren the players hear and the
//! background crowd shelters at. One reading of it, for the gateway, the client's reflexes and the model's prompt.

use serde_json::Value;

use super::view::WorldView;
use crate::{horizon::messages::Vec3, npc::state::NpcState, world::state::ObjectState};

/// The property of a village that carries it.
pub const PROP: &str = "alarm";
/// A village, as Horizon types it.
pub const VILLAGE: &str = "poi_village";
/// How far past its radius a village's siren still concerns someone (m): its edge is drawn loosely.
const EDGE_M: f64 = 300.0;
/// The facts it gives to minds and dialogues (`alarm.on`: either of the other two).
pub const FACTS: [&str; 3] = ["on", "warning", "during"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alarm {
    /// A wall of dust is on its way.
    Warning,
    /// It is over the village.
    During,
}

impl Alarm {
    /// `off`, absent (an older gateway) or unknown: no alarm.
    fn read(village: &ObjectState) -> Option<Self> {
        match village.property(PROP).and_then(Value::as_str) {
            Some("warning") => Some(Self::Warning),
            Some("during") => Some(Self::During),
            _ => None,
        }
    }

    /// As the NPC knows it, for its model.
    pub fn told(self) -> &'static str {
        match self {
            Self::Warning => {
                "La sirène du village sonne : une tempête de poussière arrive d'ici quelques minutes, \
                 tout le monde court s'abriter."
            }
            Self::During => {
                "La sirène du village sonne : la tempête de poussière est sur le village, dehors c'est dangereux ; \
                 tout le monde reste à l'abri jusqu'à la fin de l'alerte."
            }
        }
    }
}

/// How far `village` concerns someone (m, from its centre).
pub fn reach_m(village: &ObjectState) -> f64 {
    village.property("radius_m").and_then(Value::as_f64).unwrap_or(0.0).max(0.0) + EDGE_M
}

/// The alarm where the NPC stands: that of the nearest village it is in.
pub fn here(world: &WorldView) -> Option<Alarm> {
    village_here(world)?.1
}

/// The nearest village the NPC is in, and its alarm.
pub fn village_here(world: &WorldView) -> Option<(String, Option<Alarm>)> {
    let me = world.my_global_position()?;
    let distance = |p: Vec3| ((p.x - me.x).powi(2) + (p.y - me.y).powi(2) + (p.z - me.z).powi(2)).sqrt();
    let mut nearest: Option<(f64, String, Option<Alarm>)> = None;
    // Copied out first: placing one reads the same map again.
    let villages: Vec<ObjectState> =
        world.objects.iter().filter(|o| o.object_type == VILLAGE).map(|o| o.value().clone()).collect();
    for v in villages {
        let Some(at) = world.resolve_global(v.position, v.parent_id.as_deref()) else { continue };
        let d = distance(at);
        if d <= reach_m(&v) && nearest.as_ref().is_none_or(|(best, ..)| d < *best) {
            nearest = Some((d, v.uuid.clone(), Alarm::read(&v)));
        }
    }
    nearest.map(|(_, id, alarm)| (id, alarm))
}

/// Keep `alarm` among the NPC's facts (`fact:alarm.*`), where its mind and its dialogues' conditions read it.
pub fn note(state: &NpcState, alarm: Option<Alarm>) {
    for name in FACTS {
        let on = match name {
            "warning" => alarm == Some(Alarm::Warning),
            "during" => alarm == Some(Alarm::During),
            _ => alarm.is_some(),
        };
        let key = format!("fact:{PROP}.{name}");
        if on {
            state.set(key, Value::from(true));
        } else {
            state.remove(&key);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use serde_json::json;

    use super::*;
    use crate::horizon::messages::{GorcFrame, GorcKind};

    /// An NPC standing at the origin.
    pub(crate) fn standing() -> WorldView {
        let w = WorldView::new("me".into());
        w.apply(&GorcFrame {
            kind: GorcKind::UpdateProperty,
            channel: 0,
            object_id: "me".into(),
            object_type: "player".into(),
            player_id: None,
            timestamp: None,
            sub_event: None,
            data: json!({ "position": Vec3::default(), "parent_id": "" }),
        });
        w
    }

    pub(crate) fn village(world: &WorldView, id: &str, x: f64, radius_m: f64, alarm: &str) {
        let mut v = ObjectState::new(id.into(), VILLAGE.into());
        v.position = Vec3 { x, y: 0.0, z: 0.0 };
        v.props.insert("radius_m".into(), json!(radius_m));
        v.props.insert(PROP.into(), json!(alarm));
        world.objects.insert(id.into(), v);
    }

    #[test]
    fn the_alarm_is_that_of_the_nearest_village_one_is_in() {
        let w = standing();
        assert_eq!(here(&w), None, "in no village");
        village(&w, "far", 5_000.0, 1_000.0, "during");
        assert_eq!(here(&w), None, "another village's storm");
        village(&w, "mine", 1_200.0, 1_000.0, "warning");
        assert_eq!(here(&w), Some(Alarm::Warning), "at its edge, the siren is still heard");
        village(&w, "nearer", 100.0, 1_000.0, "off");
        assert_eq!(here(&w), None, "the nearest one says nothing");
        village(&w, "nearer", 100.0, 1_000.0, "a state of a later game");
        assert_eq!(here(&w), None);
    }

    #[test]
    fn minds_and_dialogues_read_it_as_facts() {
        let s = NpcState::new();
        let facts = || crate::dialogue::dialogue_facts(&s);
        note(&s, Some(Alarm::Warning));
        assert_eq!((facts().get("alarm.on"), facts().get("alarm.warning")), (Some(&1.0), Some(&1.0)));
        note(&s, Some(Alarm::During));
        assert!(!facts().contains_key("alarm.warning") && facts().contains_key("alarm.during"));
        note(&s, None);
        assert!(facts().is_empty());
        for f in FACTS {
            crate::mind::model::check_input(&format!("alarm.{f}")).unwrap();
        }
        assert!(crate::mind::model::check_input("alarm.maybe").is_err());
    }
}
