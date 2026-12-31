//! Idempotent bootstrap of a federation's world from persistence (ADR 0005, 0013).
//!
//! Every `poi_village` under the federation's planet that has at least one `cargo_depot`
//! attached (field `poi_uuid` of the depot's object_data) becomes a village: a commune in
//! social under the federation, and a node of the route graph. Its warehouses are its
//! cargo_depots. Policies, flows, capacities and mineral sources come from profiles (defaults,
//! per village type, per village); routes link each village to its nearest neighbours.
//! Re-running the import never overwrites what an admin changed, except explicit per-village
//! overrides of the world file.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};
use tracing::{info, warn};
use uuid::Uuid;

use crate::clients::{Holder, Office, PoiItem, PoliticalEntity, WorldCompany};
use crate::db::{catalog::{self, Federation, FederationInput, Resource, ResourceInput}, history, world::{self, CachedEntity, FlowInput, MineralSourceInput, PoiCache, VillageInput, VillagePolicy}};
use crate::error::{AppError, Result};
use crate::population::Settings;
use crate::roads;
use crate::state::AppState;

/// Persistence object types.
pub const VILLAGE_TYPE: &str = "poi_village";
pub const DEPOT_TYPE: &str = "cargo_depot";
/// Field of a cargo_depot's object_data naming its village.
pub const DEPOT_VILLAGE_FIELD: &str = "poi_uuid";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorldFile {
    pub federation: FederationFile,
    /// The size of the whole economy: every quantity of the villages' profiles (thresholds and
    /// targets, flows, capacities, initial stocks, mineral sources) is multiplied by it at import.
    /// One knob to make the world richer or poorer (25: a factory of 1000 people burns 100 kg of
    /// ingots an hour); the mission tiers stay in absolute quantities (simulation::tiers).
    #[serde(default = "one")]
    pub economy_scale: f64,
    #[serde(default)]
    pub resources: Vec<ResourceInput>,
    #[serde(default)]
    pub villages: VillagesFile,
    #[serde(default)]
    pub routes: RoutesFile,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FederationFile {
    /// Federation settings (`politicalEntityId` is filled by the import; `planetPoiUuid` is
    /// required).
    #[serde(flatten)]
    pub settings: FederationInput,
    /// Minted once when the treasury is empty.
    #[serde(default)]
    pub initial_treasury: i64,
    /// The offices of this power, by level of political entity (`commune`, `federation`…): each people names its own
    /// (a mayor here, a « directeur de site » there). A level left out keeps social's usual ones, and an entity whose
    /// offices somebody has changed keeps them.
    #[serde(default)]
    pub offices: BTreeMap<String, Vec<Office>>,
    /// Its companies, a holding before its subsidiaries: corporations in social, their head vacant.
    #[serde(default)]
    pub companies: Vec<CompanyFile>,
    /// Its offices and companies are held by NPCs alone: no player gets one.
    #[serde(default)]
    pub npc_only: bool,
    /// The offices of a village its citizens hold, by the titles of `offices.commune`.
    #[serde(default)]
    pub citizen_offices: Vec<String>,
    /// Settings of the population (`population::settings`) for its villages, unless somebody has set them since.
    #[serde(default)]
    pub population: PopulationFile,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PopulationFile {
    #[serde(default)]
    pub defaults: BTreeMap<String, f64>,
    #[serde(default)]
    pub by_type: BTreeMap<String, BTreeMap<String, f64>>,
}

impl PopulationFile {
    fn layers(&self) -> impl Iterator<Item = (&str, &str, &BTreeMap<String, f64>)> {
        std::iter::once(("default", "", &self.defaults)).chain(self.by_type.iter().map(|(t, s)| ("type", t.as_str(), s)))
    }

    /// A misspelt setting would be ignored in silence.
    fn check(&self) -> Result<()> {
        for (_, _, settings) in self.layers() {
            if let Some(key) = settings.keys().find(|k| !Settings::known_keys().any(|known| known == *k)) {
                return Err(AppError::BadRequest(format!("federation.population: unknown setting {key}")));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompanyFile {
    pub ticker: String,
    pub name: String,
    pub description: Option<String>,
    /// Ticker of its holding, listed before it.
    pub parent: Option<String>,
    /// What its head is called. With one, a citizen of a village is that person; without, nobody on this planet is.
    pub head_title: Option<String>,
    /// The village its head lives in, by name; one of its own among the villages otherwise.
    pub seat: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VillagesFile {
    /// Applied to every village (only what is missing).
    #[serde(default)]
    pub defaults: Profile,
    /// Per persistence `type` of the poi_village (e.g. `factory`), over the defaults.
    #[serde(default)]
    pub by_type: HashMap<String, Profile>,
    /// When the village's `type` has no profile: first letters of its name → a `byType` key
    /// (e.g. `"M": "mining"`). The longest matching prefix wins.
    #[serde(default)]
    pub type_by_name_prefix: HashMap<String, String>,
    /// Per village name (e.g. `M0002`): always applied, over the rest.
    #[serde(default)]
    pub overrides: HashMap<String, Profile>,
}

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Profile {
    #[serde(default)]
    pub policies: Vec<PolicyFile>,
    #[serde(default)]
    pub flows: Vec<FlowFile>,
    #[serde(default)]
    pub capacities: Vec<CapacityFile>,
    #[serde(default)]
    pub mineral_sources: Vec<MineralSourceFile>,
    /// The village has a refinery (the factory cities): missions send ore to be refined there.
    #[serde(default)]
    pub refines: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PolicyFile {
    pub resource: String,
    pub min_threshold: i64,
    pub target_level: i64,
    /// Values are per 1000 inhabitants.
    #[serde(default)]
    pub per_thousand: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FlowFile {
    pub resource: String,
    pub rate_per_hour: f64,
    /// The rate is per 1000 inhabitants.
    #[serde(default)]
    pub per_thousand: bool,
    #[serde(default = "manual")]
    pub source: String,
    pub label: Option<String>,
}

fn manual() -> String {
    "manual".into()
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CapacityFile {
    pub resource: String,
    /// Per warehouse; `null`: unlimited.
    pub capacity: Option<i64>,
    /// Credited once to the village's main warehouse.
    #[serde(default)]
    pub initial_stock: i64,
    /// Instead of [initial_stock]: this share of the village's own minimum threshold for the resource
    /// (its policy, scaled by population), so a fresh world starts just short of a shortage and its
    /// first missions are out at the players' first connection (0.9: 10 % under the threshold).
    #[serde(default)]
    pub initial_below_threshold: Option<f64>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MineralSourceFile {
    pub resource: String,
    pub remaining_units: Option<i64>,
    pub max_units_per_mission: i64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RoutesFile {
    /// Each village is linked to this many nearest villages.
    #[serde(default = "three")]
    pub nearest_neighbours: usize,
    /// Neighbours farther than this are not linked, except the nearest one (no village is left
    /// isolated).
    #[serde(default = "far")]
    pub max_distance_m: f64,
    /// Additional routes, by village name.
    #[serde(default)]
    pub extra: Vec<RouteFile>,
}

impl Default for RoutesFile {
    fn default() -> Self {
        Self { nearest_neighbours: three(), max_distance_m: far(), extra: Vec::new() }
    }
}

fn three() -> usize {
    3
}

fn far() -> f64 {
    100_000.0
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RouteFile {
    pub from: String,
    pub to: String,
    /// Defaults to the straight distance between the villages.
    pub distance_m: Option<f64>,
    pub cost: Option<f64>,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    pub federation_id: Uuid,
    pub political_entity_id: Uuid,
    pub entities_created: usize,
    pub entities_found: usize,
    /// Entities that took the offices of the world file.
    pub offices_adopted: usize,
    pub companies: usize,
    /// Settings of the population the file proposed and nobody had set.
    pub settings_proposed: usize,
    /// Why the companies could not be founded (social refused); the rest of the world is imported all the same.
    pub companies_refused: Option<String>,
    pub resources: usize,
    pub villages: usize,
    pub warehouses: usize,
    /// Villages of the planet without any attached cargo_depot (not simulated).
    pub villages_without_warehouse: usize,
    /// cargo_depots without a valid `poi_uuid` (not simulated).
    pub unattached_warehouses: Vec<Uuid>,
    pub policies_created: usize,
    pub flows_created: usize,
    pub capacities: usize,
    pub mineral_sources: usize,
    pub routes_created: usize,
    /// Automatic routes no longer wanted (admin routes are never removed).
    pub routes_removed: usize,
    /// Automatic routes that follow a road of the game (ADR 0025).
    pub roads: usize,
    pub initial_stocks_applied: usize,
    pub minted: i64,
    /// Villages turned off: the world no longer holds a depot of theirs.
    pub villages_gone: Vec<String>,
    /// Villages turned on again: their depots are back.
    pub villages_back: Vec<String>,
}

/// Every list has one head and one default office, or social would refuse it halfway through the import.
fn check_offices(offices: &BTreeMap<String, Vec<Office>>) -> Result<()> {
    for (level, list) in offices {
        let one = |of: fn(&Office) -> bool| list.iter().filter(|o| of(o)).count() == 1;
        if !one(|o| o.is_head) || !one(|o| o.is_default) || list.iter().any(|o| o.is_head && o.is_default) {
            return Err(AppError::BadRequest(format!("federation.offices.{level}: exactly one head and one default office, not the same")));
        }
    }
    Ok(())
}

/// A citizen holds an office the villages have, neither the head's (a notable's) nor the one everybody has.
fn check_citizen_offices(f: &FederationFile) -> Result<()> {
    let list = f.offices.get("commune").map(Vec::as_slice).unwrap_or_default();
    match f.citizen_offices.iter().find(|name| !list.iter().any(|o| o.name == **name && !o.is_head && !o.is_default)) {
        Some(name) => Err(AppError::BadRequest(format!("federation.citizenOffices: {name} is no office of offices.commune a citizen can hold"))),
        None => Ok(()),
    }
}

/// The companies of the power, and the village each head lives in: the file's, else the one it has, else one of its own
/// as long as there are enough villages.
async fn found_companies(st: &AppState, fed: &Federation, companies: &[CompanyFile], villages: &[(Uuid, String)], report: &mut ImportReport) -> Result<()> {
    let mut ids: HashMap<&str, Uuid> = HashMap::new();
    let mut by_name: Vec<&(Uuid, String)> = villages.iter().collect();
    by_name.sort_by(|a, b| a.1.cmp(&b.1));
    let headed: Vec<&str> = companies.iter().filter(|c| c.head_title.is_some()).map(|c| c.ticker.as_str()).collect();
    for c in companies {
        let parent_id = match &c.parent {
            Some(p) if !companies.iter().take_while(|o| o.ticker != c.ticker).any(|o| o.ticker == *p) => {
                return Err(AppError::BadRequest(format!("company {}: its parent {p} is not listed before it", c.ticker)));
            }
            // None too when players have the parent's ticker.
            Some(p) => ids.get(p.as_str()).copied(),
            None => None,
        };
        let wanted = WorldCompany {
            ticker: c.ticker.clone(),
            name: c.name.clone(),
            description: c.description.clone(),
            ceo_title: c.head_title.clone(),
            parent_id,
            political_entity_id: fed.political_entity_id,
        };
        let id = match st.clients.social.ensure_company(&wanted).await {
            Ok(id) => id,
            // A corporation of players has the ticker or the name: it stays theirs, the others are founded.
            Err(e) if e.upstream_status() == Some(409) => {
                warn!(company = %c.ticker, error = %e, "company not founded");
                report.companies_refused = Some(format!("{}: {e}", c.ticker));
                continue;
            }
            Err(e) => return Err(e),
        };
        ids.insert(&c.ticker, id);
        let named = c.seat.as_ref().and_then(|s| by_name.iter().find(|v| v.1 == *s)).map(|v| v.0);
        let own = headed.iter().position(|t| *t == c.ticker).filter(|_| !by_name.is_empty()).map(|i| by_name[i * by_name.len() / headed.len().max(1)].0);
        sqlx::query(
            "INSERT INTO companies (corporation_id, federation_id, ticker, name, head_title, seat_village_id)
             VALUES ($1, $2, $3, $4, $5, COALESCE($6, $7))
             ON CONFLICT (federation_id, ticker) DO UPDATE SET corporation_id = $1, name = $4, head_title = $5,
                seat_village_id = COALESCE($6, companies.seat_village_id, $7)",
        )
        .bind(id)
        .bind(fed.id)
        .bind(&c.ticker)
        .bind(&c.name)
        .bind(&c.head_title)
        .bind(named)
        .bind(own)
        .execute(&st.pool)
        .await?;
        report.companies += 1;
    }
    Ok(())
}

async fn give_offices(st: &AppState, entity: &PoliticalEntity, offices: &BTreeMap<String, Vec<Office>>, report: &mut ImportReport) -> Result<()> {
    if let Some(list) = offices.get(&entity.entity_type) {
        report.offices_adopted += usize::from(st.clients.social.adopt_offices(entity.id, list).await?);
    }
    Ok(())
}

async fn find_or_create(st: &AppState, name: &str, entity_type: &str, description: Option<&str>, report: &mut ImportReport) -> Result<PoliticalEntity> {
    if let Some(e) = st.clients.social.find_entity_by_name(name).await? {
        if e.entity_type != entity_type {
            return Err(AppError::conflict("ENTITY_TYPE_MISMATCH", format!("{name} exists as {}", e.entity_type)));
        }
        report.entities_found += 1;
        return Ok(e);
    }
    report.entities_created += 1;
    st.clients.social.create_entity(entity_type, name, description).await
}

fn position(item: &PoiItem) -> Option<[f64; 3]> {
    item.snapshot().position
}

fn distance(a: Option<[f64; 3]>, b: Option<[f64; 3]>) -> Option<f64> {
    let (a, b) = (a?, b?);
    Some(((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt())
}

/// Merges profiles: later ones replace earlier entries of the same resource.
fn merge(profiles: &[&Profile]) -> Profile {
    fn by_resource<T: Clone>(lists: impl Iterator<Item = Vec<T>>, key: impl Fn(&T) -> String) -> Vec<T> {
        let mut map = BTreeMap::new();
        for list in lists {
            for item in list {
                map.insert(key(&item), item);
            }
        }
        map.into_values().collect()
    }
    Profile {
        policies: by_resource(profiles.iter().map(|p| p.policies.clone()), |p| p.resource.clone()),
        flows: by_resource(profiles.iter().map(|p| p.flows.clone()), |f| format!("{}|{}", f.resource, f.source)),
        capacities: by_resource(profiles.iter().map(|p| p.capacities.clone()), |c| c.resource.clone()),
        mineral_sources: by_resource(profiles.iter().map(|p| p.mineral_sources.clone()), |s| s.resource.clone()),
        refines: profiles.iter().rev().find_map(|p| p.refines),
    }
}

/// `byType` key of a village: its persistence type when a profile exists for it, else the
/// longest name prefix mapped in `typeByNamePrefix`.
fn profile_key<'a>(villages: &'a VillagesFile, village_type: Option<&'a str>, name: &str) -> Option<&'a str> {
    if let Some(t) = village_type.filter(|t| villages.by_type.contains_key(*t)) {
        return Some(t);
    }
    villages
        .type_by_name_prefix
        .iter()
        .filter(|(prefix, _)| name.starts_with(prefix.as_str()))
        .max_by_key(|(prefix, _)| prefix.len())
        .map(|(_, key)| key.as_str())
}

/// The stock a village's main warehouse starts with for [c]: [CapacityFile::initial_below_threshold] of its
/// scaled minimum threshold when set and a policy exists, else [CapacityFile::initial_stock].
pub fn initial_stock_of(c: &CapacityFile, policies: &[PolicyFile], population: i64, economy: f64) -> i64 {
    let fixed = (c.initial_stock as f64 * economy).round() as i64;
    let Some(share) = c.initial_below_threshold else { return fixed };
    policies
        .iter()
        .find(|p| p.resource == c.resource)
        .map(|p| (scaled(p.min_threshold as f64, p.per_thousand, population, economy) * share).floor() as i64)
        .unwrap_or(fixed)
}

/// [value] for this village: per thousand people when [per_thousand], times the economy's scale.
fn scaled(value: f64, per_thousand: bool, population: i64, economy: f64) -> f64 {
    economy * if per_thousand { value * population as f64 / 1000.0 } else { value }
}

fn one() -> f64 {
    1.0
}

/// Lists the planet's villages and depots, groups depots by village (`poi_uuid`).
async fn read_planet(st: &AppState, planet: Uuid) -> Result<(Vec<PoiItem>, HashMap<Uuid, Vec<PoiItem>>, Vec<Uuid>)> {
    let villages = st.clients.persistence.list_items(VILLAGE_TYPE, planet).await?;
    let known: std::collections::HashSet<Uuid> = villages.iter().map(|v| v.uuid).collect();
    let mut depots: HashMap<Uuid, Vec<PoiItem>> = HashMap::new();
    let mut unattached = Vec::new();
    for d in st.clients.persistence.list_items(DEPOT_TYPE, planet).await? {
        match d.uuid_field(DEPOT_VILLAGE_FIELD).filter(|v| known.contains(v)) {
            Some(v) => depots.entry(v).or_default().push(d),
            None => unattached.push(d.uuid),
        }
    }
    for list in depots.values_mut() {
        list.sort_by_key(|d| d.uuid);
    }
    Ok((villages, depots, unattached))
}

fn depot_code(village: &str, index: usize) -> String {
    format!("{village}-depot-{}", index + 1)
}

/// Attaches the depots of an existing village; the first one becomes the main warehouse.
async fn save_depots(st: &AppState, village: Uuid, village_name: &str, depots: &[PoiItem]) -> Result<Vec<Uuid>> {
    let mut ids = Vec::new();
    for (i, d) in depots.iter().enumerate() {
        let snap = d.snapshot();
        let poi = PoiCache { name: format!("{village_name} — {}", snap.name), scenename: snap.scenename, position: snap.position };
        let w = world::upsert_warehouse(&st.pool, d.uuid, village, &depot_code(village_name, i), &poi).await?;
        ids.push(w.id);
    }
    if let Some(first) = ids.first() {
        world::set_main_warehouse(&st.pool, village, *first, false).await?;
    }
    Ok(ids)
}

/// Periodic refresh (tick): attaches depots newly linked to an already simulated village.
pub async fn sync_warehouses(st: &AppState, fed: &Federation) -> Result<usize> {
    let Some(planet) = fed.planet_poi_uuid else { return Ok(0) };
    let (_, depots, _) = read_planet(st, planet).await?;
    let mut count = 0;
    for v in world::active_villages(&st.pool, fed.id).await? {
        if let Some(list) = depots.get(&v.id) {
            count += save_depots(st, v.id, &v.name, list).await?.len();
        }
    }
    Ok(count)
}

/// Imports a world file and keeps it for the periodic replay ([`replay`]).
pub async fn import_and_keep(st: &AppState, raw: serde_json::Value) -> Result<ImportReport> {
    let file: WorldFile = serde_json::from_value(raw.clone()).map_err(|e| AppError::BadRequest(format!("invalid world file: {e}")))?;
    let report = import(st, file).await?;
    sqlx::query(
        "INSERT INTO world_files (federation_id, content, imported_at) VALUES ($1, $2, now())
         ON CONFLICT (federation_id) DO UPDATE SET content = $2, imported_at = now()",
    )
    .bind(report.federation_id)
    .bind(&raw)
    .execute(&st.pool)
    .await?;
    Ok(report)
}

/// Tick: replays the last imported world file of a federation (new villages and depots).
pub async fn replay(st: &AppState, fed: &Federation) -> Result<Option<ImportReport>> {
    let raw: Option<serde_json::Value> = sqlx::query_scalar("SELECT content FROM world_files WHERE federation_id = $1")
        .bind(fed.id)
        .fetch_optional(&st.pool)
        .await?;
    let Some(raw) = raw else { return Ok(None) };
    let file: WorldFile = serde_json::from_value(raw).map_err(|e| AppError::BadRequest(format!("stored world file: {e}")))?;
    Ok(Some(import(st, file).await?))
}

pub async fn import(st: &AppState, file: WorldFile) -> Result<ImportReport> {
    check_offices(&file.federation.offices)?;
    check_citizen_offices(&file.federation)?;
    file.federation.population.check()?;
    let mut report = ImportReport::default();
    let mut settings = file.federation.settings;
    let fed_name = settings.name.clone().ok_or_else(|| AppError::BadRequest("federation.name is required".into()))?;
    if settings.code.is_none() || settings.planet_internal_name.is_none() {
        return Err(AppError::BadRequest("federation.code and federation.planetInternalName are required".into()));
    }
    // The planet is found in the world by its name: each environment gives it its own uuid, and one
    // written in the file is another environment's sooner or later (preprod read the villages of a
    // planet from before a purge for nine days, and found none). A uuid in the file is only what is
    // tried when the world does not hold the planet.
    let internal_name = settings.planet_internal_name.clone().unwrap_or_default();
    let planet = match st.clients.persistence.find_planet(&internal_name).await? {
        Some(planet) => planet,
        None => settings.planet_poi_uuid.ok_or_else(|| {
            AppError::BadRequest(format!("the world holds no planet {internal_name}, and the file names no federation.planetPoiUuid"))
        })?,
    };
    settings.planet_poi_uuid = Some(planet);

    // 1. Social and simulator: the federation.
    let fed_entity = find_or_create(st, &fed_name, "federation", None, &mut report).await?;
    give_offices(st, &fed_entity, &file.federation.offices, &mut report).await?;
    settings.political_entity_id = Some(fed_entity.id);
    let fed = catalog::upsert_federation(&st.pool, None, &settings).await?;
    report.federation_id = fed.id;
    report.political_entity_id = fed_entity.id;
    world::cache_entity(&st.pool, &CachedEntity { id: fed_entity.id, r#type: fed_entity.entity_type.clone(), name: fed_name.clone(), parent_id: fed_entity.parent_id, federation_id: Some(fed.id) }).await?;

    // 2. Economie: treasury, minting rights, initial money.
    st.clients.economie.ensure_political_wallet(fed_entity.id).await?;
    st.clients.economie.set_minting(fed_entity.id, true, fed.mint_ceiling).await?;
    if file.federation.initial_treasury > 0 && st.clients.economie.political_balance(fed_entity.id, &fed.currency).await? == 0 {
        st.clients.economie.mint(fed_entity.id, file.federation.initial_treasury, &fed.currency, "initial treasury").await?;
        history::record_mint(&st.pool, fed.id, file.federation.initial_treasury, "initial treasury").await?;
        report.minted = file.federation.initial_treasury;
    }

    // 3. Resources.
    for r in &file.resources {
        catalog::upsert_resource(&st.pool, r).await?;
        report.resources += 1;
    }
    let resources: HashMap<String, Resource> = catalog::list_resources(&st.pool).await?.into_iter().map(|r| (r.code.clone(), r)).collect();
    let resource = |code: &str| resources.get(code).ok_or_else(|| AppError::BadRequest(format!("unknown resource {code}")));

    // 4. Villages and warehouses from persistence.
    let (villages, depots, unattached) = read_planet(st, planet).await?;
    report.unattached_warehouses = unattached;
    let mut positions: Vec<(Uuid, String, Option<[f64; 3]>)> = Vec::new();
    for item in &villages {
        let Some(list) = depots.get(&item.uuid) else {
            report.villages_without_warehouse += 1;
            continue;
        };
        let snap = item.snapshot();
        let village_type = item.data["type"].as_str().map(str::to_string);
        let population = item.data["population"].as_i64().unwrap_or(0);
        let entity = find_or_create(st, &snap.name, "commune", None, &mut report).await?;
        give_offices(st, &entity, &file.federation.offices, &mut report).await?;
        if entity.parent_id != Some(fed_entity.id) && entity.parent_id.is_none() {
            st.clients.social.set_parent(entity.id, Some(fed_entity.id)).await?;
        }
        world::cache_entity(&st.pool, &CachedEntity { id: entity.id, r#type: "commune".into(), name: snap.name.clone(), parent_id: entity.parent_id.or(Some(fed_entity.id)), federation_id: Some(fed.id) }).await?;
        let input = VillageInput {
            id: item.uuid,
            code: snap.name.clone(),
            name: snap.name.clone(),
            federation_id: fed.id,
            political_entity_id: entity.id,
            village_type: village_type.clone(),
            population,
            radius_m: item.data["radius_m"].as_f64(),
            position: snap.position,
        };
        world::upsert_village(&st.pool, &input).await?;
        let warehouses = save_depots(st, item.uuid, &snap.name, list).await?;
        report.villages += 1;
        report.warehouses += warehouses.len();
        positions.push((item.uuid, snap.name.clone(), position(item)));

        // 5. Profiles: defaults and type only fill what is missing; overrides are forced.
        let empty = Profile::default();
        let overrides = file.villages.overrides.get(&snap.name).unwrap_or(&empty);
        let profile_key = profile_key(&file.villages, village_type.as_deref(), &snap.name);
        let profile = merge(&[&file.villages.defaults, profile_key.and_then(|t| file.villages.by_type.get(t)).unwrap_or(&empty), overrides]);
        let forced = |resource: &str, list: &dyn Fn(&Profile) -> Vec<String>| list(overrides).iter().any(|r| r == resource);
        world::set_village_refines(&st.pool, item.uuid, profile.refines.unwrap_or(false)).await?;
        for p in &profile.policies {
            let policy = VillagePolicy {
                village_id: item.uuid,
                resource_id: resource(&p.resource)?.id,
                min_threshold: scaled(p.min_threshold as f64, p.per_thousand, population, file.economy_scale).round() as i64,
                target_level: scaled(p.target_level as f64, p.per_thousand, population, file.economy_scale).round() as i64,
            };
            if forced(&p.resource, &|o| o.policies.iter().map(|x| x.resource.clone()).collect()) {
                world::upsert_policy(&st.pool, &policy).await?;
                report.policies_created += 1;
            } else if world::insert_policy_if_missing(&st.pool, &policy).await? {
                report.policies_created += 1;
            }
        }
        for f in &profile.flows {
            let flow = FlowInput {
                village_id: item.uuid,
                resource_id: resource(&f.resource)?.id,
                // Kept per thousand inhabitants: the tick multiplies by the village's population (it moves).
                rate_per_hour: file.economy_scale * f.rate_per_hour,
                per_thousand: f.per_thousand,
                source: f.source.clone(),
                label: f.label.clone(),
            };
            if world::insert_flow_if_missing(&st.pool, &flow).await? {
                report.flows_created += 1;
            }
        }
        for s in &profile.mineral_sources {
            let source = MineralSourceInput {
                village_id: item.uuid,
                resource_id: resource(&s.resource)?.id,
                remaining_units: s.remaining_units.map(|u| (u as f64 * file.economy_scale).round() as i64),
                max_units_per_mission: (s.max_units_per_mission as f64 * file.economy_scale).round() as i64,
            };
            let saved = if forced(&s.resource, &|o| o.mineral_sources.iter().map(|x| x.resource.clone()).collect()) {
                world::upsert_mineral_source(&st.pool, &source).await.map(|_| true)?
            } else {
                world::insert_mineral_source_if_missing(&st.pool, &source).await?
            };
            report.mineral_sources += saved as usize;
        }
        for c in &profile.capacities {
            let res = resource(&c.resource)?;
            let force = forced(&c.resource, &|o| o.capacities.iter().map(|x| x.resource.clone()).collect());
            let wanted = initial_stock_of(c, &profile.policies, population, file.economy_scale);
            let capacity = c.capacity.map(|cap| (cap as f64 * file.economy_scale).round() as i64);
            for (i, w) in warehouses.iter().enumerate() {
                let initial = if i == 0 { wanted } else { 0 };
                let cap = if force {
                    world::force_capacity(&st.pool, *w, res.id, capacity, initial).await?
                } else {
                    world::insert_capacity_if_missing(&st.pool, *w, res.id, capacity, initial).await?
                };
                report.capacities += 1;
                if !cap.initial_stock_applied && cap.initial_stock > 0 {
                    st.clients.inventory.credit(Holder::warehouse(*w), &res.inventory_good_type, cap.initial_stock).await?;
                    world::mark_initial_stock_applied(&st.pool, *w, res.id).await?;
                    report.initial_stocks_applied += 1;
                }
            }
        }
    }

    // 5b. The villages the world no longer holds a depot of stop being simulated, and those it holds
    //     again resume. Not when the world answers no village at all: a planet being loaded, or a world
    //     just purged, would turn the whole federation off, its open orders with it.
    if report.villages > 0 {
        let seen: Vec<Uuid> = positions.iter().map(|(id, _, _)| *id).collect();
        report.villages_back = world::mark_villages_back(&st.pool, &seen).await?;
        report.villages_gone = world::mark_villages_gone(&st.pool, fed.id, &seen).await?;
        if !report.villages_gone.is_empty() || !report.villages_back.is_empty() {
            info!(federation = %fed.code, gone = ?report.villages_gone, back = ?report.villages_back, "villages left or came back to the world");
        }
    }

    // No village at all: the routes are left as they are too. With none wanted, every automatic route was
    // pruned, and the planner, finding no supplier, ordered no transport and said so only in its log
    // (preprod, 2026-11-11 to 2026-11-20: a world file naming the planet of before a purge).
    if report.villages == 0 {
        warn!(federation = %fed.code, planet = %planet, "the world answers no village with a depot for this planet: nothing synced, the routes kept");
        return Ok(report);
    }

    // 5c. Who may hold its offices, and what its people live on.
    st.clients.social.set_npc_only(fed.political_entity_id, file.federation.npc_only).await?;
    sqlx::query("UPDATE federations SET citizen_offices = $2 WHERE id = $1").bind(fed.id).bind(&file.federation.citizen_offices).execute(&st.pool).await?;
    for (scope, scope_key, settings) in file.federation.population.layers() {
        for (key, value) in settings {
            report.settings_proposed += usize::from(crate::db::population::propose_setting(&st.pool, scope, scope_key, key, *value).await?);
        }
    }

    // 5d. The power's companies, their heads among the villagers.
    let named: Vec<(Uuid, String)> = positions.iter().map(|(id, name, _)| (*id, name.clone())).collect();
    match found_companies(st, &fed, &file.federation.companies, &named, &mut report).await {
        Err(e @ AppError::BadRequest(_)) => return Err(e),
        Err(e) => {
            warn!(federation = %fed.code, error = %e, "companies not founded; import again once social takes them");
            report.companies_refused = Some(e.to_string());
        }
        Ok(()) => {}
    }

    // 6. Routes: nearest neighbours and the extra ones; the automatic routes no longer wanted
    //    (e.g. a long link made obsolete by a new village in between) are removed.
    let pair = |a: Uuid, b: Uuid| if a < b { (a, b) } else { (b, a) };
    let mut wanted: HashMap<roads::Pair, (f64, Option<f64>)> = HashMap::new();
    // Lengths the file gives itself: no road changes them.
    let mut given: HashSet<roads::Pair> = HashSet::new();
    for (id, _, pos) in &positions {
        let mut near: Vec<(f64, Uuid)> = positions
            .iter()
            .filter(|(other, _, _)| other != id)
            .filter_map(|(other, _, p)| distance(*pos, *p).map(|d| (d, *other)))
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        // The nearest neighbour is always linked (no isolated village); the others only
        // within `maxDistanceM`.
        let linked = near
            .iter()
            .enumerate()
            .filter(|(i, (d, _))| *i == 0 || *d <= file.routes.max_distance_m)
            .map(|(_, n)| *n)
            .take(file.routes.nearest_neighbours.max(1));
        for (d, other) in linked {
            wanted.entry(pair(*id, other)).or_insert((d.max(1.0), None));
        }
    }
    let by_name: HashMap<&str, (Uuid, Option<[f64; 3]>)> = positions.iter().map(|(id, n, p)| (n.as_str(), (*id, *p))).collect();
    for r in &file.routes.extra {
        let (from, fp) = *by_name.get(r.from.as_str()).ok_or_else(|| AppError::BadRequest(format!("unknown village {}", r.from)))?;
        let (to, tp) = *by_name.get(r.to.as_str()).ok_or_else(|| AppError::BadRequest(format!("unknown village {}", r.to)))?;
        let distance_m = r.distance_m.or_else(|| distance(fp, tp)).ok_or_else(|| AppError::BadRequest(format!("distance of {} → {} unknown", r.from, r.to)))?;
        wanted.insert(pair(from, to), (distance_m.max(1.0), r.cost));
        if r.distance_m.is_some() {
            given.insert(pair(from, to));
        }
    }
    // 7. How far they are by the roads of the game; in a straight line where it has none.
    let places = villages.iter().filter_map(|v| Some((v.uuid, position(v)?))).collect();
    let linked = world::list_routes(&st.pool, Some(fed.id)).await?.into_iter().map(|r| pair(r.from_village_id, r.to_village_id));
    let known = roads::between(st, &fed, &places, &linked.chain(wanted.keys().copied()).collect()).await?;
    for (pair, (distance_m, _)) in wanted.iter_mut().filter(|(pair, _)| !given.contains(pair)) {
        *distance_m = known.metres.get(pair).copied().unwrap_or(*distance_m);
    }
    for ((a, b), (distance_m, cost)) in &wanted {
        if world::ensure_auto_route(&st.pool, *a, *b, *distance_m, *cost).await? {
            report.routes_created += 1;
        }
    }
    report.routes_removed = world::prune_auto_routes(&st.pool, fed.id, &wanted.keys().copied().collect()).await?;
    report.roads = wanted.keys().filter(|pair| known.metres.contains_key(pair)).count();
    roads::keep(st, &fed, known).await?;
    info!(federation = %fed.code, villages = report.villages, warehouses = report.warehouses, "world imported");
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(resource: &str, min: i64) -> PolicyFile {
        PolicyFile { resource: resource.into(), min_threshold: min, target_level: min * 2, per_thousand: false }
    }

    #[test]
    fn later_profiles_win_per_resource() {
        let a = Profile { policies: vec![policy("water", 10), policy("food", 5)], ..Default::default() };
        let b = Profile { policies: vec![policy("water", 99)], ..Default::default() };
        let m = merge(&[&a, &b]);
        let water = m.policies.iter().find(|p| p.resource == "water").unwrap();
        assert_eq!(water.min_threshold, 99);
        assert_eq!(m.policies.len(), 2);
    }

    #[test]
    fn seed_world_file_parses() {
        let file: WorldFile = serde_json::from_str(include_str!("../../seeds/tarsis_3-ares.json")).unwrap();
        assert_eq!(file.federation.settings.planet_internal_name.as_deref(), Some("tarsis_3"));
        assert!(file.federation.settings.planet_poi_uuid.is_none(), "found in the world by its name, never written");
        assert!(file.villages.by_type.contains_key("mining"));
    }

    #[test]
    fn a_seed_truckload_stays_under_a_truck_payload() {
        // Playtest 2026-12-09: sixteen crates of gold, 2.4 t, left a solo player's truck unable to move.
        use crate::simulation::tiers::{truckload, TRUCK_PAYLOAD_KG};
        let file: WorldFile = serde_json::from_str(include_str!("../../seeds/tarsis_3-ares.json")).unwrap();
        for r in &file.resources {
            let load = r.crate_load_kg.unwrap_or_else(|| panic!("{}: the seed says what a full crate weighs", r.code));
            let crates = (truckload(r.crate_kg, load, r.mass_per_unit_kg) as f64 / r.crate_kg).round();
            assert!(crates >= 1.0 && crates * load <= TRUCK_PAYLOAD_KG, "{}: {crates} crates of {load} kg", r.code);
        }
    }

    #[test]
    fn the_seed_names_the_offices_of_ares() {
        let file: WorldFile = serde_json::from_str(include_str!("../../seeds/tarsis_3-ares.json")).unwrap();
        let mut offices = file.federation.offices;
        check_offices(&offices).unwrap();
        assert!(offices["commune"].iter().any(|o| o.is_head && o.name == "Directeur de site"));
        // Social's rules on names and tickers.
        let companies = &file.federation.companies;
        assert_eq!(companies.iter().filter(|c| c.parent.as_deref() == Some("ARES")).count(), 10, "the ten subsidiaries");
        for c in companies {
            assert!((2..=5).contains(&c.ticker.len()) && c.ticker.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()), "{}", c.ticker);
            assert!(c.name.chars().count() <= 48);
        }
        offices.get_mut("commune").unwrap().retain(|o| !o.is_head);
        assert!(check_offices(&offices).is_err(), "nobody heads it");
    }

    #[test]
    fn profile_by_type_then_name_prefix() {
        let file: VillagesFile = serde_json::from_value(serde_json::json!({
            "byType": { "mining": {}, "factory": {} },
            "typeByNamePrefix": { "M": "mining", "F": "factory" }
        }))
        .unwrap();
        assert_eq!(profile_key(&file, Some("factory"), "M0001"), Some("factory"));
        assert_eq!(profile_key(&file, Some("poi_village"), "M0058"), Some("mining"));
        assert_eq!(profile_key(&file, None, "F0007"), Some("factory"));
        assert_eq!(profile_key(&file, Some("poi_village"), "C0001"), None);
    }

    #[test]
    fn per_thousand_scaling() {
        assert_eq!(scaled(10.0, true, 2500, 1.0), 25.0);
        assert_eq!(scaled(10.0, false, 2500, 1.0), 10.0);
        assert_eq!(scaled(10.0, true, 2500, 25.0), 625.0, "the economy's scale on top");
    }
}

#[cfg(test)]
mod initial_stock_tests {
    use super::{initial_stock_of, CapacityFile, PolicyFile};

    #[test]
    fn a_fresh_world_starts_just_under_the_threshold() {
        let policy = PolicyFile { resource: "ingot.gold".into(), min_threshold: 40, target_level: 120, per_thousand: true };
        let below = CapacityFile { resource: "ingot.gold".into(), capacity: Some(5000), initial_stock: 0, initial_below_threshold: Some(0.9) };
        assert_eq!(initial_stock_of(&below, std::slice::from_ref(&policy), 2000, 1.0), 72, "90 % of 80 (40 per thousand, 2 000 people)");
        let fixed = CapacityFile { initial_below_threshold: None, initial_stock: 15, ..below.clone() };
        assert_eq!(initial_stock_of(&fixed, &[policy], 2000, 1.0), 15, "no share: the fixed stock");
        assert_eq!(initial_stock_of(&below, &[], 2000, 1.0), 0, "no policy for it: the fixed stock (0)");
    }
}
