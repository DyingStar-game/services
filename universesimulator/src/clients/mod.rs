//! Clients of the services the simulator orchestrates (ADR 0003). Each client is a trait with
//! an HTTP implementation and the in-memory [`fake::FakeWorld`], used by `EXTERNAL_MODE=dry_run`
//! and by the tests.

pub mod fake;
pub mod http;
pub mod live;
pub mod terrain;
pub mod token;
pub mod weather;

use std::sync::Arc;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::config::{Config, ExternalMode};
use crate::error::Result;
use crate::roads::Direction;

// ── Social ───────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PoliticalEntity {
    pub id: Uuid,
    #[serde(rename = "type")]
    pub entity_type: String,
    pub name: String,
    #[serde(default)]
    pub parent_id: Option<Uuid>,
}

/// A company of a power, as `social` creates it (an existing one is left as it is).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorldCompany {
    #[serde(skip)]
    pub ticker: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ceo_title: Option<String>,
    pub parent_id: Option<Uuid>,
    pub political_entity_id: Uuid,
}

/// One office of a political entity, as `social` takes it. The head gets every permission.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Office {
    pub name: String,
    #[serde(default)]
    pub priority: i32,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default)]
    pub is_head: bool,
    /// The office of whoever joins the entity.
    #[serde(default)]
    pub is_default: bool,
}

#[async_trait]
pub trait SocialClient: Send + Sync {
    async fn get_entity(&self, id: Uuid) -> Result<Option<PoliticalEntity>>;
    async fn find_entity_by_name(&self, name: &str) -> Result<Option<PoliticalEntity>>;
    async fn create_entity(&self, entity_type: &str, name: &str, description: Option<&str>) -> Result<PoliticalEntity>;
    async fn set_parent(&self, id: Uuid, parent_id: Option<Uuid>) -> Result<()>;
    /// Gives an entity these offices, unless somebody has changed its own. Whether they were replaced.
    async fn adopt_offices(&self, id: Uuid, offices: &[Office]) -> Result<bool>;
    /// Whether the offices and companies of a whole power are kept for NPCs.
    async fn set_npc_only(&self, id: Uuid, npc_only: bool) -> Result<()>;
    /// The company of the world with this ticker, created without a head when there is none. Its id.
    async fn ensure_company(&self, company: &WorldCompany) -> Result<Uuid>;
    /// Ancestors from the direct parent up to the root.
    async fn ancestors(&self, id: Uuid) -> Result<Vec<PoliticalEntity>>;
    /// Tells a player something (`{type, data}`), while they are online; not delivered is no error.
    async fn notify_player(&self, player: Uuid, notification: &serde_json::Value) -> Result<()>;
    /// Moves [player]'s character standing on [domain] by [amount] (signed, bounded by the service).
    async fn add_standing(&self, player: Uuid, domain: &str, amount: i64) -> Result<()>;
}

// ── Inventory ────────────────────────────────────────────────────────────────

pub const WAREHOUSE: &str = "warehouse";

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct Holder {
    pub holder_type: &'static str,
    pub holder_id: Uuid,
}

impl Holder {
    pub fn warehouse(id: Uuid) -> Self {
        Self { holder_type: WAREHOUSE, holder_id: id }
    }

