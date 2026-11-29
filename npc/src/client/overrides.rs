//! What an operator sets by hand for one NPC over what its role makes of it
//! (`roles.yaml`): its hours, its actions, its places, the timing and config of
//! its actions. Kept by the client that plays it (`store::overrides`), applied
//! each time its role is taken, and right away while it plays. Its role, its
//! village and its storekeeper slot are its assignment, set apart
//! (`store::set_assignment`).

use serde_json::{json, Map, Value};

use crate::{
    error::{NpcError, Result},
    roles::RoleFields,
};

/// The fields an override may set, as the admin panel names them.
pub const KEYS: [&str; 8] = [
    "schedulePattern",
    "actionProfile",
    "placeWhereWork",
    "home",
    "mealPlace",
    "mandatoryPlace",
    "actionTiming",
    "actionConfig",
];

/// `fields` with what was set by hand over them. `actionConfig` and
/// `actionTiming` are merged action by action.
pub fn apply(f: &mut RoleFields, o: &Map<String, Value>) {
    let place = |v: &Value| (!v.is_null()).then(|| v.clone());
    for (k, v) in o {
        match k.as_str() {
            "schedulePattern" => f.schedule = v.as_str().map(str::to_string),
            "actionProfile" => {
                if let Some(a) = v.as_array() {
                    f.action_profile = a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect();
                }
            }
            "placeWhereWork" => f.place_where_work = place(v),
            "home" => f.home = place(v),
            "mealPlace" => f.meal_place = place(v),
            "mandatoryPlace" => f.mandatory_place = place(v),
            "actionTiming" => merge_blocks(&mut f.action_timing, v),
            "actionConfig" => merge_blocks(&mut f.action_config, v),
            _ => {}
        }
    }
}

fn merge_blocks(into: &mut Value, over: &Value) {
    let (Some(into), Some(over)) = (into.as_object_mut(), over.as_object()) else { return };
    for (action, block) in over {
        into.insert(action.clone(), block.clone());
    }
}

/// `current` with `patch` applied: a field given sets it, `null` takes it back
/// to its role. Refuses unknown fields and malformed values.
pub fn patched(current: &Map<String, Value>, patch: &Map<String, Value>) -> Result<Map<String, Value>> {
    let mut out = current.clone();
    for (k, v) in patch {
        if !KEYS.contains(&k.as_str()) {
            return Err(NpcError::BadRequest(format!("'{k}' cannot be set by hand (expected one of {KEYS:?})")));
        }
        if v.is_null() {
            out.remove(k);
            continue;
        }
        let ok = match k.as_str() {
            "schedulePattern" => v.is_string(),
            "actionProfile" => v.as_array().is_some_and(|a| a.iter().all(Value::is_string)),
            "actionTiming" | "actionConfig" => v.as_object().is_some_and(|o| o.values().all(Value::is_object)),
            _ => v.get("uuid").is_some_and(Value::is_string) && v.get("position").is_some_and(Value::is_object),
        };
        if !ok {
            return Err(NpcError::BadRequest(format!("'{k}' is malformed")));
        }
        out.insert(k.clone(), v.clone());
    }
    Ok(out)
}

/// What the NPC is made of, as the admin panel shows it.
pub fn effective(f: &RoleFields) -> Value {
    json!({
        "role": f.role,
        "villageCode": f.village,
        "storekeeperSlot": f.slot,
        "schedulePattern": f.schedule,
        "actionProfile": f.action_profile,
        "placeWhereWork": f.place_where_work,
        "home": f.home,
        "mealPlace": f.meal_place,
        "mandatoryPlace": f.mandatory_place,
        "actionTiming": f.action_timing,
        "actionConfig": f.action_config,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields() -> RoleFields {
        RoleFields {
            role: "villager",
            village: Some("M0001".into()),
            slot: None,
            schedule: Some("equipe_1".into()),
            action_profile: vec!["go_home".into()],
            place_where_work: None,
            meal_place: None,
            mandatory_place: None,
            home: None,
            action_timing: json!({}),
            action_config: json!({ "take_a_walk": { "radius_m": 50 }, "go_home": {} }),
        }
    }

    #[test]
    fn set_by_hand_over_the_role() {
        let place = json!({ "uuid": "d1", "position": { "x": 1.0, "y": 0.0, "z": 2.0 } });
        let patch = json!({
            "schedulePattern": "night",
            "home": place,
            "actionConfig": { "take_a_walk": { "radius_m": 10 } },
        });
        let o = patched(&Map::new(), patch.as_object().unwrap()).unwrap();
        let mut f = fields();
        apply(&mut f, &o);
        assert_eq!(f.schedule.as_deref(), Some("night"));
        assert_eq!(f.home, Some(place));
        assert_eq!(f.action_config, json!({ "take_a_walk": { "radius_m": 10 }, "go_home": {} }), "merged by action");
        assert_eq!(f.action_profile, ["go_home"], "untouched");

        // `null`: back to its role.
        let back = patched(&o, json!({ "home": null }).as_object().unwrap()).unwrap();
        assert!(!back.contains_key("home") && back.contains_key("schedulePattern"));
    }

    #[test]
    fn refuses_what_is_not_set_by_hand() {
        let bad = |v: Value| patched(&Map::new(), v.as_object().unwrap()).is_err();
        assert!(bad(json!({ "role": "storekeeper" })), "its assignment, apart");
        assert!(bad(json!({ "actionProfile": "go_home" })));
        assert!(bad(json!({ "home": { "uuid": "d1" } })), "a place has a position");
        assert!(bad(json!({ "actionConfig": { "take_a_walk": 3 } })));
    }
}
