//! Taking over the NPCs of the service of `develop`, once: their roles,
//! villages, storekeeper slots, shifts and places, the shift patterns and the
//! villages' warehouses the admin panel had set (`db::legacy`, migration 0009).
//! The cluster client asks the gateway's HTTP side for them at start, keeps
//! them in its own store, then has them dropped. Any other client is told
//! there is nothing (403), and nothing is asked again once dropped (204).

use serde::Deserialize;
use serde_json::{Map, Value};
use tracing::{info, warn};
use uuid::Uuid;

use super::{
    overrides,
    store::{Assignment, Store},
    ClientConfig,
};
use crate::error::{NpcError, Result};

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Legacy {
    #[serde(default)]
    pub npcs: Vec<LegacyNpc>,
    #[serde(default)]
    pub patterns: Vec<LegacyPattern>,
    #[serde(default)]
    pub activity_actions: Vec<LegacyActivity>,
    #[serde(default)]
    pub workplaces: Vec<LegacyWorkplace>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyNpc {
    pub npc_id: Uuid,
    pub role: String,
    #[serde(default)]
    pub role_locked: bool,
    pub village: Option<String>,
    pub slot: Option<u8>,
    pub schedule_pattern: Option<String>,
    #[serde(default)]
    pub action_profile: Vec<String>,
    pub place_where_work: Option<Value>,
    pub home: Option<Value>,
    #[serde(default)]
    pub action_timing: Value,
    #[serde(default)]
    pub action_config: Value,
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyPattern {
    pub name: String,
    pub description: Option<String>,
    pub days: Vec<String>,
    #[serde(default)]
    pub source: Option<String>,
    pub updated_by: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct LegacyActivity {
    pub activity: String,
    #[serde(default)]
    pub actions: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyWorkplace {
    pub village: String,
    pub warehouse_id: Uuid,
    pub warehouse_code: Option<String>,
    pub scenename: Option<String>,
    pub updated_by: Option<String>,
}

/// What was taken over.
#[derive(Debug, Default, PartialEq)]
pub struct Report {
    pub assigned: usize,
    pub configured: usize,
    pub paused: usize,
    pub patterns: usize,
    pub workplaces: usize,
}

const BY: &str = "migration";

/// The gateway's HTTP address for `/gateway/legacy`, from its control URL
/// (`ws://host:port/gateway/control`). WebTransport (`https://`, UDP) has none.
fn legacy_url(cfg: &ClientConfig) -> Option<String> {
    if let Some(h) = &cfg.gateway_http {
        return Some(format!("{h}/gateway/legacy"));
    }
    cfg.gateway_urls.iter().find_map(|u| {
        let (scheme, rest) = u.split_once("://")?;
        let http = match scheme {
            "ws" => "http",
            "wss" => "https",
            _ => return None,
        };
        let host = rest.split('/').next()?;
        Some(format!("{http}://{host}/gateway/legacy"))
    })
}

/// Take over what the service left, if anything is left and this client is the
/// cluster's. Never fatal: a failure is said, and tried again at the next start.
pub async fn take_over(cfg: &ClientConfig, store: &Store) {
    if cfg.roles.is_none() {
        return;
    }
    let Some(url) = legacy_url(cfg) else { return };
    match fetch_and_keep(cfg, store, &url).await {
        Ok(Some(r)) => info!(?r, "the service's NPCs taken over"),
        Ok(None) => {}
        Err(e) => warn!(error = %e, "the service's NPCs not taken over yet; tried again at the next start"),
    }
}

async fn fetch_and_keep(cfg: &ClientConfig, store: &Store, url: &str) -> Result<Option<Report>> {
    let http = reqwest::Client::new();
    let err = |e: reqwest::Error| NpcError::Config(format!("{url}: {e}"));
    let r = http.get(url).bearer_auth(&cfg.key).send().await.map_err(err)?;
    match r.status().as_u16() {
        200 => {}
        // Nothing left, or not the cluster's client: nothing to do.
        204 | 403 | 404 => return Ok(None),
        s => return Err(NpcError::Config(format!("{url}: {s}"))),
    }
    let legacy: Legacy = r.json().await.map_err(err)?;
    let report = keep(cfg, store, &legacy).await?;
    let done = http.delete(url).bearer_auth(&cfg.key).send().await.map_err(err)?;
    if !done.status().is_success() {
        return Err(NpcError::Config(format!("{url}: {} when dropping", done.status())));
    }
    Ok(Some(report))
}

/// Keep it in the store, as the admin panel would have set it here. Idempotent:
/// taken over again after a failed drop, it gives the same.
pub async fn keep(cfg: &ClientConfig, store: &Store, l: &Legacy) -> Result<Report> {
    let mut report = Report::default();
    for w in &l.workplaces {
        store
            .set_workplace(
                &w.village,
                w.warehouse_id,
                w.warehouse_code.as_deref(),
                w.scenename.as_deref(),
                Some(w.updated_by.as_deref().unwrap_or(BY)),
            )
            .await?;
        report.workplaces += 1;
    }
    // Only the patterns the admin panel had changed: the others are the file's.
    let patterns: Vec<_> = l
        .patterns
        .iter()
        .filter(|p| p.source.as_deref() == Some("panel"))
        .map(|p| (p.name.clone(), p.description.clone(), p.days.clone(), p.updated_by.clone()))
        .collect();
    let activities: Vec<_> = l.activity_actions.iter().map(|a| (a.activity.clone(), a.actions.clone())).collect();
    report.patterns = super::operator::take_over_patterns(store, &cfg.schedules, &patterns, &activities).await?;

    let workplaces = store.workplaces().await?;
    for n in &l.npcs {
        if !n.enabled {
            store.set_paused(n.npc_id, true).await?;
            report.paused += 1;
        }
        let role = match n.role.as_str() {
            "storekeeper" => "storekeeper",
            "villager" | "custom" => "villager",
            // `unassigned`: this client gives it a role, as the service would have.
            _ => continue,
        };
        let slot = if role == "storekeeper" { n.slot } else { None };
        let place_depot = n.place_where_work.as_ref().and_then(|p| p["uuid"].as_str()).map(str::to_string);
        let wp = n.village.as_deref().and_then(|v| workplaces.iter().find(|w| w.village_code == v));
        let a = Assignment {
            role: role.into(),
            village: n.village.clone(),
            slot,
            depot: if role == "storekeeper" { wp.map(|w| w.warehouse_id.to_string()).or(place_depot) } else { None },
            depot_scene: if role == "storekeeper" { wp.and_then(|w| w.scenename.clone()) } else { None },
        };
        if role == "storekeeper" && (a.slot.is_none() || a.depot.is_none() || a.village.is_none()) {
            warn!(npc = %n.npc_id, "former storekeeper without its slot, village or depot: given a role again");
            continue;
        }
        match store.set_assignment(n.npc_id, &a).await {
            Ok(()) => report.assigned += 1,
            Err(e) => {
                warn!(npc = %n.npc_id, error = %e, "former role not taken over: given a role again");
                continue;
            }
        }
        // Set by hand on the service (locked, or a role of its own): kept as such.
        if n.role_locked || n.role == "custom" {
            let fields = hand_set(n);
            match overrides::patched(&Map::new(), &fields) {
                Ok(f) => {
                    store.set_overrides(n.npc_id, &f, Some(BY)).await?;
                    report.configured += 1;
                }
                Err(e) => warn!(npc = %n.npc_id, error = %e, "former settings by hand not taken over"),
            }
        }
    }
    Ok(report)
}

/// What an operator had set by hand, without what the game does not have
/// (meals, mandatory activities, actions no longer known).
fn hand_set(n: &LegacyNpc) -> Map<String, Value> {
    let mut f = Map::new();
    if let Some(p) = &n.schedule_pattern {
        f.insert("schedulePattern".into(), Value::String(p.clone()));
    }
    let profile: Vec<Value> = n
        .action_profile
        .iter()
        .filter(|a| crate::actions::registry::known(a))
        .map(|a| Value::String(a.clone()))
        .collect();
    if !profile.is_empty() {
        f.insert("actionProfile".into(), Value::Array(profile));
    }
    for (key, v) in [("placeWhereWork", &n.place_where_work), ("home", &n.home)] {
        if let Some(v) = v.as_ref().filter(|v| !v.is_null()) {
            f.insert(key.into(), v.clone());
        }
    }
    let known_blocks = |v: &Value| -> Option<Value> {
        let o: Map<String, Value> = v
            .as_object()?
            .iter()
            .filter(|(k, b)| b.is_object() && (crate::actions::registry::known(k) || *k == "llm" || *k == "goap"))
            .map(|(k, b)| (k.clone(), b.clone()))
            .collect();
        (!o.is_empty()).then_some(Value::Object(o))
    };
    if let Some(t) = known_blocks(&n.action_timing) {
        f.insert("actionTiming".into(), t);
    }
    if let Some(c) = known_blocks(&n.action_config) {
        f.insert("actionConfig".into(), c);
    }
    f
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn its_http_address_comes_from_its_websocket_one() {
        let mut cfg = ClientConfig::reaching(vec!["https://npc.x:30102/gateway/control".into()], String::new(), false);
        assert_eq!(legacy_url(&cfg), None, "WebTransport has no HTTP side");
        // Said outright, it needs no WebSocket address to be found from.
        cfg.gateway_http = Some("http://service-npc:9400".into());
        assert_eq!(legacy_url(&cfg).as_deref(), Some("http://service-npc:9400/gateway/legacy"));
        cfg.gateway_http = None;
        cfg.gateway_urls.push("ws://service-npc:9400/gateway/control".into());
        assert_eq!(legacy_url(&cfg).as_deref(), Some("http://service-npc:9400/gateway/legacy"));
    }

    #[tokio::test]
    async fn the_services_npcs_are_kept_as_the_panel_had_set_them() {
        let dir = std::env::temp_dir().join(format!("npc-legacy-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let schedules = dir.join("schedules.yaml");
        std::fs::write(&schedules, "schedules:\n  storekeeper_1:\n    days: [\"T........................\"]\n")
            .unwrap();
        let mut cfg = ClientConfig::reaching(vec![], String::new(), false);
        cfg.schedules = schedules;
        let store = Store::in_memory().await.unwrap();
        let (keeper, villager, locked, off, unassigned) =
            (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let depot = Uuid::new_v4();
        let place =
            json!({ "uuid": depot.to_string(), "planet": "Tarsis", "position": { "x": 1.0, "y": 0.0, "z": 2.0 } });
        let legacy: Legacy = serde_json::from_value(json!({
            "npcs": [
                { "npcId": keeper, "role": "storekeeper", "village": "M0001", "slot": 1, "schedulePattern": "storekeeper_1",
                  "actionProfile": ["going_to_work", "go_to_meal"], "placeWhereWork": place, "enabled": true },
                { "npcId": villager, "role": "villager", "village": "M0001", "enabled": true },
                { "npcId": locked, "role": "villager", "roleLocked": true, "village": "M0001", "schedulePattern": "night",
                  "actionProfile": ["take_a_walk", "mandatory_activity"],
                  "actionConfig": { "take_a_walk": { "radius_m": 10 }, "drive_to_factory": { "destination": "F1" } },
                  "enabled": true },
                { "npcId": off, "role": "villager", "enabled": false },
                { "npcId": unassigned, "role": "unassigned", "enabled": true },
            ],
            "patterns": [
                { "name": "night", "days": ["tTTTTaar................."], "source": "panel", "updatedBy": "alice" },
                { "name": "storekeeper_1", "days": ["TTTTT...................."], "source": "import" },
            ],
            "activityActions": [
                { "activity": "transmission", "actions": ["depot_store_item", "drive_to_factory"] },
                { "activity": "meal", "actions": ["go_to_meal"] },
            ],
            "workplaces": [{ "village": "M0001", "warehouseId": depot, "warehouseCode": "W1", "scenename": "cargo_depot.tscn" }],
        }))
        .unwrap();

        let r = keep(&cfg, &store, &legacy).await.unwrap();
        assert_eq!(r, Report { assigned: 4, configured: 1, paused: 1, patterns: 1, workplaces: 1 });
        let k = store.assignment(keeper).await.unwrap().unwrap();
        assert_eq!((k.role.as_str(), k.slot, k.depot), ("storekeeper", Some(1), Some(depot.to_string())));
        assert_eq!(k.depot_scene.as_deref(), Some("cargo_depot.tscn"));
        assert_eq!(store.assignment(villager).await.unwrap().unwrap().role, "villager");
        assert!(store.assignment(unassigned).await.unwrap().is_none(), "this client gives it a role");
        assert!(store.paused().await.unwrap().contains(&off));

        // By hand: kept, without what the game does not have.
        let o = store.overrides().await.unwrap();
        assert_eq!(o.len(), 1);
        let f = &o[&locked];
        assert_eq!(f["schedulePattern"], "night");
        assert_eq!(f["actionProfile"], json!(["take_a_walk"]));
        assert_eq!(f["actionConfig"], json!({ "take_a_walk": { "radius_m": 10 } }));

        // The panel's pattern, in this client's letters; the file's left alone.
        let kept = super::super::operator::kept_schedule(&store).await.unwrap().unwrap();
        assert_eq!(kept.schedules["night"].days, ["TTTTT...................."]);
        assert_eq!(kept.schedules["storekeeper_1"].days, ["T........................"]);
        let acts = kept.activity_actions.unwrap();
        assert_eq!(acts["work"], ["depot_store_item"], "a handover was work; unknown actions left out");
        assert!(!acts.contains_key("meal"));

        // Again (a drop that failed): the same.
        let again = keep(&cfg, &store, &legacy).await.unwrap();
        assert_eq!(again.assigned, 4);
    }
}