    pub fn of(kind: &str, id: Uuid) -> Option<Self> {
        let holder_type = match kind {
            "player" => "player",
            "npc" => "npc",
            WAREHOUSE => WAREHOUSE,
            _ => return None,
        };
        Some(Self { holder_type, holder_id: id })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StackView {
    pub good_type: String,
    pub quantity: i64,
    pub held: i64,
    pub available: i64,
}

/// A POI to create in `inventory` (`POST /api/internal/pois`): a point in the frame of the body
/// named by `scene`, owned by `owner_type` / `owner_id`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NewPoi {
    pub owner_type: &'static str,
    pub owner_id: Uuid,
    pub name: String,
    pub scene: String,
    /// The persistence object it stands for, kept in its `metadata.persistence`: `inventory`
    /// takes a `parentId` for another POI only.
    pub persistence_id: Uuid,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub radius_m: f64,
    /// Shown to every player on their chart (a village, a depot). Off: a place of a mission, which
    /// only its holder is shown -- 29 inspection zones were on everybody's chart (playtest 2026-11-11).
    pub public: bool,
}

#[async_trait]
pub trait InventoryClient: Send + Sync {
    /// The stacks of many warehouses, whatever their number; one that holds nothing has none.
    async fn warehouse_stacks(&self, warehouses: &[Uuid]) -> Result<Vec<(Uuid, StackView)>>;
    async fn stack(&self, holder: Holder, good_type: &str) -> Result<Option<StackView>>;
    async fn credit(&self, holder: Holder, good_type: &str, quantity: i64) -> Result<()>;
    /// Fails with upstream 409 `INSUFFICIENT_GOODS` when the available quantity is too low.
    async fn debit(&self, holder: Holder, good_type: &str, quantity: i64) -> Result<()>;
    async fn transfer(&self, from: Holder, to: Holder, good_type: &str, quantity: i64) -> Result<()>;
    /// Reserves goods (`refType: supply_order`) and returns the hold id.
    async fn create_hold(&self, holder: Holder, good_type: &str, quantity: i64, ref_id: &str) -> Result<Uuid>;
    async fn consume_hold(&self, hold_id: Uuid, to: Holder) -> Result<()>;
    async fn release_hold(&self, hold_id: Uuid) -> Result<()>;
    /// Creates a POI; returns the id `inventory` gave it.
    async fn create_poi(&self, poi: &NewPoi) -> Result<Uuid>;
    /// Moves a POI to [x, y, z], its radius [radius_m].
    async fn move_poi(&self, id: Uuid, position: [f64; 3], radius_m: f64) -> Result<()>;
    /// The POI standing for a game object (its `metadata.persistence`), None when there is none.
    async fn find_poi_by_persistence(&self, persistence_id: Uuid) -> Result<Option<Uuid>>;
}

// ── Mission ──────────────────────────────────────────────────────────────────

/// Body of `POST /api/internal/missions` (mission service `createMissionBody`).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NewMission {
    pub title: String,
    pub description: String,
    pub kind: &'static str,
    pub category: &'static str,
    pub issuer_type: &'static str,
    pub issuer_id: Uuid,
    pub rewards: Vec<serde_json::Value>,
    pub escrow: Option<serde_json::Value>,
    pub script_id: String,
    pub objectives: Vec<serde_json::Value>,
    /// false: the mission waits, objectives done, to be turned in at a town hall kiosk.
    pub auto_complete: bool,
    /// In-fiction giver the players see (`{faction, division}`, the game's catalogue slugs): the
    /// federation's company and the division of the job. The issuer stays the federation's political
    /// entity, which pays; without a giver the game showed "politics".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub giver: Option<serde_json::Value>,
    /// The title and description per language (`{en, fr}`): the mission service serves the player's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title_i18n: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description_i18n: Option<serde_json::Value>,
    /// Where the mission shows (`{kind: poi, poiId}`, the player inside one of them); empty = everywhere.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub zones: Vec<serde_json::Value>,
    /// How many players may take it together, sharing its progress (its tier: 1, 3 or 10).
    pub max_assignees: i32,
    /// Hours an assignment has to finish it, from its acceptance (its tier).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assignment_deadline_hours: Option<i32>,
    /// Hours it stays on offer; None: until it is cancelled.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_in_hours: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MissionSummary {
    pub id: Uuid,
    pub status: String,
    #[serde(default)]
    pub script_id: Option<String>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub created_at: Option<time::OffsetDateTime>,
    /// Its reward components as published (`[{type: credits, currency, amount}, ...]`); null when the
    /// mission has none or the answer does not carry them.
    #[serde(default)]
    pub rewards: serde_json::Value,
    /// For a completed mission, how much of it was done in basis points (10 000 = all): a partial
    /// turn-in completes the mission too. Absent from an older mission service: taken as all.
    #[serde(default)]
    pub completion_bp: Option<i64>,
}

impl MissionSummary {
    /// The share of a completed mission that was done, between 0 and 1 (all when not said).
    pub fn completion(&self) -> f64 {
        self.completion_bp.map_or(1.0, |bp| (bp as f64 / 10_000.0).clamp(0.0, 1.0))
    }

    /// The credits the mission pays, None when it pays none (or its rewards were not given): offered
    /// missions are compared on it with what they would be published at now.
    pub fn credits(&self) -> Option<i64> {
        let amounts: Vec<i64> = self
            .rewards
            .as_array()?
            .iter()
            .filter(|r| r["type"] == "credits")
            .filter_map(|r| r["amount"].as_i64())
            .collect();
        (!amounts.is_empty()).then(|| amounts.iter().sum())
    }
}

#[async_trait]
pub trait MissionClient: Send + Sync {
    async fn create(&self, mission: &NewMission) -> Result<MissionSummary>;
    /// Missions of an issuer with a status, newest first, down to `created_after` (all pages
    /// when `None`).
    async fn list(&self, issuer_type: &str, issuer_id: Uuid, status: &str, created_after: Option<time::OffsetDateTime>) -> Result<Vec<MissionSummary>>;
    async fn cancel(&self, id: Uuid) -> Result<()>;
}

