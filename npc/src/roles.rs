//! Role templates (`config/roles.yaml`): what an NPC becomes when it is
//! assigned automatically at its first spawn — one of the five storekeepers of
//! its village, or a villager.

use std::collections::HashMap;

use serde::Deserialize;
use serde_json::{json, Map, Value};
use uuid::Uuid;

use crate::{
    error::{NpcError, Result},
    horizon::messages::Vec3,
    npc::spec::NpcSpec,
};

/// Per-action config blocks of [`NpcSpec`] of a role (`action_config`).
pub const ACTION_CONFIG_KEYS: [&str; 6] =
    ["depot_store_reception_to_temp_area", "depot_store_item", "take_a_walk", "drive_to_factory", "goap", "llm"];

/// What a spec is built from: a role a client gave.
pub struct SpecParts<'a> {
    pub uuid: &'a str,
    pub name: &'a str,
    pub action_profile: &'a [String],
    pub schedule: Option<&'a str>,
    pub place_where_work: Option<&'a Value>,
    pub home: Option<&'a Value>,
    pub meal_place: Option<&'a Value>,
    pub mandatory_place: Option<&'a Value>,
    pub action_timing: &'a Value,
    /// Per-action blocks, and `llm`.
    pub action_config: &'a Value,
}

/// The spec of an NPC in a role.
pub fn build_spec(p: SpecParts<'_>) -> Result<NpcSpec> {
    let mut obj = match p.action_config {
        Value::Object(m) => m.clone(),
        Value::Null => Map::new(),
        _ => return Err(NpcError::BadRequest("actionConfig must be an object".into())),
    };
    if let Some(k) = obj.keys().find(|k| !ACTION_CONFIG_KEYS.contains(&k.as_str())) {
        return Err(NpcError::BadRequest(format!(
            "unknown actionConfig key '{k}' (expected one of {ACTION_CONFIG_KEYS:?})"
        )));
    }
    let place = |p: Option<&Value>| p.cloned().unwrap_or(Value::Null);
    obj.insert("name".into(), json!(p.name));
    obj.insert("uuid".into(), json!(p.uuid));
    obj.insert("action_profile".into(), json!(p.action_profile));
    obj.insert("schedule".into(), json!(p.schedule));
    obj.insert("place_where_work".into(), place(p.place_where_work));
    obj.insert("home".into(), place(p.home));
    obj.insert("meal_place".into(), place(p.meal_place));
    obj.insert("mandatory_place".into(), place(p.mandatory_place));
    obj.insert("action_timing".into(), p.action_timing.clone());
    let spec: NpcSpec = serde_json::from_value(Value::Object(obj))
        .map_err(|e| NpcError::BadRequest(format!("invalid NPC configuration: {e}")))?;
    if let Some(llm) = &spec.llm {
        llm.validate().map_err(|e| NpcError::BadRequest(format!("invalid llm configuration: {e}")))?;
    }
    Ok(spec)
}