/// Upstream error codes meaning the escrow payer cannot pay.
pub const INSUFFICIENT_FUNDS_CODES: &[&str] =
    &["ESCROW_INSUFFICIENT_FUNDS", "INSUFFICIENT_FUNDS", "INSUFFICIENT_BALANCE"];

#[cfg(test)]
mod mission_tests {
    use super::MissionSummary;

    #[test]
    fn a_listed_mission_says_the_credits_it_pays() {
        let listed = |rewards: &str| -> MissionSummary {
            serde_json::from_str(&format!(r#"{{"id": "00000000-0000-0000-0000-000000000001", "status": "available"{rewards}}}"#)).unwrap()
        };
        let paid = listed(r#", "rewards": [{"type": "credits", "currency": "ARES", "amount": 2804}, {"type": "item", "itemId": "x", "quantity": 1}]"#);
        assert_eq!(paid.credits(), Some(2804));
        assert_eq!(listed(r#", "rewards": null"#).credits(), None);
        assert_eq!(listed("").credits(), None, "rewards not given: nothing to compare");
        assert_eq!(listed(r#", "rewards": [{"type": "item", "itemId": "x", "quantity": 1}]"#).credits(), None);
    }

    #[test]
    fn a_completed_mission_says_how_much_of_it_was_done() {
        let listed = |extra: &str| -> MissionSummary {
            serde_json::from_str(&format!(r#"{{"id": "00000000-0000-0000-0000-000000000001", "status": "completed"{extra}}}"#)).unwrap()
        };
        assert_eq!(listed("").completion(), 1.0, "an older mission service: all of it");
        assert_eq!(listed(r#", "completionBp": 7500"#).completion(), 0.75, "turned in at three quarters");
        assert_eq!(listed(r#", "completionBp": 12000"#).completion(), 1.0);
    }
}

// ── Economie ─────────────────────────────────────────────────────────────────

#[async_trait]
pub trait EconomieClient: Send + Sync {
    async fn ensure_political_wallet(&self, entity_id: Uuid) -> Result<()>;
    async fn political_balance(&self, entity_id: Uuid, currency: &str) -> Result<i64>;
    /// What a treasury has: `politics` or `corporation`.
    async fn treasury_balance(&self, holder_type: &str, id: Uuid, currency: &str) -> Result<i64>;
    /// A power sends money of its treasury to another treasury; the same [key] does it once.
    #[allow(clippy::too_many_arguments)]
    async fn fund(&self, power: Uuid, to_type: &str, to: Uuid, amount: i64, currency: &str, key: &str, reference: &str) -> Result<()>;
    async fn set_minting(&self, entity_id: Uuid, allow: bool, ceiling: Option<i64>) -> Result<()>;
    async fn mint(&self, entity_id: Uuid, amount: i64, currency: &str, reason: &str) -> Result<()>;
    /// Takes [amount] out of [entity_id]'s treasury, once per [key]: done already is Ok, a treasury that
    /// cannot pay is the upstream error `INSUFFICIENT_FUNDS`.
    async fn debit_treasury(&self, entity_id: Uuid, amount: i64, currency: &str, key: &str, reference: &str) -> Result<()>;
    /// Credits [player] with [amount], once per [key]: done already is Ok.
    async fn credit_player(&self, player: Uuid, amount: i64, currency: &str, key: &str, reference: &str) -> Result<()>;
    /// Puts [amount] into [entity_id]'s treasury, once per [key]: done already is Ok.
    async fn credit_treasury(&self, entity_id: Uuid, amount: i64, currency: &str, key: &str, reference: &str) -> Result<()>;
    /// What [player] holds in [currency] (0 without an account).
    async fn player_balance(&self, player: Uuid, currency: &str) -> Result<i64>;
    /// Takes [amount] from [player] as a fee, once per [key]: done already is Ok, a player who cannot pay
    /// is the upstream error `INSUFFICIENT_FUNDS` (a balance never goes below zero).
    async fn debit_player(&self, player: Uuid, amount: i64, currency: &str, key: &str, reference: &str) -> Result<()>;
}

// ── Law ──────────────────────────────────────────────────────────────────────

/// Something damaged by a player, for the laws of the place to judge.
#[derive(Debug, Clone, PartialEq)]
pub struct DamageFact {
    /// Once per key: the same one again changes nothing.
    pub key: String,
    pub village: Uuid,
    pub player: Uuid,
    pub object: Uuid,
    pub kind: String,
    /// What the repair cost the power.
    pub cost: i64,
    pub at: time::OffsetDateTime,
}

/// A place a power governs, and the place's own power (its commune): the laws of both apply there.
#[derive(Debug, Clone, PartialEq)]
pub struct GovernedPlace {
    pub id: Uuid,
    pub name: String,
    pub own_power: Uuid,
}

#[async_trait]
pub trait LawClient: Send + Sync {
    /// Says all the places a power governs.
    async fn set_places(&self, authority: Uuid, name: &str, places: &[GovernedPlace]) -> Result<()>;
    async fn report_damage(&self, fact: &DamageFact) -> Result<()>;
}

// ── Persistence ──────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PoiSnapshot {
    pub object_type: String,
    pub name: String,
    pub scenename: Option<String>,
    pub position: Option<[f64; 3]>,
}

/// A persistence object with its raw `object_data`.
#[derive(Debug, Clone)]
pub struct PoiItem {
    pub uuid: Uuid,
    pub object_type: String,
    pub data: serde_json::Value,
}

impl PoiItem {
    pub fn snapshot(&self) -> PoiSnapshot {
        let d = &self.data;
        let position = d["position"].as_object().and_then(|p| {
            Some([p.get("x")?.as_f64()?, p.get("y")?.as_f64()?, p.get("z")?.as_f64()?])
        });
        PoiSnapshot {
            name: d["name"].as_str().map(str::to_string).unwrap_or_else(|| self.object_type.clone()),
            scenename: d["scenename"].as_str().map(str::to_string),
            object_type: self.object_type.clone(),
            position,
        }
    }

    /// A UUID-valued field of `object_data` (e.g. `poi_uuid`, `parent_id`).
    pub fn uuid_field(&self, key: &str) -> Option<Uuid> {
        self.data[key].as_str().and_then(|s| Uuid::parse_str(s).ok())
    }
}

#[async_trait]
pub trait PersistenceClient: Send + Sync {
    async fn get_item(&self, uuid: Uuid) -> Result<Option<PoiSnapshot>>;
    /// Every object of a type under a parent (all pages).
    async fn list_items(&self, object_type: &str, parent_id: Uuid) -> Result<Vec<PoiItem>>;
    /// The planet whose scene is [internal_name] (`tarsis_3`), None when the world holds none: each
    /// environment gives its planets its own uuids, their scenes are the same everywhere.
    async fn find_planet(&self, internal_name: &str) -> Result<Option<Uuid>>;
    /// Makes an object of the game.
    async fn create_item(&self, item: &PoiItem) -> Result<()>;
}

/// The persistence type of a planet (and of a moon).
pub const PLANET_TYPE: &str = "planet";

/// The name of a scene as the world files say it: `scenes/systems/tarsis/tarsis_3.tscn` is `tarsis_3`.
pub fn scene_name(scenename: &str) -> &str {
    let file = scenename.rsplit(['/', '\\']).next().unwrap_or(scenename);
    file.strip_suffix(".tscn").unwrap_or(file)
}

// ── Terrain ──────────────────────────────────────────────────────────────────

/// The ground the game publishes; `ground` is a body's internal name (`tarsis_3`).
#[async_trait]
pub trait TerrainClient: Send + Sync {
    /// Version of the roads of a body; None when none are published, or without a terrain service.
    async fn roads_version(&self, ground: &str) -> Result<Option<String>>;
    /// The pieces of road around some places; no railway.
    async fn roads_near(&self, ground: &str, places: &[Direction]) -> Result<Vec<Vec<Direction>>>;
}

// ── Weather ──────────────────────────────────────────────────────────────────

#[async_trait]
pub trait WeatherClient: Send + Sync {
    /// Metres a second to the east and to the north at a place of a body (degrees, as the game counts them); None
    /// where there is no air.
    async fn wind(&self, body: Uuid, lat: f64, lon: f64) -> Result<Option<[f64; 2]>>;
}

// ── Bundle ───────────────────────────────────────────────────────────────────

#[derive(Clone)]
pub struct Clients {
    pub social: Arc<dyn SocialClient>,
    pub inventory: Arc<dyn InventoryClient>,
    pub mission: Arc<dyn MissionClient>,
    pub economie: Arc<dyn EconomieClient>,
    pub persistence: Arc<dyn PersistenceClient>,
    pub law: Arc<dyn LawClient>,
    pub terrain: Arc<dyn TerrainClient>,
    pub weather: Arc<dyn WeatherClient>,
}

impl Clients {
    pub fn from_config(cfg: &Config) -> Self {
        match cfg.external_mode {
            ExternalMode::Live => live::build(cfg),
            ExternalMode::DryRun => Self::from_fake(Arc::new(fake::FakeWorld::permissive())),
        }
    }

    pub fn from_fake(world: Arc<fake::FakeWorld>) -> Self {
        Self {
            social: world.clone(),
            inventory: world.clone(),
            mission: world.clone(),
            economie: world.clone(),
            persistence: world.clone(),
            law: world.clone(),
            terrain: world.clone(),
            weather: world,
        }
    }
}