#[derive(Debug, Clone, Deserialize)]
pub struct RoleTemplates {
    pub storekeeper: StorekeeperTemplate,
    pub villager: VillagerTemplate,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StorekeeperTemplate {
    pub slots: u8,
    /// Pattern name; `{slot}` is replaced by 1..=slots.
    pub schedule: String,
    pub action_profile: Vec<String>,
    #[serde(default)]
    pub action_config: Value,
    /// Depot-local positions per slot, keyed by depot scene (`default` otherwise).
    pub layouts: HashMap<String, SlotLayout>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SlotLayout {
    pub work: Vec<Vec3>,
    #[serde(default)]
    pub meal: Vec<Vec3>,
    #[serde(default)]
    pub mandatory: Vec<Vec3>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct VillagerTemplate {
    #[serde(default)]
    pub schedule: Option<String>,
    pub action_profile: Vec<String>,
    #[serde(default)]
    pub action_config: Value,
}

/// The depot a storekeeper works at.
pub struct Depot<'a> {
    pub id: Uuid,
    pub scenename: Option<&'a str>,
    pub planet: &'a str,
}

impl RoleTemplates {
    pub fn load(path: &str) -> Result<Self> {
        let text = std::fs::read_to_string(path)?;
        let t: Self = serde_yaml::from_str(&text)?;
        if !t.storekeeper.layouts.contains_key("default") {
            return Err(NpcError::Config(format!("{path}: storekeeper.layouts needs a `default` entry")));
        }
        for (scene, l) in &t.storekeeper.layouts {
            if l.work.len() < t.storekeeper.slots as usize {
                return Err(NpcError::Config(format!(
                    "{path}: layout '{scene}' has {} work positions for {} slots",
                    l.work.len(),
                    t.storekeeper.slots
                )));
            }
        }
        Ok(t)
    }

    pub fn storekeeper_slots(&self) -> u8 {
        self.storekeeper.slots
    }

    /// Pattern of storekeeper `slot`.
    pub fn storekeeper_schedule(&self, slot: u8) -> String {
        self.storekeeper.schedule.replace("{slot}", &slot.to_string())
    }

    /// What storekeeper `slot` of `village`, working at `depot`, is made of.
    /// `schedule` is the pattern to use (`None` when it does not exist).
    pub fn storekeeper(&self, village: &str, slot: u8, depot: &Depot<'_>, schedule: Option<String>) -> RoleFields {
        let t = &self.storekeeper;
        let layout = depot
            .scenename
            .and_then(|s| t.layouts.get(s).or_else(|| t.layouts.get(file_name(s))))
            .unwrap_or_else(|| &t.layouts["default"]);
        let i = (slot as usize).saturating_sub(1);
        let place = |positions: &Vec<Vec3>| {
            positions.get(i).map(|p| json!({ "uuid": depot.id.to_string(), "planet": depot.planet, "position": p }))
        };
        RoleFields {
            role: "storekeeper",
            village: Some(village.to_string()),
            slot: Some(slot),
            schedule,
            action_profile: t.action_profile.clone(),
            place_where_work: place(&layout.work),
            meal_place: place(&layout.meal),
            mandatory_place: place(&layout.mandatory),
            home: None,
            action_timing: json!({}),
            action_config: object_or_empty(&t.action_config),
        }
    }

    /// What a villager (of `village`, if known) is made of.
    pub fn villager(&self, village: Option<&str>, schedule: Option<String>) -> RoleFields {
        let t = &self.villager;
        RoleFields {
            role: "villager",
            village: village.map(str::to_string),
            slot: None,
            schedule,
            action_profile: t.action_profile.clone(),
            place_where_work: None,
            meal_place: None,
            mandatory_place: None,
            home: None,
            action_timing: json!({}),
            action_config: object_or_empty(&t.action_config),
        }
    }
}

/// What a role makes of an NPC, kept in the store of the client that plays it.
#[derive(Debug, Clone, PartialEq)]
pub struct RoleFields {
    pub role: &'static str,
    pub village: Option<String>,
    pub slot: Option<u8>,
    pub schedule: Option<String>,
    pub action_profile: Vec<String>,
    pub place_where_work: Option<Value>,
    pub meal_place: Option<Value>,
    pub mandatory_place: Option<Value>,
    /// Its home, when set by hand (else the one it remembers in game).
    pub home: Option<Value>,
    pub action_timing: Value,
    pub action_config: Value,
}

impl RoleFields {
    /// The spec of NPC `uuid` called `name` in this role.
    pub fn to_spec(&self, uuid: &str, name: &str) -> Result<NpcSpec> {
        build_spec(SpecParts {
            uuid,
            name,
            action_profile: &self.action_profile,
            schedule: self.schedule.as_deref(),
            place_where_work: self.place_where_work.as_ref(),
            home: self.home.as_ref(),
            meal_place: self.meal_place.as_ref(),
            mandatory_place: self.mandatory_place.as_ref(),
            action_timing: &self.action_timing,
            action_config: &self.action_config,
        })
    }
}

fn object_or_empty(v: &Value) -> Value {
    if v.is_object() {
        v.clone()
    } else {
        json!({})
    }
}

/// `res://scenes/depot/cargo_depot.tscn` → `cargo_depot.tscn`.
fn file_name(scene: &str) -> &str {
    scene.rsplit('/').next().unwrap_or(scene)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn templates() -> RoleTemplates {
        RoleTemplates::load("config/roles.yaml").unwrap()
    }

    #[test]
    fn shipped_templates_load() {
        let t = templates();
        assert_eq!(t.storekeeper_slots(), 5);
        assert_eq!(t.storekeeper_schedule(3), "storekeeper_3");
    }

    #[test]
    fn storekeeper_gets_slot_positions_on_the_depot() {
        let t = templates();
        let depot_id = Uuid::new_v4();
        let depot = Depot { id: depot_id, scenename: Some("res://x/unknown.tscn"), planet: "tarsis_3" };
        let f = t.storekeeper("M0012", 2, &depot, Some("storekeeper_2".into()));
        assert_eq!((f.role, f.slot, f.village.as_deref()), ("storekeeper", Some(2), Some("M0012")));
        let spec = f.to_spec(&Uuid::new_v4().to_string(), "Jean Caisse").unwrap();
        let work = spec.place_where_work.unwrap();
        assert_eq!(work.uuid, depot_id.to_string());
        assert_eq!(work.planet.as_deref(), Some("tarsis_3"));
        assert_eq!(work.position.z, 6.913);
        assert_eq!(spec.meal_place.unwrap().position.z, 88.602);
        assert_eq!(spec.schedule.as_deref(), Some("storekeeper_2"));
        assert!(spec.action_profile.contains(&"depot_store_item".to_string()));
        assert_eq!(spec.depot_store_reception_to_temp_area.unwrap().boxes_type_allowed, ["hauling_box.tscn"]);
    }

    #[test]
    fn a_villager_walks_and_works_nowhere() {
        let t = templates();
        let spec = t.villager(Some("M0012"), None).to_spec("v-1", "Vic").unwrap();
        assert!(spec.place_where_work.is_none());
        assert!(spec.take_a_walk.is_some());
        assert!(spec.depot_store_item.is_none());
        assert_eq!(spec.name.as_deref(), Some("Vic"));
    }

    #[test]
    fn a_spec_refuses_unknown_config_and_bad_places() {
        let parts = |cfg: &Value, work: Option<&Value>| {
            build_spec(SpecParts {
                uuid: "x",
                name: "X",
                action_profile: &[],
                schedule: None,
                place_where_work: work,
                home: None,
                meal_place: None,
                mandatory_place: None,
                action_timing: &json!({}),
                action_config: cfg,
            })
        };
        assert!(parts(&json!({"fly": {}}), None).is_err());
        assert!(parts(&json!({}), Some(&json!({"uuid": "x"}))).is_err(), "position is required");
        assert!(parts(&json!({"llm": {"tools": ["fly"]}}), None).is_err(), "unknown tool");
        assert_eq!(
            parts(&json!({"llm": {"model": "q", "tools": ["say"]}}), None).unwrap().llm.unwrap().model.as_deref(),
            Some("q")
        );
    }
}
