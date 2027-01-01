//! Integration tests: real PostgreSQL (`#[sqlx::test]`, needs `DATABASE_URL`), in-memory
//! stand-in for the other services. World: one planet, a mining village (V1), a town (V2) and
//! a city with two cargo depots (V3), linked V1 — V2 — V3; plus an unattached depot and a
//! village without depot.

use std::sync::Arc;

use axum::{body::Body, http::{Request, StatusCode}};
use serde_json::{json, Value};
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

use crate::auth::Auth;
use crate::clients::{fake::FakeWorld, Clients, Holder};
use crate::config::{Config, ExternalMode};
use crate::db::{catalog, history, orders, world};
use crate::import::{self, WorldFile};
use crate::simulation;
use crate::state::AppState;

const PLANET: u128 = 0x100;
const V1: u128 = 0xA1;
const V2: u128 = 0xA2;
const V3: u128 = 0xA3;
const V4: u128 = 0xA4;
const D1: u128 = 0xD1;
const D2: u128 = 0xD2;
const D3A: u128 = 0xD3A;
const D3B: u128 = 0xD3B;
const D9: u128 = 0xD9;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn config() -> Config {
    Config {
        database_url: String::new(),
        bind: String::new(),
        app_env: "test".into(),
        sim_enabled: false,
        sim_tick_seconds: 300,
        // No flows unless a test enables them.
        sim_time_scale: 0.0,
        sim_leg_max_attempts: 2,
        sim_political_refresh_minutes: 15,
        sim_history_days: 14,
        sim_breakdowns_open: 1,
        sim_breakdowns_share: 0.0,
        sim_damages_open: 20,
        sim_damages_vehicle_idle_minutes: 10,
        sim_damages_unseen_days: 7,
        sim_damages_fines: true,
        sim_damages_compensation_share: 0.5,
        oidc_issuer: "http://keycloak.test/realms/dyingstar".into(),
        oidc_jwks_url: "http://keycloak.test/certs".into(),
        oidc_audience: None,
        oidc_service_audience: "universesimulator-api".into(),
        internal_service_clients: vec!["svc-game".into()],
        internal_api_key: Some("test-key".into()),
        auth_dev_bypass: true,
        internal_dev_bypass: true,
        external_mode: ExternalMode::DryRun,
        oidc_token_url: String::new(),
        service_client_id: "svc-universesimulator".into(),
        service_client_secret: None,
        outbound_internal_key: None,
        social_api_url: String::new(),
        inventory_api_url: String::new(),
        mission_api_url: String::new(),
        economie_api_url: String::new(),
        persistence_api_url: String::new(),
        law_api_url: None,
        terrain_url: None,
        terrain_channel: "dev".into(),
        weather_url: String::new(),
        persistence_validate: true,
        http_timeout_ms: 1000,
    }
}

fn state(pool: PgPool, fake: Arc<FakeWorld>, cfg: Config) -> AppState {
    AppState { pool, clients: Clients::from_fake(fake), auth: Arc::new(Auth::new(&cfg)), cfg: Arc::new(cfg) }
}

fn pos(x: f64) -> Value {
    json!({ "x": x, "y": 0.0, "z": 0.0 })
}

/// Persistence objects of the planet.
fn populate(fake: &FakeWorld) {
    let p = id(PLANET);
    fake.add_item(id(V1), "poi_village", p, json!({ "name": "M0001", "type": "mining", "population": 500, "radius_m": 2000.0, "position": pos(0.0) }));
    fake.add_item(id(V2), "poi_village", p, json!({ "name": "F0002", "type": "factory", "population": 2000, "radius_m": 2000.0, "position": pos(10_000.0) }));
    fake.add_item(id(V3), "poi_village", p, json!({ "name": "C0003", "type": "factory", "population": 10000, "radius_m": 3000.0, "position": pos(30_000.0) }));
    fake.add_item(id(V4), "poi_village", p, json!({ "name": "M0004", "type": "mining", "population": 100, "position": pos(90_000.0) }));
    fake.add_item(id(D1), "cargo_depot", p, json!({ "name": "cargo_depot", "poi_uuid": id(V1).to_string(), "position": pos(10.0) }));
    fake.add_item(id(D2), "cargo_depot", p, json!({ "name": "cargo_depot", "poi_uuid": id(V2).to_string(), "position": pos(10_010.0) }));
    fake.add_item(id(D3A), "cargo_depot", p, json!({ "name": "cargo_depot", "poi_uuid": id(V3).to_string(), "position": pos(30_010.0) }));
    fake.add_item(id(D3B), "cargo_depot", p, json!({ "name": "cargo_depot", "poi_uuid": id(V3).to_string(), "position": pos(30_020.0) }));
    fake.add_item(id(D9), "cargo_depot", p, json!({ "name": "cargo_depot", "position": pos(50_000.0) }));
    fake.add_item(Uuid::from_u128(0xE1), "mining_depot", p, json!({ "name": "MiningDepot", "position": pos(20.0) }));
}

fn world_file(initial_treasury: i64) -> WorldFile {
    serde_json::from_str(&world_json(initial_treasury)).unwrap()
}

fn world_json(initial_treasury: i64) -> String {
    json!({
        "federation": {
            "code": "ARES", "name": "ARES", "kind": "corporation", "planetInternalName": "tarsis_3", "planetPoiUuid": id(PLANET),
            "initialTreasury": initial_treasury, "treasuryFloor": 0, "mintBatch": 100000, "elasticity": 1.0,
            "offices": { "commune": [{ "name": "Directeur de site", "isHead": true }, { "name": "Résident", "isDefault": true }] },
            "companies": [
                { "ticker": "ARES", "name": "ARES" },
                { "ticker": "AMIN", "name": "ARES Mining", "parent": "ARES", "headTitle": "Généralissime" },
                { "ticker": "AHAU", "name": "ARES Hauling", "parent": "ARES", "headTitle": "Généralissime" }
            ]
        },
        "resources": [
            { "code": "water", "name": "Water", "category": "water", "unit": "l", "inventoryGoodType": "water", "massPerUnitKg": 1.0, "basePrice": 2.0 },
            { "code": "ore_fer", "name": "Iron ore", "category": "ore", "unit": "kg", "inventoryGoodType": "ore_fer", "massPerUnitKg": 1.0, "basePrice": 10.0 }
        ],
        "villages": {
            "defaults": {
                "policies": [{ "resource": "water", "minThreshold": 100, "targetLevel": 300 }],
                "capacities": [{ "resource": "water", "capacity": 1000, "initialStock": 50 }]
            },
            "typeByNamePrefix": { "M": "mining" },
            "byType": {
                "mining": { "flows": [{ "resource": "water", "ratePerHour": -20, "perThousand": true, "source": "population" }] }
            },
            "overrides": {
                "C0003": {
                    "policies": [{ "resource": "water", "minThreshold": 100, "targetLevel": 500 }],
                    "capacities": [{ "resource": "water", "capacity": null, "initialStock": 2000 }]
                },
                "M0001": {
                    "mineralSources": [{ "resource": "ore_fer", "remainingUnits": 1000, "maxUnitsPerMission": 200 }]
                }
            }
        },
        "routes": { "nearestNeighbours": 1, "maxDistanceM": 50000 }
    })
    .to_string()
}

async fn setup(pool: PgPool, treasury: i64) -> (AppState, Arc<FakeWorld>) {
    let fake = Arc::new(FakeWorld::new());
    populate(&fake);
    let st = state(pool, fake.clone(), config());
    import::import(&st, world_file(treasury)).await.unwrap();
    (st, fake)
}

fn water(fake: &FakeWorld, n: u128) -> i64 {
    fake.quantity(Holder::warehouse(id(n)), "water")
}

async fn legs(st: &AppState) -> Vec<orders::Leg> {
    let (orders, _) = orders::list_orders(&st.pool, &Default::default()).await.unwrap();
    let ids: Vec<Uuid> = orders.iter().map(|o| o.id).collect();
    orders::legs_of_orders(&st.pool, &ids).await.unwrap()
}

#[sqlx::test(migrations = "./migrations")]
async fn companies_social_refuses_do_not_stop_the_import(pool: PgPool) {
    let fake = Arc::new(FakeWorld::new());
    populate(&fake);
    fake.with(|s| s.refuses_companies = true);
    let st = state(pool, fake.clone(), config());
    let r = import::import(&st, world_file(1_000_000)).await.unwrap();
    assert_eq!((r.companies, r.villages, r.routes_created), (0, 3, 2));
    assert!(r.companies_refused.is_some());
    fake.with(|s| s.refuses_companies = false);
    let again = import::import(&st, world_file(1_000_000)).await.unwrap();
    assert_eq!((again.companies, again.companies_refused), (3, None));
}

#[sqlx::test(migrations = "./migrations")]
async fn a_ticker_players_took_costs_that_company_only(pool: PgPool) {
    let fake = Arc::new(FakeWorld::new());
    populate(&fake);
    let holding = world_file(1_000_000).federation.companies[0].ticker.clone();
    fake.with(|s| s.players_tickers = vec![holding.clone()]);
    let st = state(pool, fake.clone(), config());
    let r = import::import(&st, world_file(1_000_000)).await.unwrap();
    assert_eq!((r.companies, r.villages), (2, 3), "the holding is refused, not its subsidiaries");
    assert!(r.companies_refused.unwrap().contains(&holding));
}

#[sqlx::test(migrations = "./migrations")]
async fn import_builds_villages_from_persistence(pool: PgPool) {
    let fake = Arc::new(FakeWorld::new());
    populate(&fake);
    let st = state(pool, fake.clone(), config());
    let r = import::import(&st, world_file(1_000_000)).await.unwrap();
    assert_eq!(r.villages, 3);
    assert_eq!(r.warehouses, 4);
    assert_eq!(r.villages_without_warehouse, 1);
    assert_eq!(r.unattached_warehouses, vec![id(D9)]);
    assert_eq!(r.routes_created, 2, "V1—V2 and V3—V2 (V2's nearest already linked)");

    let city = world::get_village(&st.pool, id(V3)).await.unwrap().unwrap();
    assert_eq!(city.code, "C0003");
    assert_eq!(city.population, 10000);
    assert_eq!(city.main_warehouse_id, Some(id(D3A)), "first depot by id");
    // Initial stock goes to the main warehouse only; the city override replaces the default.
    assert_eq!(water(&fake, D3A), 2000);
    assert_eq!(water(&fake, D3B), 0);
    assert_eq!(water(&fake, D1), 50);
    let city_policy = world::get_policy(&st.pool, id(V3), catalog::find_resource(&st.pool, Some("water"), None).await.unwrap().unwrap().id).await.unwrap().unwrap();
    assert_eq!(city_policy.target_level, 500);
    // Mining type flow scaled by population (500 → -10/h).
    let flows = world::list_flows(&st.pool, Some(id(V1)), None).await.unwrap();
    assert_eq!(flows.len(), 1);
    assert_eq!(flows[0].rate_per_hour, -10.0);
    // Villages are communes under ARES.
    let commune = fake.with(|s| s.entities.values().find(|e| e.name == "M0001").cloned()).unwrap();
    let ares = fake.with(|s| s.entities.values().find(|e| e.name == "ARES").cloned()).unwrap();
    assert_eq!(commune.entity_type, "commune");
    assert_eq!(commune.parent_id, Some(ares.id));
    // Each level has the offices the file gives it; one it leaves out keeps the usual ones.
    let head = |e: Uuid| fake.with(|s| s.offices.get(&e).and_then(|l| l.iter().find(|o| o.is_head)).map(|o| o.name.clone()));
    assert_eq!(head(commune.id).as_deref(), Some("Directeur de site"));
    assert_eq!(head(ares.id), None);
    assert_eq!(r.offices_adopted, 3);
    // Its companies are corporations; the head of each lives in a village of their own.
    assert_eq!(r.companies, 3);
    let (holding, mining) = fake.with(|s| (s.companies["ARES"].0, s.companies["AMIN"].1.clone()));
    assert_eq!((mining.parent_id, mining.ceo_title.as_deref()), (Some(holding), Some("Généralissime")));
    let mut heads = Vec::new();
    for v in [V1, V2, V3] {
        let village = world::get_village(&st.pool, id(v)).await.unwrap().unwrap();
        heads.push(crate::db::population::village_facts(&st.pool, &village).await.unwrap().heads.into_iter().map(|h| h.name).collect::<Vec<_>>());
    }
    assert_eq!(heads.concat().len(), 2, "the holding has nobody here");
    assert!(heads.iter().all(|h| h.len() <= 1));
    let saved = crate::db::population::set_kept(&st.pool, &[(id(V1), 7), (id(V1), 7), (id(V2), 3), (Uuid::from_u128(0xdead), 1)]).await.unwrap();
    assert_eq!(saved, 2);
    let v1 = world::get_village(&st.pool, id(V1)).await.unwrap().unwrap();
    assert_eq!(crate::db::population::village_facts(&st.pool, &v1).await.unwrap().kept, [7]);

    // Idempotent; admin changes survive a re-import (defaults only fill what is missing).
    let water_id = city_policy.resource_id;
    world::upsert_policy(&st.pool, &world::VillagePolicy { village_id: id(V2), resource_id: water_id, min_threshold: 7, target_level: 9 }).await.unwrap();
    let again = import::import(&st, world_file(1_000_000)).await.unwrap();
    assert_eq!(again.entities_created, 0);
    assert_eq!(again.initial_stocks_applied, 0);
    assert_eq!(again.routes_created, 0);
    assert_eq!(again.minted, 0);
    assert_eq!(water(&fake, D3A), 2000);
    assert_eq!(world::get_policy(&st.pool, id(V2), water_id).await.unwrap().unwrap().min_threshold, 7);
}

#[sqlx::test(migrations = "./migrations")]
async fn new_depots_are_attached_by_the_tick(pool: PgPool) {
    let (st, fake) = setup(pool, 1_000_000).await;
    fake.add_item(Uuid::from_u128(0xD22), "cargo_depot", id(PLANET), json!({ "name": "cargo_depot", "poi_uuid": id(V2).to_string(), "position": pos(10_030.0) }));
    simulation::tick(&st, true).await.unwrap();
    let ws = world::list_warehouses(&st.pool, &world::WarehouseFilter { village: Some(id(V2)), ..Default::default() }).await.unwrap();
    assert_eq!(ws.len(), 2);
    assert_eq!(world::get_village(&st.pool, id(V2)).await.unwrap().unwrap().main_warehouse_id, Some(id(D2)), "main unchanged");
}

#[sqlx::test(migrations = "./migrations")]
async fn a_village_whose_depots_left_the_world_is_off_until_they_are_back(pool: PgPool) {
    let (st, fake) = setup(pool, 1_000_000).await;
    // The tick replays the world file that was kept.
    import::import_and_keep(&st, serde_json::from_str::<Value>(&world_json(1_000_000)).unwrap()).await.unwrap();
    let depot = fake.with(|s| s.items[&id(D2)].clone());
    // The persisted world was purged: V2's depot is back only once the village is loaded again.
    fake.remove_item(id(D2));
    simulation::tick(&st, true).await.unwrap();
    assert!(!world::get_village(&st.pool, id(V2)).await.unwrap().unwrap().active, "nowhere to deliver to");
    assert!(world::get_village(&st.pool, id(V1)).await.unwrap().unwrap().active);
    fake.with(|s| s.items.insert(id(D2), depot));
    simulation::tick(&st, true).await.unwrap();
    assert!(world::get_village(&st.pool, id(V2)).await.unwrap().unwrap().active, "back with its depot");
    // A village an admin turned off stays off, its depot in the world.
    world::set_village_active(&st.pool, id(V2), false).await.unwrap();
    simulation::tick(&st, true).await.unwrap();
    assert!(!world::get_village(&st.pool, id(V2)).await.unwrap().unwrap().active);
}

/// A world that answers no village (a purge, or a world file naming another planet) leaves the routes
/// alone, and the tick says it: every route was pruned, in silence, and no transport was ordered.
#[sqlx::test(migrations = "./migrations")]
async fn a_world_that_answers_no_village_keeps_its_routes_and_says_so(pool: PgPool) {
    let (st, fake) = setup(pool, 1_000_000).await;
    import::import_and_keep(&st, serde_json::from_str::<Value>(&world_json(1_000_000)).unwrap()).await.unwrap();
    let routes = world::list_routes(&st.pool, None).await.unwrap().len();
    assert!(routes > 0);
    for depot in [D1, D2, D3A, D3B] {
        fake.remove_item(id(depot));
    }
    let report = simulation::tick(&st, true).await.unwrap();
    assert_eq!(world::list_routes(&st.pool, None).await.unwrap().len(), routes, "the routes are kept");
    assert!(world::get_village(&st.pool, id(V1)).await.unwrap().unwrap().active, "and the villages on");
    assert!(report.errors.iter().any(|e| e.contains("WORLD_EMPTY") || e.contains("no village")), "{:?}", report.errors);
}

/// Villages on the ground, 20 km apart on the equator; V4, between V1 and V2, is not simulated.
fn populate_ground(fake: &FakeWorld) {
    let p = id(PLANET);
    for (village, depot, name, km) in [(V1, Some(D1), "M0001", 0.0), (V4, None, "M0004", 10.0), (V2, Some(D2), "F0002", 20.0), (V3, Some(D3A), "C0003", 40.0)] {
        let [x, y, z] = on_ground(km, 0.0).map(|n| n * GROUND);
        let at = json!({ "x": x, "y": y, "z": z });
        fake.add_item(id(village), "poi_village", p, json!({ "name": name, "type": "mining", "population": 100, "position": at }));
        if let Some(depot) = depot {
            fake.add_item(id(depot), "cargo_depot", p, json!({ "name": "cargo_depot", "poi_uuid": id(village).to_string(), "position": at }));
        }
    }
}

const GROUND: f64 = 6_000_000.0;

fn on_ground(east_km: f64, north_km: f64) -> [f64; 3] {
    crate::roads::direction((north_km * 1000.0 / GROUND).to_degrees(), (east_km * 1000.0 / GROUND).to_degrees())
}

async fn route_m(st: &AppState, a: u128, b: u128) -> f64 {
    let routes = world::list_routes(&st.pool, None).await.unwrap();
    let route = routes.iter().find(|r| [r.from_village_id, r.to_village_id] == [id(a), id(b)] || [r.from_village_id, r.to_village_id] == [id(b), id(a)]).unwrap();
    assert!(!route.auto || (route.cost - route.distance_m / 1000.0).abs() < 1e-9, "its cost follows");
    route.distance_m
}

#[sqlx::test(migrations = "./migrations")]
async fn routes_are_as_long_as_the_roads_of_the_game(pool: PgPool) {
    let fake = Arc::new(FakeWorld::new());
    populate_ground(&fake);
    let st = state(pool, fake.clone(), config());
    let import = || async { import::import(&st, world_file(1_000_000)).await.unwrap() };
    let ways = || async {
        let (status, body) = call(&st, "GET", "/api/admin/roads", &[("x-player-id", &id(0xAD).to_string()), ("x-player-roles", "admin")], None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["ways"].clone()
    };

    // Nothing is known of the roads: straight lines.
    import().await;
    assert!((route_m(&st, V1, V2).await - 20_000.0).abs() < 1.0);
    assert_eq!(ways().await, Value::Null);

    // From V1 to V2 through a village that is not simulated; none to V3.
    let bend = |from: f64, to: f64| vec![on_ground(from + 0.5, 0.0), on_ground((from + to) / 2.0, 5.0), on_ground(to - 0.5, 0.0)];
    fake.with(|s| s.roads = Some(("v1".into(), vec![bend(0.0, 10.0), bend(10.0, 20.0)])));
    assert_eq!(import().await.roads, 1);
    let by_road = route_m(&st, V1, V2).await;
    assert!((26_000.0..30_000.0).contains(&by_road), "{by_road}");
    assert!((route_m(&st, V2, V3).await - 20_000.0).abs() < 1.0);
    let found = ways().await;
    assert_eq!(found.as_array().unwrap().len(), 1);
    assert_eq!(found[0]["metres"], json!(by_road));
    let route = world::list_routes(&st.pool, None).await.unwrap().into_iter().find(|r| json!(r.id) == found[0]["routeId"]).unwrap();
    let start = if route.from_village_id == id(V1) { 0.0 } else { (20_000.0 / GROUND).to_degrees() };
    assert!((found[0]["line"][1].as_f64().unwrap() - start).abs() < 1e-4, "from the route's own first village");

    // Nothing changed: not read again, and kept. The terrain away: kept too.
    import().await;
    assert_eq!(fake.with(|s| s.roads_read), 1);
    fake.with(|s| s.terrain_down = true);
    import().await;
    assert_eq!(route_m(&st, V1, V2).await, by_road);

    // An admin's own length stays, and the road is still known. The roads are published anew: read again.
    world::upsert_route(&st.pool, &world::TravelRouteInput { from_village_id: route.from_village_id, to_village_id: route.to_village_id, distance_m: 7.0, cost: None, bidirectional: true, active: true }).await.unwrap();
    fake.with(|s| {
        s.terrain_down = false;
        s.roads.as_mut().unwrap().0 = "v2".into();
    });
    import().await;
    assert_eq!(fake.with(|s| s.roads_read), 2);
    assert_eq!(route_m(&st, V1, V2).await, 7.0);
    assert_eq!(ways().await[0]["metres"], json!(by_road));

    // Roads taken away: straight again.
    fake.with(|s| s.roads = Some(("v3".into(), vec![])));
    assert_eq!(import().await.roads, 0);
    assert_eq!(ways().await, json!([]));
}

/// Each environment gives its planet its own uuid: the import finds the planet by its name in the
/// world, whatever uuid the world file carries (another environment's, or one from before a purge).
#[sqlx::test(migrations = "./migrations")]
async fn the_planet_is_found_by_its_name_whatever_uuid_the_file_names(pool: PgPool) {
    let fake = Arc::new(FakeWorld::new());
    let here = Uuid::from_u128(0x200);
    fake.add_item(here, "planet", Uuid::nil(), json!({ "name": "SandBox", "scenename": "scenes/systems/tarsis/tarsis_3.tscn" }));
    fake.add_item(Uuid::from_u128(0x201), "planet", here, json!({ "name": "P3_M1", "scenename": "scenes/systems/tarsis/tarsis_3_1.tscn" }));
    fake.add_item(id(V1), "poi_village", here, json!({ "name": "M0001", "type": "mining", "population": 500, "position": pos(0.0) }));
    fake.add_item(id(D1), "cargo_depot", here, json!({ "name": "cargo_depot", "poi_uuid": id(V1).to_string(), "position": pos(10.0) }));
    let st = state(pool, fake.clone(), config());
    // The file names id(PLANET), which holds nothing here.
    let report = import::import(&st, serde_json::from_str(&world_json(1_000_000)).unwrap()).await.unwrap();
    assert_eq!(report.villages, 1, "the villages of the planet named, not of the uuid written");
    let fed = catalog::list_federations(&st.pool).await.unwrap().remove(0);
    assert_eq!(fed.planet_poi_uuid, Some(here), "and the federation remembers where it is");
}

#[sqlx::test(migrations = "./migrations")]
async fn new_villages_appear_at_the_next_forced_tick(pool: PgPool) {
    let fake = Arc::new(FakeWorld::new());
    populate(&fake);
    let st = state(pool, fake.clone(), config());
    let raw = serde_json::to_value(serde_json::from_str::<Value>(&world_json(1_000_000)).unwrap()).unwrap();
    import::import_and_keep(&st, raw).await.unwrap();
    assert!(world::get_village(&st.pool, id(V4)).await.unwrap().is_none(), "no depot yet");
    // The game links a depot to M0004 (persistence type `poi_village`): mining by name prefix.
    fake.add_item(Uuid::from_u128(0xD4), "cargo_depot", id(PLANET), json!({ "name": "cargo_depot", "poi_uuid": id(V4).to_string(), "position": pos(90_010.0) }));
    fake.add_item(id(V4), "poi_village", id(PLANET), json!({ "name": "M0004", "type": "poi_village", "population": 100, "position": pos(90_000.0) }));
    simulation::tick(&st, true).await.unwrap();
    let v4 = world::get_village(&st.pool, id(V4)).await.unwrap().expect("created by the tick");
    // 60 km away from V3, beyond maxDistanceM: still linked to its nearest neighbour.
    assert!(world::route_exists(&st.pool, id(V4), id(V3)).await.unwrap());

    // A village appears in between: the long automatic link is replaced; an admin route stays.
    let admin_route = world::upsert_route(&st.pool, &world::TravelRouteInput { from_village_id: id(V1), to_village_id: id(V3), distance_m: 30_000.0, cost: None, bidirectional: true, active: true }).await.unwrap();
    fake.add_item(Uuid::from_u128(0xA5), "poi_village", id(PLANET), json!({ "name": "F0005", "type": "factory", "population": 1000, "position": pos(60_000.0) }));
    fake.add_item(Uuid::from_u128(0xD5), "cargo_depot", id(PLANET), json!({ "name": "cargo_depot", "poi_uuid": Uuid::from_u128(0xA5).to_string(), "position": pos(60_010.0) }));
    simulation::tick(&st, true).await.unwrap();
    assert!(!world::route_exists(&st.pool, id(V4), id(V3)).await.unwrap(), "obsolete long link removed");
    assert!(world::route_exists(&st.pool, id(V4), Uuid::from_u128(0xA5)).await.unwrap());
    let routes = world::list_routes(&st.pool, None).await.unwrap();
    assert!(routes.iter().any(|r| r.id == admin_route.id && !r.auto), "admin route kept");
    assert_eq!(v4.main_warehouse_id, Some(Uuid::from_u128(0xD4)));
    let flows = world::list_flows(&st.pool, Some(id(V4)), None).await.unwrap();
    assert_eq!(flows.len(), 1, "mining profile through the M prefix");
}

#[sqlx::test(migrations = "./migrations")]
async fn transport_order_goes_village_by_village(pool: PgPool) {
    let (st, fake) = setup(pool, 1_000_000).await;

    // V1 and V2 are below their threshold (50 < 100); the city supplies.
    let r = simulation::tick(&st, true).await.unwrap();
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    let all = legs(&st).await;
    let to_v1: Vec<_> = {
        let (orders, _) = orders::list_orders(&st.pool, &orders::OrderFilter { kind: Some("transport".into()), ..Default::default() }).await.unwrap();
        // 250 is under a truckload: one solo mission (simulation::tiers).
        let to_v1: Vec<_> = orders.iter().filter(|o| o.destination_village_id == id(V1)).collect();
        assert_eq!(to_v1.iter().map(|o| o.quantity).sum::<i64>(), 250);
        assert_eq!(to_v1.len(), 1);
        let o = to_v1[0];
        assert_eq!(o.path, vec![id(V3), id(V2), id(V1)]);
        all.iter().filter(|l| l.order_id == o.id).cloned().collect()
    };
    let (first, second) = (&to_v1[0], &to_v1[1]);
    assert_eq!((first.from_village_id, first.to_village_id), (Some(id(V3)), id(V2)));
    assert_eq!(first.quantity, 250);
    assert_eq!(first.status, "published");
    // Held in the city warehouse that has the goods, delivered to V2's main warehouse.
    assert_eq!(first.from_warehouse_id, Some(id(D3A)));
    assert_eq!(first.to_warehouse_id, Some(id(D2)));
    assert_eq!(second.status, "waiting");
    let mission = fake.with(|s| s.missions[&first.mission_id.unwrap()].mission.clone());
    assert_eq!(mission.objectives[0]["locationTo"]["village"], "F0002");
    assert_eq!(mission.script_id, format!("usim:leg:{}:0", first.id));

    fake.complete_mission(first.mission_id.unwrap());
    simulation::tick(&st, true).await.unwrap();
    let second = legs(&st).await.into_iter().find(|l| l.id == second.id).unwrap();
    assert_eq!(second.status, "published");
    assert_eq!(second.from_warehouse_id, Some(id(D2)), "taken where the first leg delivered");
    assert_eq!(second.to_warehouse_id, Some(id(D1)));

    // The players move the goods (shelved, counted by the mission): nothing is reserved at the
    // source, nothing moved by the simulator when the leg completes.
    assert!(first.hold_id.is_none() && second.hold_id.is_none());
    let water_before = water(&fake, D1);
    fake.complete_mission(second.mission_id.unwrap());
    simulation::tick(&st, true).await.unwrap();
    assert_eq!(water(&fake, D1), water_before);
    let order = orders::get_order(&st.pool, second.order_id).await.unwrap().unwrap();
    assert_eq!(order.status, "completed");
}

#[sqlx::test(migrations = "./migrations")]
async fn mining_order_delivers_to_the_main_warehouse(pool: PgPool) {
    let (st, fake) = setup(pool, 1_000_000).await;
    let ore = catalog::find_resource(&st.pool, Some("ore_fer"), None).await.unwrap().unwrap();
    world::upsert_policy(&st.pool, &world::VillagePolicy { village_id: id(V1), resource_id: ore.id, min_threshold: 100, target_level: 500 }).await.unwrap();
    simulation::tick(&st, true).await.unwrap();
    let leg = legs(&st).await.into_iter().find(|l| l.from_village_id.is_none()).unwrap();
    assert_eq!(leg.quantity, 200);
    assert_eq!(leg.to_warehouse_id, Some(id(D1)));
    let mission = fake.with(|s| s.missions[&leg.mission_id.unwrap()].mission.clone());
    // Delivered at the POI `inventory` made for the main warehouse, recorded on it.
    assert_eq!(mission.objectives[0]["type"], "deliver_material");
    let poi: Uuid = mission.objectives[0]["params"]["zone"]["poiId"].as_str().unwrap().parse().unwrap();
    assert_eq!(fake.with(|s| s.pois[&poi].persistence_id), id(D1));
    assert_eq!(world::get_warehouse(&st.pool, id(D1)).await.unwrap().unwrap().inventory_poi_id, Some(poi));

    fake.complete_mission(leg.mission_id.unwrap());
    simulation::tick(&st, true).await.unwrap();
    assert_eq!(fake.quantity(Holder::warehouse(id(D1)), "ore_fer"), 200);
    let source = world::list_mineral_sources(&st.pool, None, Some(id(V1))).await.unwrap().remove(0);
    assert_eq!(source.remaining_units, Some(800));
}

#[sqlx::test(migrations = "./migrations")]
async fn remote_shortage_is_mined_where_the_ore_is(pool: PgPool) {
    let (st, fake) = setup(pool, 1_000_000).await;
    let ore = catalog::find_resource(&st.pool, Some("ore_fer"), None).await.unwrap().unwrap();
    // The city needs ore; only the mining village (V1, no ore policy) has a source.
    world::upsert_policy(&st.pool, &world::VillagePolicy { village_id: id(V3), resource_id: ore.id, min_threshold: 100, target_level: 300 }).await.unwrap();
    simulation::tick(&st, true).await.unwrap();
    let (mining, _) = orders::list_orders(&st.pool, &orders::OrderFilter { kind: Some("mining".into()), ..Default::default() }).await.unwrap();
    assert_eq!(mining.len(), 1);
    assert_eq!(mining[0].destination_village_id, id(V1));
    assert_eq!(mining[0].quantity, 200, "capped by maxUnitsPerMission");
    // Mined: the ore is V1's surplus and is shipped to the city.
    let leg = legs(&st).await.into_iter().find(|l| l.order_id == mining[0].id).unwrap();
    fake.complete_mission(leg.mission_id.unwrap());
    simulation::tick(&st, true).await.unwrap();
    let (transport, _) = orders::list_orders(&st.pool, &orders::OrderFilter { kind: Some("transport".into()), resource: Some(ore.id), ..Default::default() }).await.unwrap();
    assert_eq!(transport.len(), 1);
    assert_eq!(transport[0].origin_village_id, Some(id(V1)));
    assert_eq!(transport[0].destination_village_id, id(V3));
}

#[sqlx::test(migrations = "./migrations")]
async fn cancelled_missions_are_retried_then_fail(pool: PgPool) {
    let (st, fake) = setup(pool, 1_000_000).await;
    simulation::tick(&st, true).await.unwrap();
    let first = legs(&st).await.into_iter().find(|l| l.seq == 0 && l.to_village_id == id(V2)).unwrap();
    fake.set_mission_status(first.mission_id.unwrap(), "expired");
    let r = simulation::tick(&st, true).await.unwrap();
    assert_eq!(r.legs_retried, 1);
    let retried = legs(&st).await.into_iter().find(|l| l.id == first.id).unwrap();
    assert_eq!(retried.status, "published");
    assert_ne!(retried.mission_id, first.mission_id);
    fake.set_mission_status(retried.mission_id.unwrap(), "cancelled");
    let r = simulation::tick(&st, true).await.unwrap();
    assert!(r.orders_failed >= 1);
    assert_eq!(orders::get_order(&st.pool, first.order_id).await.unwrap().unwrap().status, "failed");
}

#[sqlx::test(migrations = "./migrations")]
async fn a_leg_offered_again_checks_its_goods_are_still_there(pool: PgPool) {
    let (st, fake) = setup(pool, 1_000_000).await;
    simulation::tick(&st, true).await.unwrap();
    let first = legs(&st).await.into_iter().find(|l| l.seq == 0 && l.to_village_id == id(V2)).unwrap();
    assert_eq!(first.status, "published");
    let other = legs(&st).await.into_iter().find(|l| l.seq == 0 && l.id != first.id).unwrap();
    assert_eq!((first.from_warehouse_id, other.from_warehouse_id), (Some(id(D3A)), Some(id(D3A))), "both load in the city");
    // Its mission expires, and meanwhile the city's warehouses gave water away: 300 l are left, enough for
    // one leg of 250 l, not for both. The other leg, repriced by the drop (its urgency moved), is offered
    // again in the same tick: whichever of the two is offered first keeps the water, the other fails.
    fake.set_quantity(Holder::warehouse(id(D3A)), "water", 300);
    fake.set_quantity(Holder::warehouse(id(D3B)), "water", 0);
    fake.set_mission_status(first.mission_id.unwrap(), "expired");
    simulation::tick(&st, true).await.unwrap();
    let after = legs(&st).await;
    let status = |leg: Uuid| after.iter().find(|l| l.id == leg).unwrap().status.clone();
    let published: Vec<Uuid> = [first.id, other.id].into_iter().filter(|l| status(*l) == "published").collect();
    assert_eq!(published.len(), 1, "never both offered on the same 300 l: {} / {}", status(first.id), status(other.id));
    let lost = if published[0] == first.id { other.order_id } else { first.order_id };
    assert_eq!(orders::get_order(&st.pool, lost).await.unwrap().unwrap().status, "failed", "the other finds nothing left");
}

/// Ingots refined from the ore the mining village holds: the city's shortage is met with the ore.
async fn ingots(st: &AppState) -> catalog::Resource {
    catalog::upsert_resource(&st.pool, &catalog::ResourceInput {
        code: "ingot_fer".into(),
        name: "Iron ingots".into(),
        name_fr: Some("Lingots de fer".into()),
        mined: None,
        mined_fr: None,
        crate_kg: 25.0,
        crate_load_kg: None,
        category: "ore".into(),
        unit: "kg".into(),
        inventory_good_type: "ingot_fer".into(),
        mass_per_unit_kg: 1.0,
        base_price: 20.0,
        refined_from: Some("ore_fer".into()),
    })
    .await
    .unwrap()
}

#[sqlx::test(migrations = "./migrations")]
async fn missions_are_measured_on_warehouses_and_turned_in_at_a_town_hall(pool: PgPool) {
    let (st, fake) = setup(pool, 1_000_000).await;
    simulation::tick(&st, true).await.unwrap();
    let leg = legs(&st).await.into_iter().find(|l| l.mission_id.is_some()).unwrap();
    let mission = fake.with(|s| s.missions[&leg.mission_id.unwrap()].mission.clone());
    assert!(!mission.auto_complete);
    assert_eq!(mission.objectives[0]["params"]["via"], "warehouse");
}

#[sqlx::test(migrations = "./migrations")]
async fn a_shortage_of_ingots_ships_the_ore_to_refine(pool: PgPool) {
    let (st, fake) = setup(pool, 1_000_000).await;
    let ingot = ingots(&st).await;
    // The mining village holds crushed ore; the city needs ingots.
    fake.set_quantity(Holder::warehouse(id(D1)), "ore_fer", 500);
    world::upsert_policy(&st.pool, &world::VillagePolicy { village_id: id(V3), resource_id: ingot.id, min_threshold: 100, target_level: 300 }).await.unwrap();
    simulation::tick(&st, true).await.unwrap();
    let (transport, _) = orders::list_orders(&st.pool, &orders::OrderFilter { kind: Some("transport".into()), resource: Some(ingot.id), ..Default::default() }).await.unwrap();
    assert_eq!(transport.iter().map(|o| o.quantity).sum::<i64>(), 300, "the whole gap");
    assert_eq!(transport.len(), 1, "under a truckload: one solo mission");
    assert_eq!(transport[0].origin_village_id, Some(id(V1)));
    let leg = legs(&st).await.into_iter().find(|l| l.order_id == transport[0].id && l.seq == 0).unwrap();
    assert_eq!(leg.from_warehouse_id, Some(id(D1)), "picked up where the ore is");
    let mission = fake.with(|s| s.missions[&leg.mission_id.unwrap()].mission.clone());
    let params = &mission.objectives[0]["params"];
    assert_eq!(params["goodType"], "ore_fer", "the ore is loaded");
    assert_eq!(params["deliverGoodType"], "ingot_fer", "the ingots are delivered");
}

#[sqlx::test(migrations = "./migrations")]
async fn a_refining_village_holding_the_ore_refines_it_at_home(pool: PgPool) {
    let (st, fake) = setup(pool, 1_000_000).await;
    let ingot = ingots(&st).await;
    let ore = catalog::find_resource(&st.pool, Some("ore_fer"), None).await.unwrap().unwrap();
    // The city refines and holds 120 of crushed ore; the mining village holds more, further away.
    world::set_village_refines(&st.pool, id(V3), true).await.unwrap();
    fake.set_quantity(Holder::warehouse(id(D3A)), "ore_fer", 120);
    fake.set_quantity(Holder::warehouse(id(D1)), "ore_fer", 500);
    world::upsert_policy(&st.pool, &world::VillagePolicy { village_id: id(V3), resource_id: ingot.id, min_threshold: 100, target_level: 300 }).await.unwrap();
    simulation::tick(&st, true).await.unwrap();
    let filter = orders::OrderFilter { kind: Some("transport".into()), resource: Some(ingot.id), ..Default::default() };
    let (refining, _) = orders::list_orders(&st.pool, &filter).await.unwrap();
    assert_eq!(refining.len(), 1);
    assert_eq!(refining[0].quantity, 120, "what the city holds, not the whole gap");
    assert_eq!((refining[0].origin_village_id, refining[0].destination_village_id), (Some(id(V3)), id(V3)));
    let leg = legs(&st).await.into_iter().find(|l| l.order_id == refining[0].id).unwrap();
    assert_eq!((leg.from_warehouse_id, leg.to_warehouse_id), (Some(id(D3A)), Some(id(D3A))));
    let mission = fake.with(|s| s.missions[&leg.mission_id.unwrap()].mission.clone());
    assert!(mission.title.contains("Refine 120 kg Iron ingots at"), "{}", mission.title);
    assert_eq!(mission.category, "mining");
    let params = &mission.objectives[0]["params"];
    assert_eq!((params["goodType"].as_str(), params["deliverGoodType"].as_str()), (Some("ore_fer"), Some("ingot_fer")));
    assert_eq!(params["source"], params["zone"], "taken from the warehouse it goes back to");
    // The ore of an open refining is not promised twice: the next tick orders nothing more of it.
    simulation::tick(&st, true).await.unwrap();
    let (again, _) = orders::list_orders(&st.pool, &filter).await.unwrap();
    assert_eq!(again.iter().filter(|o| o.origin_village_id == Some(id(V3))).count(), 1);
    let owed = orders::outgoing(&st.pool, refining[0].federation_id).await.unwrap();
    assert_eq!(owed.into_iter().find(|(v, r, _)| *v == id(V3) && *r == ore.id).map(|(_, _, q)| q), Some(120));
}

#[sqlx::test(migrations = "./migrations")]
async fn a_machine_breaks_down_and_stays_broken_until_the_game_says_it_is_repaired(pool: PgPool) {
    let (st, fake) = setup(pool, 1_000_000).await;
    let (crusher, furnace, lost) = (Uuid::from_u128(0xC1), Uuid::from_u128(0xC2), Uuid::from_u128(0xC3));
    let listing = json!({ "scene": "tarsis_3", "machines": [
        { "id": crusher, "kind": "crusher", "position": pos(50.0) },
        { "id": furnace, "kind": "refinery", "position": pos(10_100.0) },
        { "id": lost, "kind": "lift", "position": pos(60_000.0) },
    ] });
    // Nothing breaks before the game server said what machines there are.
    let r = simulation::tick(&st, true).await.unwrap();
    assert_eq!(r.repairs_published, 0);
    let (status, res) = call(&st, "PUT", "/api/internal/machines", &[SERVICE], Some(listing.clone())).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["known"], 2, "the lift stands in no village");
    assert_eq!(res["broken"].as_array().unwrap().len(), 0);

    // One at a time (sim_breakdowns_open: 1), its repair offered by ARES Machinery.
    let r = simulation::tick(&st, true).await.unwrap();
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.repairs_published, 1);
    let (_, res) = call(&st, "PUT", "/api/internal/machines", &[SERVICE], Some(listing.clone())).await;
    let broken = res["broken"].as_array().unwrap().clone();
    assert_eq!(broken.len(), 1);
    let first: Uuid = broken[0]["machineId"].as_str().unwrap().parse().unwrap();
    let breakdown: Uuid = broken[0]["breakdownId"].as_str().unwrap().parse().unwrap();
    let mission_id: Uuid = broken[0]["missionId"].as_str().unwrap().parse().unwrap();
    let mission = fake.with(|s| s.missions[&mission_id].mission.clone());
    assert_eq!(mission.objectives[0]["type"], "manual", "confirmed by the game server");
    let (status, res) = call(&st, "GET", "/api/breakdowns", &[("x-player-id", "00000000-0000-0000-0000-000000000077")], None).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["items"][0]["machineId"], json!(first), "what a client draws as broken");
    assert_eq!(mission.objectives[0]["payload"]["machineId"], json!(first));
    assert_eq!(mission.giver.as_ref().unwrap()["division"], "machinery");
    assert_eq!(mission.category, "divers");
    assert!(mission.auto_complete);

    // Nobody repairs it: it stays broken, and a mission that expired is offered again.
    let r = simulation::tick(&st, true).await.unwrap();
    assert_eq!(r.repairs_published, 0);
    fake.with(|s| s.missions.get_mut(&mission_id).unwrap().status = "expired".into());
    let r = simulation::tick(&st, true).await.unwrap();
    assert_eq!(r.repairs_published, 1, "another mission on the same breakdown");
    let (_, res) = call(&st, "PUT", "/api/internal/machines", &[SERVICE], Some(listing.clone())).await;
    assert_eq!(res["broken"][0]["breakdownId"], json!(breakdown));
    let second_mission: Uuid = res["broken"][0]["missionId"].as_str().unwrap().parse().unwrap();
    assert_ne!(second_mission, mission_id);

    // The game server confirmed the objective (the mission is done) and says the machine works.
    fake.complete_mission(second_mission);
    let player = Uuid::from_u128(0x77);
    let path = format!("/api/internal/breakdowns/{breakdown}/repaired");
    let (status, res) = call(&st, "PUT", &path, &[SERVICE], Some(json!({ "playerId": player }))).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["repaired"], true);
    let (_, res) = call(&st, "PUT", &path, &[SERVICE], Some(json!({ "playerId": player }))).await;
    assert_eq!(res["repaired"], false, "once");

    // The next to break is the one never repaired.
    let r = simulation::tick(&st, true).await.unwrap();
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.repairs_published, 1);
    let (_, res) = call(&st, "PUT", "/api/internal/machines", &[SERVICE], Some(listing)).await;
    let broken = res["broken"].as_array().unwrap();
    assert_eq!(broken.len(), 1);
    assert_ne!(broken[0]["machineId"], json!(first));
}

#[sqlx::test(migrations = "./migrations")]
async fn more_villages_with_machines_keep_more_machines_broken(pool: PgPool) {
    let (st, _fake) = setup(pool, 1_000_000).await;
    // Floor 1, but every village players go to may have one broken.
    let st = AppState { cfg: Arc::new(Config { sim_breakdowns_share: 1.0, ..config() }), ..st };
    let listing = json!({ "scene": "tarsis_3", "machines": [
        { "id": Uuid::from_u128(0xC1), "kind": "crusher", "position": pos(50.0) },
        { "id": Uuid::from_u128(0xC4), "kind": "kiosk", "position": pos(60.0) },
        { "id": Uuid::from_u128(0xC2), "kind": "refinery", "position": pos(10_100.0) },
        { "id": Uuid::from_u128(0xC5), "kind": "screen", "position": pos(30_100.0) },
    ] });
    let (status, res) = call(&st, "PUT", "/api/internal/machines", &[SERVICE], Some(listing.clone())).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    let r = simulation::tick(&st, true).await.unwrap();
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.repairs_published, 3, "one a village, three villages listed");
    let (_, res) = call(&st, "PUT", "/api/internal/machines", &[SERVICE], Some(listing)).await;
    let broken: Vec<&str> = res["broken"].as_array().unwrap().iter().map(|b| b["machineId"].as_str().unwrap()).collect();
    assert_eq!(broken.len(), 3);
    let in_v1 = [Uuid::from_u128(0xC1).to_string(), Uuid::from_u128(0xC4).to_string()];
    assert_eq!(broken.iter().filter(|m| in_v1.contains(&m.to_string())).count(), 1, "still one a village");
}

// ── Infra repairs (ADR 0022) ─────────────────────────────────────────────────

const CRATE: u128 = 0xCA7E;
const CULPRIT: u128 = 0xBAD;
const HOLDER: u128 = 0x401D;
const REPAIRER: u128 = 0xF1C5;

/// The game server's news of one damaged object at [x] on the planet.
fn damaged(object: Uuid, x: f64, culprit: Option<Uuid>, extra: Value) -> Value {
    let mut d = json!({ "id": object, "kind": "crate", "position": pos(x), "health": 0.4, "culprit": culprit });
    if let (Some(d), Some(extra)) = (d.as_object_mut(), extra.as_object()) {
        d.extend(extra.clone());
    }
    json!({ "scene": "tarsis_3", "damages": [d] })
}

async fn put_damages(st: &AppState, body: Value) -> Value {
    let (status, res) = call(st, "PUT", "/api/internal/damages", &[SERVICE], Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    res
}

/// The mission open on [object]'s report, as the game server reads it.
async fn infra_mission(st: &AppState, object: Uuid) -> Option<Uuid> {
    let res = put_damages(st, json!({ "scene": "tarsis_3" })).await;
    res["open"].as_array().unwrap().iter().find(|o| o["objectId"] == json!(object))?["missionId"].as_str()?.parse().ok()
}

fn mission_credits(fake: &FakeWorld, mission: Uuid) -> i64 {
    fake.with(|s| s.missions[&mission].mission.rewards[0]["amount"].as_i64().unwrap())
}

#[sqlx::test(migrations = "./migrations")]
async fn a_damaged_object_is_repaired_on_mission_and_its_culprit_pays_the_reward(pool: PgPool) {
    let (st, fake) = setup(pool, 1_000_000).await;
    let fed = catalog::list_federations(&st.pool).await.unwrap().remove(0);
    let (crate_id, culprit, holder) = (id(CRATE), id(CULPRIT), id(HOLDER));
    fake.with(|s| s.player_wallets.insert(culprit, 10_000));

    // 8 km from M0001's centre, 6 km out of it: the work and 6 km of drive.
    let res = put_damages(&st, damaged(crate_id, -8_000.0, Some(culprit), json!({}))).await;
    assert_eq!(res["known"], 1);
    let r = simulation::tick(&st, true).await.unwrap();
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.infra_repairs_published, 1);
    let mission_id = infra_mission(&st, crate_id).await.expect("a mission on the crate");
    let mission = fake.with(|s| s.missions[&mission_id].mission.clone());
    assert_eq!(mission.giver.as_ref().unwrap()["division"], "infra");
    assert_eq!(mission.category, "divers");
    assert_eq!(mission.objectives[0]["type"], "manual", "confirmed by the game server");
    assert_eq!(mission.objectives[0]["payload"]["machineId"], json!(crate_id), "the game finds the object by it");
    assert_eq!(mission.objectives[0]["locationTo"]["position"]["x"], -8_000.0);
    assert_eq!(mission_credits(&fake, mission_id), 1_500 + 2_100);

    // Seen again: no second report, no second mission, the culprit kept.
    put_damages(&st, damaged(crate_id, -8_000.0, Some(holder), json!({}))).await;
    let r = simulation::tick(&st, true).await.unwrap();
    assert_eq!(r.infra_repairs_published, 0);

    // The holder repaired it: the game server confirmed the objective (paid), then says it.
    fake.complete_mission(mission_id);
    let treasury = fake.with(|s| s.wallets[&fed.political_entity_id]);
    put_damages(&st, json!({ "scene": "tarsis_3", "repaired": [{ "id": crate_id, "playerId": holder }] })).await;
    assert_eq!(infra_mission(&st, crate_id).await, None, "no report open on it any more");
    let r = simulation::tick(&st, true).await.unwrap();
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.fines_settled, 1);
    assert_eq!(fake.with(|s| s.fees.clone()), vec![(culprit, 3_600)], "the culprit pays what the repair cost");
    assert_eq!(fake.with(|s| s.wallets[&fed.political_entity_id]), treasury + 3_600, "back to the treasury");
    let note = fake.with(|s| s.notifications.iter().find(|(p, _)| *p == culprit).map(|(_, n)| n.clone())).unwrap();
    assert_eq!(note["type"], "infra.fine");
    assert_eq!(note["data"]["amount"], 3_600);

    // Once.
    let r = simulation::tick(&st, true).await.unwrap();
    assert_eq!(r.fines_settled, 0);
    assert_eq!(fake.with(|s| s.fees.len()), 1);

    // Damaged again later: a new report, a new mission.
    put_damages(&st, damaged(crate_id, -8_000.0, None, json!({}))).await;
    let r = simulation::tick(&st, true).await.unwrap();
    assert_eq!(r.infra_repairs_published, 1);
}

#[sqlx::test(migrations = "./migrations")]
async fn with_a_law_service_the_damage_is_judged_there_once_and_nothing_is_taken_here(pool: PgPool) {
    let (st, fake) = setup(pool, 1_000_000).await;
    let st = AppState { cfg: Arc::new(Config { law_api_url: Some("http://law".into()), ..config() }), ..st };
    let fed = catalog::list_federations(&st.pool).await.unwrap().remove(0);
    let (crate_id, culprit) = (id(CRATE), id(CULPRIT));
    fake.with(|s| s.player_wallets.insert(culprit, 10_000));
    put_damages(&st, damaged(crate_id, -8_000.0, Some(culprit), json!({}))).await;
    simulation::tick(&st, true).await.unwrap();
    let places = fake.with(|s| s.places[&fed.political_entity_id].clone());
    let village = crate::db::world::get_village(&st.pool, id(V1)).await.unwrap().unwrap();
    let said = places.iter().find(|p| p.id == village.id).expect("the village is said");
    assert_eq!(said.own_power, village.political_entity_id, "the laws of the commune apply too");

    fake.complete_mission(infra_mission(&st, crate_id).await.unwrap());
    fake.with(|s| s.law_down = true);
    let r = simulation::tick(&st, true).await.unwrap();
    assert_eq!((r.fines_settled, r.errors.len()), (0, 1), "tried again at the next tick: {:?}", r.errors);
    fake.with(|s| s.law_down = false);
    let r = simulation::tick(&st, true).await.unwrap();
    assert_eq!(r.fines_settled, 1);
    simulation::tick(&st, true).await.unwrap();
    let facts = fake.with(|s| s.facts.clone());
    assert_eq!(facts.len(), 1);
    assert_eq!((facts[0].village, facts[0].player, facts[0].cost), (id(V1), culprit, 3_600));
    assert!(facts[0].at < time::OffsetDateTime::now_utc(), "judged on the day of the blow");
    assert!(fake.with(|s| s.fees.is_empty()), "the money is the law service's affair");
}

#[sqlx::test(migrations = "./migrations")]
async fn a_fine_begun_before_the_law_service_is_finished_here(pool: PgPool) {
    let (st, fake) = setup(pool, 1_000_000).await;
    let st = AppState { cfg: Arc::new(Config { law_api_url: Some("http://law".into()), ..config() }), ..st };
    let (crate_id, culprit) = (id(CRATE), id(CULPRIT));
    fake.with(|s| s.player_wallets.insert(culprit, 10_000));
    put_damages(&st, damaged(crate_id, -8_000.0, Some(culprit), json!({}))).await;
    simulation::tick(&st, true).await.unwrap();
    fake.complete_mission(infra_mission(&st, crate_id).await.unwrap());
    sqlx::query("UPDATE damage_reports SET fine_planned = 3600").execute(&st.pool).await.unwrap();
    simulation::tick(&st, true).await.unwrap();
    assert_eq!(fake.with(|s| s.fees.clone()), vec![(culprit, 3_600)]);
    assert!(fake.with(|s| s.facts.is_empty()));
}

#[sqlx::test(migrations = "./migrations")]
async fn a_culprit_who_cannot_pay_gives_what_they_hold_and_standing_for_the_rest(pool: PgPool) {
    let (st, fake) = setup(pool, 1_000_000).await;
    let (crate_id, culprit) = (id(CRATE), id(CULPRIT));
    fake.with(|s| s.player_wallets.insert(culprit, 500));
    put_damages(&st, damaged(crate_id, -8_000.0, Some(culprit), json!({}))).await;
    simulation::tick(&st, true).await.unwrap();
    let mission_id = infra_mission(&st, crate_id).await.unwrap();
    fake.complete_mission(mission_id);

    let r = simulation::tick(&st, true).await.unwrap();
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.fines_settled, 1, "a completed mission is read without the game's word");
    assert_eq!(fake.with(|s| s.fees.clone()), vec![(culprit, 500)]);
    assert_eq!(fake.with(|s| s.standing.clone()), vec![(culprit, "divers".to_string(), -31)], "3 100 credits unpaid");
    simulation::tick(&st, true).await.unwrap();
    assert_eq!(fake.with(|s| s.standing.len()), 1, "once");
}

#[sqlx::test(migrations = "./migrations")]
async fn repaired_before_anybody_took_the_mission_costs_nobody_anything(pool: PgPool) {
    let (st, fake) = setup(pool, 1_000_000).await;
    let (crate_id, culprit) = (id(CRATE), id(CULPRIT));
    fake.with(|s| s.player_wallets.insert(culprit, 10_000));
    put_damages(&st, damaged(crate_id, -8_000.0, Some(culprit), json!({}))).await;
    simulation::tick(&st, true).await.unwrap();
    let mission_id = infra_mission(&st, crate_id).await.unwrap();

    put_damages(&st, json!({ "scene": "tarsis_3", "repaired": [{ "id": crate_id, "playerId": culprit }] })).await;
    let r = simulation::tick(&st, true).await.unwrap();
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(fake.with(|s| s.missions[&mission_id].status.clone()), "cancelled");
    assert_eq!(r.fines_settled, 0);
    assert!(fake.with(|s| s.fees.is_empty() && s.payments.is_empty()));
}

#[sqlx::test(migrations = "./migrations")]
async fn the_holder_beaten_to_the_repair_is_compensated_and_the_culprit_pays_that(pool: PgPool) {
    let (st, fake) = setup(pool, 1_000_000).await;
    let (crate_id, culprit, holder, repairer) = (id(CRATE), id(CULPRIT), id(HOLDER), id(REPAIRER));
    fake.with(|s| s.player_wallets.insert(culprit, 10_000));
    put_damages(&st, damaged(crate_id, -8_000.0, Some(culprit), json!({}))).await;
    simulation::tick(&st, true).await.unwrap();
    let mission_id = infra_mission(&st, crate_id).await.unwrap();
    fake.set_mission_status(mission_id, "active");

    put_damages(&st, json!({ "scene": "tarsis_3", "repaired": [{ "id": crate_id, "playerId": repairer, "holderId": holder }] })).await;
    let r = simulation::tick(&st, true).await.unwrap();
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(fake.with(|s| s.missions[&mission_id].status.clone()), "cancelled");
    assert_eq!(fake.with(|s| s.payments.clone()), vec![(holder, 1_800)], "half the reward for the trip");
    assert_eq!(fake.with(|s| s.fees.clone()), vec![(culprit, 1_800)], "the culprit pays what was paid");
    let note = fake.with(|s| s.notifications.iter().find(|(p, _)| *p == holder).map(|(_, n)| n.clone())).unwrap();
    assert_eq!(note["type"], "infra.compensation");

    simulation::tick(&st, true).await.unwrap();
    assert_eq!(fake.with(|s| (s.payments.len(), s.fees.len())), (1, 1), "once");
}

#[sqlx::test(migrations = "./migrations")]
async fn a_damaged_vehicle_is_offered_once_it_stood_idle(pool: PgPool) {
    let (st, fake) = setup(pool, 1_000_000).await;
    let truck = Uuid::from_u128(0x7C);
    let parked = damaged(truck, -8_000.0, None, json!({ "kind": "truck", "vehicle": true }));
    put_damages(&st, parked.clone()).await;
    let r = simulation::tick(&st, true).await.unwrap();
    assert_eq!(r.infra_repairs_published, 0, "its driver may come back");

    sqlx::query("UPDATE damage_reports SET publish_after = now() - INTERVAL '1 minute'").execute(&st.pool).await.unwrap();
    put_damages(&st, parked).await;
    let r = simulation::tick(&st, true).await.unwrap();
    assert_eq!(r.infra_repairs_published, 1, "abandoned");
    let mission_id = infra_mission(&st, truck).await.unwrap();

    // Driven again before anybody took the repair: called off, and offered again only once idle.
    put_damages(&st, damaged(truck, -8_000.0, None, json!({ "kind": "truck", "vehicle": true, "inUse": true }))).await;
    let r = simulation::tick(&st, true).await.unwrap();
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(fake.with(|s| s.missions[&mission_id].status.clone()), "cancelled");
    assert_eq!(r.infra_repairs_published, 0);
}

#[sqlx::test(migrations = "./migrations")]
async fn objects_far_in_the_desert_and_gone_ones(pool: PgPool) {
    let (st, fake) = setup(pool, 1_000_000).await;
    let st = AppState { cfg: Arc::new(Config { sim_damages_open: 2, ..config() }), ..st };
    let (far, gone, third) = (Uuid::from_u128(0xF0), Uuid::from_u128(0xF1), Uuid::from_u128(0xF2));
    for (object, x) in [(far, -60_000.0), (gone, 100.0), (third, 200.0)] {
        put_damages(&st, damaged(object, x, Some(id(CULPRIT)), json!({}))).await;
    }
    let r = simulation::tick(&st, true).await.unwrap();
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.infra_repairs_published, 2, "sim_damages_open holds the third back");
    let far_mission = infra_mission(&st, far).await.unwrap();
    assert_eq!(mission_credits(&fake, far_mission), 1_500 + 14_000, "the drive is paid up to 40 km");

    // Deleted from the world: its repair is called off, nobody is fined; the third gets its turn.
    let gone_mission = infra_mission(&st, gone).await.unwrap();
    put_damages(&st, json!({ "scene": "tarsis_3", "gone": [gone] })).await;
    let r = simulation::tick(&st, true).await.unwrap();
    assert_eq!(fake.with(|s| s.missions[&gone_mission].status.clone()), "cancelled");
    assert_eq!(r.infra_repairs_published, 1);
    assert!(infra_mission(&st, third).await.is_some());
    assert!(fake.with(|s| s.fees.is_empty()));
}

#[sqlx::test(migrations = "./migrations")]
async fn each_village_keeps_inspections_open_on_the_sites_seen_the_longest_ago(pool: PgPool) {
    let (st, fake) = setup(pool, 1_000_000).await;
    // The sites are made at their village's altitude: no mission before the game server laid them on
    // the ground.
    let r = simulation::tick(&st, true).await.unwrap();
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.inspections_published, 0, "not on the ground yet");
    let to_lay = crate::db::inspections::ungrounded(&st.pool).await.unwrap();
    assert!(!to_lay.is_empty());
    for (site, _, x, y, z) in &to_lay {
        assert!(crate::db::inspections::set_ground(&st.pool, *site, [*x, *y + 800.0, *z]).await.unwrap());
    }
    let (first_site, _, x, y, z) = to_lay[0].clone();
    assert!(!crate::db::inspections::set_ground(&st.pool, first_site, [x, y, z]).await.unwrap(), "laid once");
    let laid = crate::db::inspections::get(&st.pool, first_site).await.unwrap().unwrap();
    assert_eq!((laid.x, laid.y, laid.z), (x, y + 800.0, z));
    assert!(crate::db::inspections::ungrounded(&st.pool).await.unwrap().is_empty());
    let r = simulation::tick(&st, true).await.unwrap();
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    let fed = catalog::list_federations(&st.pool).await.unwrap().remove(0);
    let sites = crate::db::inspections::list(&st.pool, fed.id).await.unwrap();
    let of_v1: Vec<_> = sites.iter().filter(|s| s.village_id == id(V1)).collect();
    assert_eq!(of_v1.len(), simulation::inspections::SITES_PER_VILLAGE as usize);
    let open: Vec<_> = of_v1.iter().filter(|s| s.mission_id.is_some()).collect();
    let seats = simulation::inspections::OPEN_PER_VILLAGE;
    assert_eq!(open.len(), seats, "a few missions a village, a site left to rest");
    assert_eq!(r.inspections_published, sites.iter().filter(|s| s.mission_id.is_some()).count());
    let first = open[0];
    let mission = fake.with(|s| s.missions[&first.mission_id.unwrap()].mission.clone());
    assert_eq!((mission.category, mission.auto_complete), ("exploration", true));
    assert_eq!(mission.giver.as_ref().map(|g| g["division"].clone()), Some(serde_json::json!("security")));
    let objective = &mission.objectives[0];
    assert_eq!(objective["type"], "visit");
    assert_eq!(objective["params"]["zone"]["poiId"], serde_json::json!(first.inventory_poi_id.unwrap()));
    assert!(!fake.with(|s| s.pois[&first.inventory_poi_id.unwrap()].public), "a zone only its mission's holder is shown");
    // Nothing more while they are open; one inspected, the next mission is on the site left to rest.
    let r = simulation::tick(&st, true).await.unwrap();
    assert_eq!(r.inspections_published, 0);
    fake.complete_mission(first.mission_id.unwrap());
    simulation::tick(&st, true).await.unwrap();
    let sites = crate::db::inspections::list(&st.pool, fed.id).await.unwrap();
    let open: Vec<_> = sites.iter().filter(|s| s.village_id == id(V1) && s.mission_id.is_some()).collect();
    assert_eq!(open.len(), seats);
    assert!(open.iter().all(|s| s.id != first.id), "the site just inspected waits its turn");
}

#[sqlx::test(migrations = "./migrations")]
async fn goods_carried_as_they_are_make_a_delivery(pool: PgPool) {
    let (st, fake) = setup(pool, 1_000_000).await;
    simulation::tick(&st, true).await.unwrap();
    let leg = legs(&st).await.into_iter().find(|l| l.from_warehouse_id.is_some() && l.mission_id.is_some()).unwrap();
    let mission = fake.with(|s| s.missions[&leg.mission_id.unwrap()].mission.clone());
    assert!(mission.title.contains("Deliver "), "{}", mission.title);
    assert_eq!(mission.category, "delivery");
    assert_eq!(mission.giver.as_ref().map(|g| g["division"].clone()), Some(serde_json::json!("hauling")));
}

#[sqlx::test(migrations = "./migrations")]
async fn ingots_nobody_has_the_ore_for_are_mined_and_delivered_in_one_mission(pool: PgPool) {
    let (st, fake) = setup(pool, 1_000_000).await;
    let ingot = ingots(&st).await;
    world::upsert_policy(&st.pool, &world::VillagePolicy { village_id: id(V3), resource_id: ingot.id, min_threshold: 100, target_level: 300 }).await.unwrap();
    simulation::tick(&st, true).await.unwrap();
    let (orders_mt, _) = orders::list_orders(&st.pool, &orders::OrderFilter { kind: Some("mining_transport".into()), ..Default::default() }).await.unwrap();
    assert_eq!(orders_mt.len(), 1);
    assert_eq!(orders_mt[0].origin_village_id, Some(id(V1)), "mined where the ore is");
    assert_eq!(orders_mt[0].destination_village_id, id(V3));
    assert_eq!(orders_mt[0].quantity, 200, "capped by maxUnitsPerMission");
    let leg = legs(&st).await.into_iter().find(|l| l.order_id == orders_mt[0].id).unwrap();
    assert_eq!(leg.to_warehouse_id, Some(id(D3A)));
    let mission = fake.with(|s| s.missions[&leg.mission_id.unwrap()].mission.clone());
    assert_eq!(mission.objectives[0]["type"], "deliver_material");
    assert_eq!(mission.objectives[0]["params"]["goodType"], "ingot_fer");
    // The mineral is mined then crushed (crushed ore is not mined); no refining village here: a factory city.
    let text = mission.objectives[0]["title"].as_str().unwrap_or_default().to_string();
    assert!(text.starts_with("Mine and crush in any mining village, have it refined in a factory city"), "{text}");
    // Who orders it, by name and kind, for the game to name (ADR 0016).
    assert_eq!(mission.objectives[0]["payload"]["issuer"], json!({ "name": "ARES", "kind": "corporation" }));

    fake.complete_mission(leg.mission_id.unwrap());
    simulation::tick(&st, true).await.unwrap();
    let source = world::list_mineral_sources(&st.pool, None, Some(id(V1))).await.unwrap().remove(0);
    assert_eq!(source.remaining_units, Some(800), "the mine's ore was spent");
}

#[sqlx::test(migrations = "./migrations")]
async fn empty_treasury_mints_then_publishes(pool: PgPool) {
    let (st, fake) = setup(pool, 0).await;
    let r = simulation::tick(&st, true).await.unwrap();
    assert_eq!(r.legs_published, 0);
    assert_eq!(r.minted, 100000);
    assert_eq!(fake.with(|s| s.minted.len()), 1);
    let r = simulation::tick(&st, true).await.unwrap();
    assert!(r.legs_published >= 1, "{r:?}");
}

#[sqlx::test(migrations = "./migrations")]
async fn consumption_drains_the_most_stocked_warehouses(pool: PgPool) {
    let (st, fake) = setup(pool, 1_000_000).await;
    let water_id = catalog::find_resource(&st.pool, Some("water"), None).await.unwrap().unwrap().id;
    fake.set_quantity(Holder::warehouse(id(D3B)), "water", 100);
    world::create_flow(&st.pool, &world::FlowInput { village_id: id(V3), resource_id: water_id, rate_per_hour: -2050.0, per_thousand: false, source: "population".into(), label: None }).await.unwrap();
    let st = AppState { cfg: Arc::new(Config { sim_time_scale: 1.0, ..config() }), ..st };
    sqlx::query("UPDATE simulation_state SET last_tick_at = now() - interval '1 hour'").execute(&st.pool).await.unwrap();
    simulation::tick(&st, true).await.unwrap();
    // 2050 taken: 2000 from D3A (most stocked) then 50 from D3B.
    assert_eq!(water(&fake, D3A), 0);
    assert_eq!(water(&fake, D3B), 50);
    // One hour later only 50 are left for 2050 wanted: shortage.
    sqlx::query("UPDATE simulation_state SET last_tick_at = now() - interval '1 hour'").execute(&st.pool).await.unwrap();
    let r = simulation::tick(&st, true).await.unwrap();
    assert!(r.shortages >= 1);
    assert_eq!(water(&fake, D3B), 0);
}

#[sqlx::test(migrations = "./migrations")]
async fn prices_reflect_scarcity(pool: PgPool) {
    let (st, _fake) = setup(pool, 1_000_000).await;
    simulation::tick(&st, true).await.unwrap();
    let fed = catalog::list_federations(&st.pool).await.unwrap().remove(0);
    let water_id = catalog::find_resource(&st.pool, Some("water"), None).await.unwrap().unwrap().id;
    let local = history::local_prices(&st.pool, fed.id, Some(water_id), None).await.unwrap();
    let at = |v: u128| local.iter().find(|p| p.village_id == id(v)).unwrap().buy_price;
    assert!(at(V1) > at(V3), "water is dearer at the mining village");
}

// ── HTTP ─────────────────────────────────────────────────────────────────────

async fn call(st: &AppState, method: &str, uri: &str, headers: &[(&str, &str)], body: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let req = req.body(body.map(|b| Body::from(b.to_string())).unwrap_or_else(Body::empty)).unwrap();
    let res = crate::routes::build(st.clone()).oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

const SERVICE: (&str, &str) = ("x-internal-key", "test-key");

#[sqlx::test(migrations = "./migrations")]
async fn http_villages_and_auth(pool: PgPool) {
    let (st, fake) = setup(pool, 1_000_000).await;
    simulation::tick(&st, true).await.unwrap();
    let player = Uuid::new_v4().to_string();
    let admin = [("x-player-id", player.as_str()), ("x-player-roles", "admin")];
    assert_eq!(call(&st, "GET", "/api/villages", &[], None).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(call(&st, "GET", "/api/admin/dashboard", &[("x-player-id", &player)], None).await.0, StatusCode::FORBIDDEN);

    let (status, body) = call(&st, "GET", "/api/villages", &[("x-player-id", &player)], None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let city = body["items"].as_array().unwrap().iter().find(|v| v["code"] == "C0003").unwrap().clone();
    assert_eq!(city["warehouseCount"], 2);
    let water_stock = city["stocks"].as_array().unwrap().iter().find(|s| s["targetLevel"] == 500).unwrap();
    assert!(water_stock["quantity"].as_i64().unwrap() > 0, "sum of the city's warehouses");

    let (status, body) = call(&st, "GET", &format!("/api/villages/{}", id(V3)), &admin, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["warehouses"].as_array().unwrap().len(), 2);
    assert_eq!(body["warehouses"][0]["main"], true);

    let (status, body) = call(&st, "GET", &format!("/api/internal/paths?from={}&to={}", id(V1), id(V3)), &[SERVICE], None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["hops"].as_array().unwrap().len(), 2);

    let (status, body) = call(&st, "GET", "/api/admin/network", &admin, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["villages"].as_array().unwrap().len(), 3);
    assert_eq!(body["routes"].as_array().unwrap().len(), 2);

    let (status, body) = call(&st, "GET", &format!("/api/admin/stock-history?village={}&resource={}", id(V3), catalog::find_resource(&st.pool, Some("water"), None).await.unwrap().unwrap().id), &admin, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(!body["points"].as_array().unwrap().is_empty());

    // The events: what is out of order now, and what is drawn for the days to come.
    let fed_id: Uuid = sqlx::query_scalar("SELECT federation_id FROM villages WHERE id = $1").bind(id(V1)).fetch_one(&st.pool).await.unwrap();
    crate::db::machines::upsert(&st.pool, id(0xE1), fed_id, id(V1), "refinery").await.unwrap();
    crate::db::machines::break_machine(&st.pool, id(0xE1)).await.unwrap();
    let (status, body) = call(&st, "GET", "/api/admin/events?days=30", &admin, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let of = |body: &Value, kind: &str| body["events"].as_array().unwrap().iter().filter(|e| e["kind"] == kind).cloned().collect::<Vec<_>>();
    let broken = of(&body, "breakdown");
    assert_eq!(broken[0]["subject"], json!({ "en": "refinery", "fr": "raffinerie" }));
    assert_eq!((&broken[0]["villageId"], &broken[0]["to"]), (&json!(id(V1)), &Value::Null));
    assert!((9..=18).contains(&of(&body, "inspection").len()), "one a week for three villages");
    let convoys = of(&body, "convoy");
    assert!((4..=12).contains(&convoys.len()), "one every two weeks: {}", convoys.len());
    assert_eq!(convoys[0]["villageHour"]["at"], 10.0);
    // Whatever happens is of a kind that is told.
    let kinds: Vec<&Value> = body["kinds"].as_array().unwrap().iter().map(|k| &k["id"]).collect();
    assert!(body["events"].as_array().unwrap().iter().all(|e| kinds.contains(&&e["kind"])));
    let (_, body) = call(&st, "GET", &format!("/api/admin/events?days=30&village={}", id(V2)), &admin, None).await;
    assert!(!body["events"].as_array().unwrap().is_empty());
    assert!(body["events"].as_array().unwrap().iter().all(|e| e["villageId"] == json!(id(V2))));

    // Events people plan. A narrator has them all, a moderator only sees them.
    let narrator = [("x-player-id", player.as_str()), ("x-player-roles", "narrator")];
    let moderator = [("x-player-id", player.as_str()), ("x-player-roles", "moderator")];
    let nobody = [("x-player-id", player.as_str()), ("x-player-roles", "player")];
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let events = "/api/admin/events";
    let plan = |kind: &str, village: Uuid, from: Option<i64>| Some(match from {
        Some(from) => json!({ "villageId": village, "kind": kind, "from": from }),
        None => json!({ "villageId": village, "kind": kind }),
    });
    assert_eq!(call(&st, "GET", events, &nobody, None).await.0, StatusCode::FORBIDDEN);
    let may_all = |body: &Value, may: bool| body["kinds"].as_array().unwrap().iter().all(|k| k["plan"]["allowed"] == may);
    assert!(may_all(&call(&st, "GET", events, &moderator, None).await.1, false));
    let (_, body) = call(&st, "GET", events, &narrator, None).await;
    assert!(may_all(&body, true));
    assert_eq!(body["kinds"][2]["plan"]["villageHour"], 10.0);
    // An inspection under way may be stopped; a convoy that has passed may not.
    for (kind, stopped) in [("inspection", StatusCode::NO_CONTENT), ("convoy", StatusCode::CONFLICT)] {
        let past: Uuid = sqlx::query_scalar("INSERT INTO planned_events (village_id, kind, starts_at, planned_by) VALUES ($1, $2, now() - interval '1 minute', 'test') RETURNING id").bind(id(V2)).bind(kind).fetch_one(&st.pool).await.unwrap();
        assert_eq!(call(&st, "DELETE", &format!("{events}/{past}"), &narrator, None).await.0, stopped, "{kind}");
        sqlx::query("DELETE FROM planned_events WHERE id = $1").bind(past).execute(&st.pool).await.unwrap();
    }
    assert_eq!(call(&st, "POST", events, &moderator, plan("breakdown", id(V2), None)).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call(&st, "POST", events, &narrator, plan("riot", id(V2), None)).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(call(&st, "POST", events, &narrator, plan("inspection", id(V2), Some(now + 60))).await.0, StatusCode::BAD_REQUEST, "told two hours ahead");
    // Without drawn ones there is room.
    for (key, value) in [("event_inspection_every_days", 0.0), ("event_convoy_every_days", 9000.0)] {
        sqlx::query("INSERT INTO population_settings (scope, key, value) VALUES ('default', $1, $2) ON CONFLICT (scope, scope_key, key) DO UPDATE SET value = excluded.value").bind(key).bind(value).execute(&st.pool).await.unwrap();
    }
    let (status, visit) = call(&st, "POST", events, &narrator, plan("inspection", id(V2), None)).await;
    assert_eq!(status, StatusCode::CREATED, "{visit}");
    assert!((now + 7200..now + 7260).contains(&visit["from"].as_i64().unwrap()));
    let (status, body) = call(&st, "POST", events, &admin, plan("inspection", id(V2), Some(now + 8 * 3600))).await;
    assert_eq!((status, &body["error"]), (StatusCode::CONFLICT, &json!("EVENT_TOO_CLOSE")));
    let (status, convoy) = call(&st, "POST", events, &narrator, plan("convoy", id(V2), None)).await;
    assert_eq!(status, StatusCode::CREATED, "{convoy}");
    let (_, body) = call(&st, "GET", &format!("{events}?village={}", id(V2)), &admin, None).await;
    for made in [&visit, &convoy] {
        assert!(body["events"].as_array().unwrap().contains(made), "{made} in {body}");
    }
    // The game reads them as any other.
    let facts = |st: AppState| async move { call(&st, "GET", &format!("/api/internal/villages/{}/population", id(V2)), &[SERVICE], None).await.1 };
    let told = facts(st.clone()).await;
    assert_eq!(told["events"]["inspection"][0], visit["from"], "{told}");
    assert_eq!(told["events"]["convoy"]["at"], convoy["from"]);
    let off = format!("{events}/{}", visit["planned"].as_str().unwrap());
    assert_eq!(call(&st, "DELETE", &off, &narrator, None).await.0, StatusCode::NO_CONTENT);
    assert_eq!(call(&st, "DELETE", &off, &narrator, None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(facts(st.clone()).await["events"]["inspection"], Value::Null);
    // What has begun is not called off.
    sqlx::query("UPDATE planned_events SET starts_at = now() - interval '1 minute' WHERE kind = 'convoy'").execute(&st.pool).await.unwrap();
    let (status, body) = call(&st, "DELETE", &format!("{events}/{}", convoy["planned"].as_str().unwrap()), &admin, None).await;
    assert_eq!((status, &body["error"]), (StatusCode::CONFLICT, &json!("EVENT_BEGUN")));
    // A breakdown: only where there is a machine, and one at a time; the tick breaks it.
    assert_eq!(call(&st, "POST", events, &admin, plan("breakdown", id(V2), None)).await.1["error"], "EVENT_IMPOSSIBLE");
    assert_eq!(call(&st, "POST", events, &admin, plan("breakdown", id(V1), None)).await.1["error"], "EVENT_IMPOSSIBLE", "one is broken");
    crate::db::machines::upsert(&st.pool, id(0xE2), fed_id, id(V2), "crusher").await.unwrap();
    let (status, body) = call(&st, "POST", events, &admin, plan("breakdown", id(V2), None)).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(call(&st, "POST", events, &admin, plan("breakdown", id(V2), None)).await.1["error"], "EVENT_TOO_CLOSE");
    let begin = |st: AppState, now: i64| async move { crate::events::begin::begin_due(&st, now).await.unwrap() };
    assert_eq!((begin(st.clone(), now + 5).await, begin(st.clone(), now + 5).await), (1, 0), "once");
    let (_, body) = call(&st, "GET", &format!("{events}?village={}", id(V2)), &admin, None).await;
    let broken = of(&body, "breakdown");
    assert_eq!((broken.len(), &broken[0]["subject"]["en"], &broken[0]["planned"]), (1, &json!("crusher"), &Value::Null));

    // A scenario: written once, by who may plan all of it, then played in a village.
    let step = |kind: &str, after: i64| json!({ "kind": kind, "after": after });
    let story = json!({ "name": " Clampdown ", "steps": [step("dust_wall", 0), step("inspection", 7200)] });
    let (status, scenario) = call(&st, "POST", "/api/admin/scenarios", &narrator, Some(story)).await;
    assert_eq!((status, &scenario["name"]), (StatusCode::CREATED, &json!("Clampdown")), "{scenario}");
    let costly = json!({ "name": "Costly", "steps": [step("breakdown", 0)] });
    assert_eq!(call(&st, "POST", "/api/admin/scenarios", &moderator, Some(costly.clone())).await.0, StatusCode::FORBIDDEN);
    let of_narrators = call(&st, "POST", "/api/admin/scenarios", &narrator, Some(costly)).await.1;
    let costly_uri = format!("/api/admin/scenarios/{}", of_narrators["id"].as_str().unwrap());
    assert_eq!(call(&st, "DELETE", &costly_uri, &moderator, None).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call(&st, "PUT", &costly_uri, &moderator, Some(json!({ "name": "Mine", "steps": [step("convoy", 0)] }))).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call(&st, "DELETE", &costly_uri, &narrator, None).await.0, StatusCode::NO_CONTENT);
    for wrong in [json!([]), json!([step("riot", 0)]), json!([step("convoy", -1)]), json!([step("convoy", 31 * 86_400)])] {
        assert_eq!(call(&st, "POST", "/api/admin/scenarios", &admin, Some(json!({ "name": "x", "steps": wrong }))).await.0, StatusCode::BAD_REQUEST);
    }
    let (_, body) = call(&st, "GET", "/api/admin/scenarios", &narrator, None).await;
    assert_eq!(body["scenarios"], json!([scenario]));

    let run = |village: Uuid, visit: i64| Some(json!({ "villageId": village, "name": "Clampdown", "events": [
        { "kind": "dust_wall" }, { "kind": "inspection", "from": visit }, { "kind": "dust_wall", "from": visit + 3600 },
    ] }));
    let runs = "/api/admin/event-runs";
    let (status, body) = call(&st, "POST", runs, &narrator, run(id(V3), now + 3 * 3600)).await;
    assert_eq!((status, &body["error"]), (StatusCode::CONFLICT, &json!("EVENT_IMPOSSIBLE")), "no air");
    fake.add_item(id(PLANET), "planet", Uuid::nil(), json!({ "scenename": "scenes/systems/tarsis/tarsis_3.tscn" }));
    fake.with(|s| s.wind = Some([3.0, 0.0]));
    assert_eq!(call(&st, "POST", runs, &narrator, run(id(V3), now + 60)).await.0, StatusCode::BAD_REQUEST);
    let twice = json!({ "villageId": id(V3), "name": "x", "events": [{ "kind": "dust_wall" }, { "kind": "dust_wall" }] });
    assert_eq!(call(&st, "POST", runs, &narrator, Some(twice)).await.1["error"], "EVENT_TOO_CLOSE", "between themselves too");
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM planned_events WHERE village_id = $1").bind(id(V3)).fetch_one(&st.pool).await.unwrap();
    assert_eq!(left, 0, "all or none");
    let (status, made) = call(&st, "POST", runs, &narrator, run(id(V3), now + 3 * 3600)).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let (_, body) = call(&st, "GET", &format!("{events}?village={}", id(V3)), &admin, None).await;
    for event in made.as_array().unwrap() {
        assert!(body["events"].as_array().unwrap().contains(event), "{event} in {body}");
    }
    // The wall is made three minutes before it arrives; a weather service that does not answer only delays it.
    fake.with(|s| s.weather_down = true);
    assert_eq!(begin(st.clone(), now + 5).await, 0);
    fake.with(|s| s.weather_down = false);
    assert_eq!(begin(st.clone(), now + 15).await, 1, "the first wall, not the second");
    let walls = fake.with(|s| s.items.values().filter(|i| i.object_type == "dust_wall").cloned().collect::<Vec<_>>());
    assert_eq!(walls.len(), 1);
    assert_eq!((walls[0].uuid_field("parent_id"), &walls[0].data["born_at"]), (Some(id(PLANET)), &json!((now + 15) as f64)));
    // One called anywhere on the planet, away from any village, by who may narrate.
    let anywhere = || Some(json!({ "position": { "x": 0.0, "y": 0.0, "z": 6_000_000.0 } }));
    assert_eq!(call(&st, "POST", "/api/admin/dust-walls", &moderator, anywhere()).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call(&st, "POST", "/api/admin/dust-walls", &narrator, anywhere()).await.0, StatusCode::CREATED);
    assert_eq!(fake.with(|s| s.items.values().filter(|i| i.object_type == "dust_wall").count()), 2);
    // A machine someone chose, one at a time in its village.
    let fed = catalog::list_federations(&st.pool).await.unwrap().remove(0);
    let (one, other) = (Uuid::new_v4(), Uuid::new_v4());
    for (machine, kind) in [(one, "crusher"), (other, "refinery")] {
        crate::db::machines::upsert(&st.pool, machine, fed.id, id(V3), kind).await.unwrap();
    }
    let (_, body) = call(&st, "GET", &format!("/api/admin/machines?village={}", id(V3)), &narrator, None).await;
    assert_eq!(body["machines"].as_array().unwrap().len(), 2, "{body}");
    let breaks = |machine: Uuid| format!("/api/admin/machines/{machine}/break");
    assert_eq!(call(&st, "POST", &breaks(one), &moderator, None).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call(&st, "POST", &breaks(Uuid::new_v4()), &narrator, None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(call(&st, "POST", &breaks(one), &narrator, None).await.0, StatusCode::CREATED);
    assert_eq!(call(&st, "POST", &breaks(other), &narrator, None).await.1["error"], "EVENT_IMPOSSIBLE");
    let (_, body) = call(&st, "GET", &format!("/api/admin/machines?id={one}"), &narrator, None).await;
    assert_eq!(body["machines"][0]["broken"], true, "{body}");
    let again = json!({ "villageId": id(V3), "kind": "dust_wall" });
    assert_eq!(call(&st, "POST", events, &narrator, Some(again)).await.1["error"], "EVENT_TOO_CLOSE", "one made already counts");
    // Stopped on the way: what has begun stays, the rest does not come.
    let stop = format!("{runs}/{}", made[0]["run"]["id"].as_str().unwrap());
    assert_eq!(call(&st, "DELETE", &stop, &narrator, None).await.0, StatusCode::NO_CONTENT);
    assert_eq!(call(&st, "DELETE", &stop, &narrator, None).await.1["error"], "EVENT_BEGUN");
    let (_, body) = call(&st, "GET", &format!("{events}?village={}", id(V3)), &admin, None).await;
    assert!(body["events"].as_array().unwrap().iter().all(|e| e["run"].is_null()), "{body}");

    // The past: the same stock two hours ago, and nothing before it was first written down.
    let water = catalog::find_resource(&st.pool, Some("water"), None).await.unwrap().unwrap().id;
    sqlx::query("INSERT INTO stock_history (warehouse_id, resource_id, quantity, held, tick_at) SELECT s.warehouse_id, s.resource_id, 70, 20, date_trunc('hour', now()) - interval '3 hours' FROM stock_levels s JOIN warehouses w ON w.id = s.warehouse_id WHERE w.village_id = $1 AND s.resource_id = $2").bind(id(V3)).bind(water).execute(&st.pool).await.unwrap();
    let (status, body) = call(&st, "GET", &format!("/api/admin/past?days=1&village={}", id(V3)), &admin, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["stepMinutes"], 15);
    let frames = body["times"].as_array().unwrap().len();
    assert!((13..=16).contains(&frames), "from the first thing written down: {frames}");
    assert_eq!(body["villages"].as_array().unwrap().len(), 1);
    assert_eq!(body["villages"][0]["population"].as_array().unwrap().len(), frames);
    let past = body["villages"][0]["stocks"].as_array().unwrap().iter().find(|s| s["resourceId"] == json!(water)).unwrap();
    assert_eq!(past["available"][0], 100, "both warehouses, less what was held");
    assert_eq!(past["available"][1], 100, "a level holds until the next change");
    let (_, body) = call(&st, "GET", "/api/admin/past?days=9999", &admin, None).await;
    assert_eq!(body["villages"].as_array().unwrap().len(), 3);
    assert_eq!(body["stepMinutes"], 240, "no further than the history kept");

    // Policy edition: coherence checked.
    let water_id = catalog::find_resource(&st.pool, Some("water"), None).await.unwrap().unwrap().id;
    let (status, _) = call(&st, "PUT", "/api/admin/village-policies", &admin, Some(json!({ "villageId": id(V2), "resourceId": water_id, "minThreshold": 50, "targetLevel": 10 }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, body) = call(&st, "PUT", "/api/admin/village-policies", &admin, Some(json!({ "villageId": id(V2), "resourceId": water_id, "minThreshold": 50, "targetLevel": 90 }))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // Flow label can be cleared.
    let flow = world::list_flows(&st.pool, Some(id(V1)), None).await.unwrap().remove(0);
    call(&st, "PUT", &format!("/api/admin/flows/{}", flow.id), &admin, Some(json!({ "label": "Miners" }))).await;
    let (_, body) = call(&st, "PUT", &format!("/api/admin/flows/{}", flow.id), &admin, Some(json!({ "label": null }))).await;
    assert_eq!(body["label"], Value::Null);
    // Main warehouse must belong to the village.
    let (status, _) = call(&st, "PUT", &format!("/api/admin/villages/{}", id(V3)), &admin, Some(json!({ "mainWarehouseId": id(D1) }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, body) = call(&st, "PUT", &format!("/api/admin/villages/{}", id(V3)), &admin, Some(json!({ "mainWarehouseId": id(D3B) }))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["mainWarehouseId"], id(D3B).to_string());
    // What a game server says of its world is what an admin reads.
    let report = json!({ "server": { "name": "server1", "players": 2, "zones": [{ "planet": "tarsis_3", "bounds": null }] },
        "caves": [{ "planet": "tarsis_3", "id": "one", "name": "Grotte 1" }] });
    let (status, _) = call(&st, "PUT", "/api/internal/game-map", &[SERVICE], Some(report)).await;
    let held = (crate::db::game_map::servers(&st.pool).await.unwrap(), crate::db::game_map::caves(&st.pool).await.unwrap());
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!((held.0[0].players, held.1[0].plan["name"].clone()), (2, json!("Grotte 1")));
    // A move is ordered by an admin, and given once to the game server that holds the player.
    let player = Uuid::from_u128(0x77);
    let path = format!("/api/admin/players/{player}/move");
    let to = json!({ "planet": "tarsis_3", "x": 0.0, "y": 5.0, "z": 0.0 });
    let admin = [("x-player-id", "00000000-0000-0000-0000-0000000000ad"), ("x-player-roles", "admin")];
    assert_eq!(call(&st, "POST", &path, &admin, Some(to.clone())).await.0, StatusCode::ACCEPTED);
    let held = [player];
    let taken = crate::db::moves::take(&st.pool, &held).await.unwrap();
    assert_eq!((taken.len(), taken[0].y), (1, 1.0));
    assert!(crate::db::moves::take(&st.pool, &held).await.unwrap().is_empty());
}

#[sqlx::test(migrations = "./migrations")]
async fn stock_history_keeps_the_changes(pool: PgPool) {
    use crate::db::history;
    let (st, _) = setup(pool, 1_000_000).await;
    let water = catalog::find_resource(&st.pool, Some("water"), None).await.unwrap().unwrap().id;
    let fed = catalog::list_federations(&st.pool).await.unwrap().remove(0).id;
    let lines = || async { sqlx::query_scalar::<_, i64>("SELECT count(*) FROM stock_history").fetch_one(&st.pool).await.unwrap() };
    sqlx::query("DELETE FROM stock_history").execute(&st.pool).await.unwrap();
    let set = |w, q| { let pool = st.pool.clone(); async move { world::set_stock_levels(&pool, &[(w, water, q, 0)]).await.unwrap() } };
    set(id(D3A), 100).await;
    set(id(D3B), 50).await;
    history::snapshot_stocks(&st.pool, fed).await.unwrap();
    let first = lines().await;
    history::snapshot_stocks(&st.pool, fed).await.unwrap();
    assert_eq!(lines().await, first, "nothing changed, nothing written");
    // Three days ago: 100 and 50. One changed since, twice in the same hour.
    sqlx::query("UPDATE stock_history SET tick_at = now() - interval '20 days'").execute(&st.pool).await.unwrap();
    for (minutes, q) in [(10, 80), (20, 70)] {
        sqlx::query("INSERT INTO stock_history (warehouse_id, resource_id, quantity, held, tick_at) VALUES ($1, $2, $3, 0, date_trunc('hour', now()) - interval '60 hours' + make_interval(mins => $4))")
            .bind(id(D3A)).bind(water).bind(q as i64).bind(minutes).execute(&st.pool).await.unwrap();
    }
    let read = |days| { let pool = st.pool.clone(); async move {
        let from = time::OffsetDateTime::now_utc() - time::Duration::days(days);
        history::stock_history(&pool, None, Some(id(V3)), water, from).await.unwrap().iter().map(|p| p.quantity).collect::<Vec<_>>()
    } };
    assert_eq!(read(4).await, [150, 150, 130, 130, 120, 120], "the other warehouse still counts; flat between the changes");
    assert_eq!(read(1).await, [120, 120], "nothing changed since: what was held then, and still is");
    history::purge_history(&st.pool, 14).await.unwrap();
    assert_eq!(read(4).await, [150, 150, 120, 120], "one line an hour, and what held before is not forgotten");
}

#[sqlx::test(migrations = "./migrations")]
async fn acting_on_many_villages(pool: PgPool) {
    let (st, fake) = setup(pool, 1_000_000).await;
    let player = Uuid::new_v4().to_string();
    let admin = [("x-player-id", player.as_str()), ("x-player-roles", "admin")];
    let narrator = [("x-player-id", player.as_str()), ("x-player-roles", "narrator")];
    let moderator = [("x-player-id", player.as_str()), ("x-player-roles", "moderator")];
    let water = catalog::find_resource(&st.pool, Some("water"), None).await.unwrap().unwrap().id;

    // The same thresholds in several villages.
    let many = |min: i64, villages: Vec<Uuid>| Some(json!({ "villageIds": villages, "resourceId": water, "minThreshold": min, "targetLevel": 90 }));
    let path = "/api/admin/village-policies/many";
    assert_eq!(call(&st, "PUT", path, &narrator, many(40, vec![id(V1)])).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call(&st, "PUT", path, &admin, many(100, vec![id(V1)])).await.0, StatusCode::BAD_REQUEST);
    let (status, body) = call(&st, "PUT", path, &admin, many(40, vec![id(V1), id(V3), Uuid::new_v4()])).await;
    assert_eq!((status, &body["changed"]), (StatusCode::OK, &json!(2)), "{body}");
    assert_eq!(world::get_policy(&st.pool, id(V3), water).await.unwrap().unwrap().min_threshold, 40);

    // A shortage: the good runs out, until it is back at its threshold.
    sqlx::query("DELETE FROM village_policies WHERE village_id = $1 AND resource_id <> $2").bind(id(V3)).bind(water).execute(&st.pool).await.unwrap();
    fake.set_quantity(Holder::warehouse(id(D3A)), "water", 30);
    fake.set_quantity(Holder::warehouse(id(D3B)), "water", 25);
    world::set_stock_levels(&st.pool, &[(id(D3A), water, 30, 0), (id(D3B), water, 25, 0)]).await.unwrap();
    let events = "/api/admin/events";
    let plan = || Some(json!({ "villageId": id(V3), "kind": "shortage" }));
    assert_eq!(call(&st, "POST", events, &moderator, plan()).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call(&st, "POST", events, &narrator, plan()).await.0, StatusCode::CREATED);
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    assert_eq!(crate::events::begin::begin_due(&st, now + 5).await.unwrap(), 1);
    let told = || async {
        let (_, body) = call(&st, "GET", &format!("{events}?village={}", id(V3)), &admin, None).await;
        body["events"].as_array().unwrap().iter().filter(|e| e["kind"] == "shortage").cloned().collect::<Vec<_>>()
    };
    assert_eq!(fake.quantity(Holder::warehouse(id(D3A)), "water") + fake.quantity(Holder::warehouse(id(D3B)), "water"), 0);
    assert!(told().await[0]["subject"]["en"].is_string());
    let fed = catalog::list_federations(&st.pool).await.unwrap().remove(0);
    crate::db::planned::end_shortages(&st.pool, fed.id).await.unwrap();
    assert_eq!(told().await.len(), 1, "still short");
    assert_eq!(call(&st, "POST", events, &admin, plan()).await.1["error"], "EVENT_IMPOSSIBLE");
    world::set_stock_levels(&st.pool, &[(id(D3A), water, 40, 0)]).await.unwrap();
    crate::db::planned::end_shortages(&st.pool, fed.id).await.unwrap();
    assert!(told().await.is_empty(), "back at its threshold");

    // A mission written by hand: for the story, or for credits of who offers it.
    let missions = "/api/admin/written-missions";
    let power = catalog::list_federations(&st.pool).await.unwrap().remove(0).political_entity_id;
    let village = world::get_village(&st.pool, id(V3)).await.unwrap().unwrap();
    let mission_of = |issuer: Uuid, credits: i64| Some(json!({
        "issuerId": issuer, "steps": [{ "kind": "visit", "villageId": id(V3) }], "title": { "en": "The old well", "fr": "Le vieux puits" }, "text": { "en": "Go and see.", "fr": "Allez voir." },
        "players": 5, "hours": 48, "credits": credits,
    }));
    let mission = |credits: i64| mission_of(power, credits);
    assert_eq!(call(&st, "POST", missions, &admin, mission_of(Uuid::new_v4(), 0)).await.0, StatusCode::NOT_FOUND, "nobody of the world");

    // A village pays from its own purse, which its power may fill: nothing is created.
    let of_village = format!("{missions}/issuers/{}", village.political_entity_id);
    let (_, body) = call(&st, "GET", &format!("{missions}/issuers"), &narrator, None).await;
    let natures: std::collections::BTreeSet<&str> = body["issuers"].as_array().unwrap().iter().map(|i| i["nature"].as_str().unwrap()).collect();
    assert_eq!(natures.into_iter().collect::<Vec<_>>(), ["company", "power", "village"]);
    let has = |who: Uuid| fake.with(|s| s.wallets.get(&who).copied().unwrap_or(0));
    let (poor, whole) = (has(village.political_entity_id), has(power) + has(village.political_entity_id));
    assert_eq!(call(&st, "POST", missions, &narrator, mission_of(village.political_entity_id, poor + 500)).await.1["error"], "ISSUER_TOO_POOR");
    let funds = Some(json!({ "amount": 500, "requestId": Uuid::new_v4() }));
    assert_eq!(call(&st, "POST", &format!("{of_village}/funds"), &moderator, funds.clone()).await.0, StatusCode::FORBIDDEN);
    for _ in 0..2 {
        let (status, purse) = call(&st, "POST", &format!("{of_village}/funds"), &narrator, funds.clone()).await;
        assert_eq!((status, &purse["balance"]), (StatusCode::CREATED, &json!(poor + 500)), "sent once: {purse}");
    }
    assert_eq!(has(power) + has(village.political_entity_id), whole);
    let (status, own) = call(&st, "POST", missions, &narrator, mission_of(village.political_entity_id, poor + 500)).await;
    assert_eq!((status, &own["issuerName"]), (StatusCode::CREATED, &json!(village.name)), "{own}");
    assert_eq!(has(village.political_entity_id), 0);
    let own_id: Uuid = own["missionId"].as_str().unwrap().parse().unwrap();
    assert_eq!(fake.with(|s| s.missions[&own_id].mission.objectives[0]["payload"]["issuer"]["kind"].clone()), "village");
    let (_, body) = call(&st, "GET", missions, &narrator, None).await;
    assert_eq!(body["missions"].as_array().unwrap().len(), 1, "found under who offers it");
    assert_eq!(call(&st, "DELETE", &format!("{missions}/{own_id}"), &narrator, None).await.0, StatusCode::NO_CONTENT);
    assert_eq!(call(&st, "POST", &format!("{missions}/issuers/{power}/funds"), &narrator, funds).await.0, StatusCode::BAD_REQUEST);

    assert_eq!(call(&st, "POST", missions, &moderator, mission(0)).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call(&st, "POST", missions, &admin, mission(100_001)).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(call(&st, "POST", missions, &narrator, mission(100_000)).await.0, StatusCode::CREATED);
    let (status, made) = call(&st, "POST", missions, &narrator, mission(0)).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let mission_id: Uuid = made["missionId"].as_str().unwrap().parse().unwrap();
    let sent = fake.with(|s| s.missions[&mission_id].mission.clone());
    assert!(sent.rewards.is_empty() && sent.escrow.is_none() && sent.expires_in_hours == Some(48));
    let (_, body) = call(&st, "GET", missions, &narrator, None).await;
    assert_eq!(body["missions"].as_array().unwrap().len(), 2);
    assert_eq!((&body["missions"][0]["titleFr"], &body["missions"][0]["taken"]), (&json!("Le vieux puits"), &json!(false)));
    let paid = body["missions"].as_array().unwrap().iter().find(|m| m["credits"] != 0).unwrap()["missionId"].as_str().unwrap().to_string();
    assert_eq!(call(&st, "DELETE", &format!("{missions}/{paid}"), &moderator, None).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call(&st, "DELETE", &format!("{missions}/{paid}"), &narrator, None).await.0, StatusCode::NO_CONTENT);
    assert_eq!(call(&st, "DELETE", &format!("{missions}/{mission_id}"), &narrator, None).await.0, StatusCode::NO_CONTENT);
    assert_eq!(fake.with(|s| s.missions[&mission_id].status.clone()), "cancelled");
}

#[sqlx::test(migrations = "./migrations")]
async fn a_written_mission_carries_goods(pool: PgPool) {
    let (st, fake) = setup(pool, 1_000_000).await;
    let player = Uuid::new_v4().to_string();
    let narrator = [("x-player-id", player.as_str()), ("x-player-roles", "narrator")];
    let water = catalog::find_resource(&st.pool, Some("water"), None).await.unwrap().unwrap();
    let fed = catalog::list_federations(&st.pool).await.unwrap().remove(0);
    fake.set_quantity(Holder::warehouse(id(D3A)), "water", 100);
    fake.set_quantity(Holder::warehouse(id(D3B)), "water", 30);
    let carry = |quantity: i64| json!({ "kind": "transport", "fromVillageId": id(V3), "villageId": id(V1), "resourceId": water.id, "quantity": quantity });
    let path = "/api/admin/written-missions";
    let write = |steps: Vec<Value>| {
        let body = json!({ "issuerId": fed.political_entity_id, "steps": steps, "title": { "en": "Thirst", "fr": "La soif" }, "text": { "en": "Help.", "fr": "Aidez." }, "players": 2, "hours": 24 });
        let (st, narrator) = (st.clone(), narrator);
        async move { call(&st, "POST", path, &narrator, Some(body)).await }
    };
    let free = || async { crate::simulation::publisher::free_at(&st, id(D3A), Uuid::nil(), &water).await.unwrap() };

    // Go there, carry water away, bring more from anywhere: three objectives, in this order.
    let deliver = json!({ "kind": "deliver", "villageId": id(V1), "resourceId": water.id, "quantity": 1500 });
    let (status, made) = write(vec![json!({ "kind": "visit", "villageId": id(V3) }), carry(60), deliver.clone()]).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    assert_eq!((&made["villageId"], &made["steps"][1]["quantity"]), (&json!(id(V1)), &json!(60)), "it ends where the last step does");
    let mission: Uuid = made["missionId"].as_str().unwrap().parse().unwrap();
    let sent = fake.with(|s| s.missions[&mission].mission.clone());
    assert_eq!((sent.category, sent.kind), ("delivery", "scenario"));
    let told: Vec<_> = sent.objectives.iter().map(|o| (o["type"].as_str().unwrap(), o["order"].as_i64().unwrap())).collect();
    assert_eq!(told, [("visit", 0), ("transport", 1), ("deliver_material", 2)]);
    let transport = &sent.objectives[1];
    assert_eq!((&transport["locationFrom"]["warehouseId"], &transport["params"]["via"], &transport["targetQuantity"]), (&json!(id(D3A)), &json!("warehouse"), &json!(60)));
    assert_ne!(transport["params"]["source"], transport["params"]["zone"]);

    // Nobody else counts on those crates, until the mission is over.
    assert_eq!(free().await, 40);
    assert_eq!(write(vec![carry(41)]).await.1["error"], "INSUFFICIENT_STOCK");
    assert_eq!(write(vec![carry(30), carry(30)]).await.0, StatusCode::CREATED, "the second from the other warehouse");
    fake.with(|s| s.missions.get_mut(&mission).unwrap().status = "completed".into());
    crate::routes::written::settle(&st).await.unwrap();
    assert_eq!(free().await, 70);
    assert_eq!(call(&st, "GET", path, &narrator, None).await.1["missions"].as_array().unwrap().len(), 1);

    let bad = [vec![], vec![deliver; 6], vec![carry(0)], vec![json!({ "kind": "transport", "fromVillageId": id(V1), "villageId": id(V1), "resourceId": water.id, "quantity": 1 })]];
    for steps in bad {
        assert_eq!(write(steps).await.0, StatusCode::BAD_REQUEST);
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn narrators_read_the_economy_and_no_player(pool: PgPool) {
    let (st, _) = setup(pool, 1_000_000).await;
    let player = Uuid::new_v4().to_string();
    let as_ = |role: &'static str| [("x-player-id", player.clone()), ("x-player-roles", role.to_string())];
    let ask = |method: &'static str, path: String, role: &'static str, body: Option<Value>| {
        let (st, who) = (st.clone(), as_(role));
        async move {
            let headers: Vec<(&str, &str)> = who.iter().map(|(k, v)| (*k, v.as_str())).collect();
            call(&st, method, &path, &headers, body).await.0
        }
    };
    for path in ["dashboard", "network", "past?days=1", "village-policies", "population"] {
        assert_eq!(ask("GET", format!("/api/admin/{path}"), "narrator", None).await, StatusCode::OK, "{path}");
        assert_eq!(ask("GET", format!("/api/admin/{path}"), "player", None).await, StatusCode::FORBIDDEN, "{path}");
    }
    assert_eq!(ask("GET", "/api/admin/doings".into(), "narrator", None).await, StatusCode::FORBIDDEN);
    assert_eq!(ask("GET", "/api/admin/doings".into(), "moderator", None).await, StatusCode::OK);
    for path in ["simulation/tick", "simulation/pause", "orders/preview"] {
        assert_eq!(ask("POST", format!("/api/admin/{path}"), "narrator", Some(json!({}))).await, StatusCode::FORBIDDEN, "{path}");
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn warehouse_deliveries(pool: PgPool) {
    let (st, fake) = setup(pool, 1_000_000).await;
    let player = Uuid::new_v4();
    fake.set_quantity(Holder::of("player", player).unwrap(), "water", 2000);
    let body = |key: &str, qty: i64| json!({
        "idempotencyKey": key,
        "warehouse": { "poiUuid": id(D1) },
        "resource": { "code": "water" },
        "quantity": qty,
        "deliverer": { "type": "player", "id": player },
    });
    let (status, res) = call(&st, "POST", "/api/internal/warehouse-deliveries", &[SERVICE], Some(body("k1", 100))).await;
    assert_eq!(status, StatusCode::CREATED, "{res}");
    assert_eq!(res["stock"], 150);
    let (status, _) = call(&st, "POST", "/api/internal/warehouse-deliveries", &[SERVICE], Some(body("k1", 100))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(water(&fake, D1), 150);
    let (status, res) = call(&st, "POST", "/api/internal/warehouse-deliveries", &[SERVICE], Some(body("k1", 5))).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(res["error"], "IDEMPOTENCY_CONFLICT");
    // Capacity 1000 per warehouse: only 850 accepted.
    let (_, res) = call(&st, "POST", "/api/internal/warehouse-deliveries", &[SERVICE], Some(body("k2", 1000))).await;
    assert_eq!(res["acceptedQuantity"], 850);
    assert_eq!(res["rejectedQuantity"], 150);
    let (status, res) = call(&st, "POST", "/api/internal/warehouse-deliveries", &[SERVICE], Some(json!({
        "idempotencyKey": "k3", "warehouse": { "id": id(D3B) }, "resource": { "goodType": "water" },
        "quantity": 5000, "deliverer": { "type": "player", "id": player }
    }))).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(res["error"], "INSUFFICIENT_STOCK");
}

/// A kind is a slug the game can key a translation on; anything else is refused before the database.
#[test]
fn a_kind_is_a_slug() {
    for ok in ["corporation", "federation", "trade_league2"] {
        assert!(catalog::is_kind(ok), "{ok}");
    }
    for bad in ["", "Corporation", "2corp", "méga", "a b", &"x".repeat(33)] {
        assert!(!catalog::is_kind(bad), "{bad}");
    }
}

// ── Off-mission sales (ADR 0017) ─────────────────────────────────────────────

fn sale_body(key: &str, player: Uuid, quantity: i64) -> serde_json::Value {
    json!({ "idempotencyKey": key, "warehouseId": id(D1), "goodType": "water", "quantity": quantity, "playerId": player })
}

/// Paid once at the market price from the treasury, the player told; a replay answers the same sale.
#[sqlx::test(migrations = "./migrations")]
async fn an_off_mission_sale_is_paid_once_and_told(pool: PgPool) {
    let (st, fake) = setup(pool, 1_000_000).await;
    let player = Uuid::new_v4();
    let fed = catalog::list_federations(&st.pool).await.unwrap().remove(0);
    let treasury = fake.with(|s| s.wallets[&fed.political_entity_id]);
    let (status, res) = call(&st, "POST", "/api/internal/warehouse-sales", &[SERVICE], Some(sale_body("sale-1", player, 40))).await;
    assert_eq!(status, StatusCode::CREATED, "{res}");
    let amount = res["amount"].as_i64().unwrap();
    assert!(amount > 0, "{res}");
    assert_eq!(res["paid"], true);
    let (status, again) = call(&st, "POST", "/api/internal/warehouse-sales", &[SERVICE], Some(sale_body("sale-1", player, 40))).await;
    assert_eq!(status, StatusCode::OK, "a replay");
    assert_eq!(again["amount"], amount);
    assert_eq!(fake.with(|s| s.payments.clone()), vec![(player, amount)], "paid once");
    assert_eq!(fake.with(|s| s.wallets[&fed.political_entity_id]), treasury - amount, "debited once");
    assert_eq!(fake.with(|s| s.notifications.len()), 1, "told once");
    assert_eq!(fake.with(|s| s.notifications[0].1["type"].clone()), "warehouse.sale");
}

/// A warehouse buys what it had room for before the drop and no more: the rest stays on its shelf, not
/// paid, and the player is told how much.
#[sqlx::test(migrations = "./migrations")]
async fn a_full_warehouse_buys_only_what_it_had_room_for(pool: PgPool) {
    let (st, fake) = setup(pool, 1_000_000).await;
    let player = Uuid::new_v4();
    let water = catalog::find_resource(&st.pool, Some("water"), None).await.unwrap().unwrap();
    world::upsert_capacity(&st.pool, &world::WarehouseCapacityInput { warehouse_id: id(D1), resource_id: water.id, capacity: Some(1_000) }).await.unwrap();
    // 990 on the shelf, then 40 dropped: 10 fitted.
    fake.set_quantity(Holder::warehouse(id(D1)), "water", 1_030);
    let (status, res) = call(&st, "POST", "/api/internal/warehouse-sales", &[SERVICE], Some(sale_body("sale-full-1", player, 40))).await;
    assert_eq!(status, StatusCode::CREATED, "{res}");
    assert_eq!((res["bought"].as_i64(), res["refused"].as_i64()), (Some(10), Some(30)), "{res}");
    let amount = res["amount"].as_i64().unwrap();
    assert_eq!(amount, crate::routes::sales::amount_for(10, res["unitPrice"].as_f64().unwrap()));
    assert_eq!(fake.with(|s| s.payments.clone()), vec![(player, amount)]);
    let notice = fake.with(|s| s.notifications[0].1.clone());
    assert_eq!((notice["data"]["quantity"].as_i64(), notice["data"]["refused"].as_i64()), (Some(10), Some(30)));
    // Full before the drop: nothing is bought, nothing is paid, and the player is told that too.
    fake.set_quantity(Holder::warehouse(id(D1)), "water", 1_070);
    let (status, res) = call(&st, "POST", "/api/internal/warehouse-sales", &[SERVICE], Some(sale_body("sale-full-2", player, 40))).await;
    assert_eq!(status, StatusCode::CREATED, "{res}");
    assert_eq!((res["bought"].as_i64(), res["amount"].as_i64(), res["paid"].as_bool()), (Some(0), Some(0), Some(true)), "{res}");
    assert_eq!(fake.with(|s| s.payments.len()), 1, "nothing more paid");
    assert_eq!(fake.with(|s| s.notifications.len()), 2);
    // A replay answers what was decided, whatever the shelf holds now.
    fake.set_quantity(Holder::warehouse(id(D1)), "water", 0);
    let (_, again) = call(&st, "POST", "/api/internal/warehouse-sales", &[SERVICE], Some(sale_body("sale-full-1", player, 40))).await;
    assert_eq!(again["bought"].as_i64(), Some(10));
}

/// The credit fails after the treasury was debited (a role missing, a frozen account): nothing is lost,
/// the same key pays what is left to pay, at the price recorded the first time.
#[sqlx::test(migrations = "./migrations")]
async fn a_sale_whose_credit_failed_is_paid_by_a_replay(pool: PgPool) {
    let (st, fake) = setup(pool, 1_000_000).await;
    let player = Uuid::new_v4();
    let fed = catalog::list_federations(&st.pool).await.unwrap().remove(0);
    let treasury = fake.with(|s| s.wallets[&fed.political_entity_id]);
    fake.with(|s| s.failing_credits = 1);
    let (status, res) = call(&st, "POST", "/api/internal/warehouse-sales", &[SERVICE], Some(sale_body("sale-2", player, 40))).await;
    assert!(status.is_client_error() || status.is_server_error(), "the credit failed: {status} {res}");
    assert!(fake.with(|s| s.payments.is_empty()));
    let debited = treasury - fake.with(|s| s.wallets[&fed.political_entity_id]);
    assert!(debited > 0, "the treasury was debited");
    let (status, res) = call(&st, "POST", "/api/internal/warehouse-sales", &[SERVICE], Some(sale_body("sale-2", player, 40))).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["paid"], true);
    assert_eq!(fake.with(|s| s.payments.clone()), vec![(player, debited)], "the player gets what the treasury gave");
    assert_eq!(treasury - fake.with(|s| s.wallets[&fed.political_entity_id]), debited, "and the treasury gave it once");
    assert_eq!(fake.with(|s| s.notifications.len()), 1);
}

/// A key is one sale: another player or another quantity under it is refused.
#[sqlx::test(migrations = "./migrations")]
async fn a_sale_key_used_for_another_sale_is_refused(pool: PgPool) {
    let (st, fake) = setup(pool, 1_000_000).await;
    let player = Uuid::new_v4();
    let (status, _) = call(&st, "POST", "/api/internal/warehouse-sales", &[SERVICE], Some(sale_body("sale-3", player, 40))).await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, res) = call(&st, "POST", "/api/internal/warehouse-sales", &[SERVICE], Some(sale_body("sale-3", player, 41))).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(res["error"], "IDEMPOTENCY_CONFLICT");
    let (status, _) = call(&st, "POST", "/api/internal/warehouse-sales", &[SERVICE], Some(sale_body("sale-3", Uuid::new_v4(), 40))).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(fake.with(|s| s.payments.len()), 1);
}

/// A treasury that cannot pay mints a batch first, as for a mission's escrow.
#[sqlx::test(migrations = "./migrations")]
async fn a_sale_the_treasury_cannot_pay_mints_first(pool: PgPool) {
    let (st, fake) = setup(pool, 1_000_000).await;
    let player = Uuid::new_v4();
    let fed = catalog::list_federations(&st.pool).await.unwrap().remove(0);
    fake.with(|s| {
        s.wallets.insert(fed.political_entity_id, 0);
        s.minted.clear();
    });
    let (status, res) = call(&st, "POST", "/api/internal/warehouse-sales", &[SERVICE], Some(sale_body("sale-4", player, 40))).await;
    assert_eq!(status, StatusCode::CREATED, "{res}");
    assert_eq!(fake.with(|s| s.minted.len()), 1, "one batch");
    assert_eq!(fake.with(|s| s.payments.len()), 1);
}

/// Refused before any money moves: an unknown warehouse or good, nothing to sell.
#[sqlx::test(migrations = "./migrations")]
async fn a_sale_of_nothing_or_nowhere_is_refused(pool: PgPool) {
    let (st, fake) = setup(pool, 1_000_000).await;
    let player = Uuid::new_v4();
    let (status, _) = call(&st, "POST", "/api/internal/warehouse-sales", &[SERVICE], Some(sale_body("sale-5", player, 0))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let mut elsewhere = sale_body("sale-6", player, 5);
    elsewhere["warehouseId"] = json!(Uuid::new_v4());
    let (status, _) = call(&st, "POST", "/api/internal/warehouse-sales", &[SERVICE], Some(elsewhere)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let mut unknown = sale_body("sale-7", player, 5);
    unknown["goodType"] = json!("moon_cheese");
    let (status, _) = call(&st, "POST", "/api/internal/warehouse-sales", &[SERVICE], Some(unknown)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(fake.with(|s| s.payments.is_empty()));
}

// ── Population engine ────────────────────────────────────────────────────────

#[sqlx::test(migrations = "./migrations")]
async fn the_population_engine_is_off_until_started(pool: PgPool) {
    let (st, _fake) = setup(pool, 1_000_000).await;
    let report = simulation::tick(&st, true).await.unwrap();
    assert_eq!(report.population_steps, 0);
    assert!(crate::db::population::load_cohorts(&st.pool).await.unwrap().is_empty());
}

#[sqlx::test(migrations = "./migrations")]
async fn started_the_engine_replays_whole_hours_and_keeps_the_cohorts(pool: PgPool) {
    use crate::db::population as db;
    let (st, _fake) = setup(pool, 1_000_000).await;
    db::set_enabled(&st.pool, true).await.unwrap();
    db::set_seed(&st.pool, 42).await.unwrap();
    // The first tick only starts the clock.
    assert_eq!(simulation::tick(&st, true).await.unwrap().population_steps, 0);
    assert!(db::state(&st.pool).await.unwrap().last_step_at.is_some());
    // Five hours later: five steps.
    sqlx::query("UPDATE population_state SET last_step_at = now() - interval '5 hours 10 minutes'").execute(&st.pool).await.unwrap();
    let report = simulation::tick(&st, true).await.unwrap();
    assert_eq!(report.population_steps, 5, "{:?}", report.errors);
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    let cohorts = db::load_cohorts(&st.pool).await.unwrap();
    assert_eq!(cohorts.len(), 3, "the three villages with a depot are simulated (not the one without)");
    let v1 = cohorts[&id(V1)];
    assert!((350..650).contains(&v1.total()), "starts from the village's 500: {v1:?}");
    assert!(v1.adult > v1.child && v1.child > 0 && v1.elder > 0);
    assert!(report.population_total > 0);
    let years = db::state(&st.pool).await.unwrap().years;
    assert!((years - 5.0 / 24.0).abs() < 1e-9, "{years}");
    assert!(!db::history(&st.pool, Some(id(V1)), 10).await.unwrap().is_empty());
    // Nothing is due right after: no step, the cohorts stay.
    assert_eq!(simulation::tick(&st, true).await.unwrap().population_steps, 0);
    assert_eq!(db::load_cohorts(&st.pool).await.unwrap()[&id(V1)], v1);
}

#[sqlx::test(migrations = "./migrations")]
async fn a_long_stop_is_capped_and_the_rest_is_dropped(pool: PgPool) {
    use crate::db::population as db;
    let (st, _fake) = setup(pool, 1_000_000).await;
    db::set_enabled(&st.pool, true).await.unwrap();
    simulation::tick(&st, true).await.unwrap();
    sqlx::query("UPDATE population_state SET last_step_at = now() - interval '10 days'").execute(&st.pool).await.unwrap();
    assert_eq!(simulation::tick(&st, true).await.unwrap().population_steps, 24);
    assert_eq!(simulation::tick(&st, true).await.unwrap().population_steps, 0, "not replayed later");
}

#[sqlx::test(migrations = "./migrations")]
async fn settings_layer_by_village_over_type_over_default(pool: PgPool) {
    use crate::db::population as db;
    use crate::population::Settings;
    let (st, _fake) = setup(pool, 1_000_000).await;
    db::put_setting(&st.pool, "default", "", "birth_rate", 0.05).await.unwrap();
    db::put_setting(&st.pool, "type", "mining", "birth_rate", 0.06).await.unwrap();
    db::put_setting(&st.pool, "village", &id(V1).to_string(), "birth_rate", 0.07).await.unwrap();
    let layers = db::load_settings(&st.pool).await.unwrap();
    let empty = Default::default();
    let ty = layers.by_type.get("mining").unwrap();
    assert_eq!(Settings::layered(&[&layers.default]).get("birth_rate"), 0.05);
    assert_eq!(Settings::layered(&[&layers.default, ty]).get("birth_rate"), 0.06);
    assert_eq!(Settings::layered(&[&layers.default, ty, layers.by_village.get(&id(V1)).unwrap_or(&empty)]).get("birth_rate"), 0.07);
    assert!(db::delete_setting(&st.pool, "village", &id(V1).to_string(), "birth_rate").await.unwrap());
}

#[sqlx::test(migrations = "./migrations")]
async fn a_per_thousand_flow_follows_the_village_population(pool: PgPool) {
    let (st, _fake) = setup(pool, 1_000_000).await;
    let water_id = catalog::find_resource(&st.pool, Some("water"), None).await.unwrap().unwrap().id;
    let flow = world::create_flow(&st.pool, &world::FlowInput { village_id: id(V2), resource_id: water_id, rate_per_hour: -20.0, per_thousand: true, source: "manual".into(), label: None }).await.unwrap();
    let pop = world::get_village(&st.pool, id(V2)).await.unwrap().unwrap().population as f64;
    assert!((flow.rate_per_hour - (-20.0 * pop / 1000.0)).abs() < 1e-9);
    assert_eq!(flow.stored_rate_per_hour, -20.0);
    sqlx::query("UPDATE villages SET population = population * 2 WHERE id = $1").bind(id(V2)).execute(&st.pool).await.unwrap();
    let after = world::list_flows(&st.pool, Some(id(V2)), None).await.unwrap().into_iter().find(|f| f.id == flow.id).unwrap();
    assert!((after.rate_per_hour - 2.0 * flow.rate_per_hour).abs() < 1e-9, "the tick sees the new population");
}

#[sqlx::test(migrations = "./migrations")]
async fn the_engine_founds_notables_with_a_fund_and_posts(pool: PgPool) {
    use crate::db::population as db;
    let (st, _fake) = setup(pool, 1_000_000).await;
    db::put_setting(&st.pool, "default", "", "notable_start_share", 0.1).await.unwrap();
    db::put_setting(&st.pool, "default", "", "fund_start_per_capita", 2.0).await.unwrap();
    db::put_setting(&st.pool, "default", "", "post_vacancy_years", 0.0).await.unwrap();
    db::set_enabled(&st.pool, true).await.unwrap();
    simulation::tick(&st, true).await.unwrap();
    for _ in 0..5 {
        sqlx::query("UPDATE population_state SET last_step_at = now() - interval '24 hours 10 minutes'").execute(&st.pool).await.unwrap();
        let r = simulation::tick(&st, true).await.unwrap();
        assert!(r.errors.is_empty(), "{:?}", r.errors);
    }
    let alive = db::list_notables(&st.pool, Some(id(V1)), true, 1000).await.unwrap();
    let cohorts = db::load_cohorts(&st.pool).await.unwrap()[&id(V1)];
    assert!(!alive.is_empty() && (alive.len() as i64) < cohorts.adult, "{} notables for {cohorts:?}", alive.len());
    // The invariant of the fund: shares = what it held, nothing created (money moves, none enters in observation).
    let (anonymous, commune): (i64, i64) = sqlx::query_as("SELECT anonymous_share, to_commune FROM village_funds WHERE village_id = $1").bind(id(V1)).fetch_one(&st.pool).await.unwrap();
    let shares: i64 = alive.iter().map(|n| n.wealth_share).sum::<i64>() + anonymous + commune;
    assert_eq!(shares, 2 * 500, "the start fund of the village, whatever happened to its notables");
    let posts: Vec<(String, Option<Uuid>)> = sqlx::query_as("SELECT post, holder FROM village_posts WHERE village_id = $1 ORDER BY post").bind(id(V1)).fetch_all(&st.pool).await.unwrap();
    assert_eq!(posts.iter().map(|p| p.0.as_str()).collect::<Vec<_>>(), vec!["mayor", "merchant"]);
    assert!(posts.iter().all(|p| p.1.is_some_and(|h| alive.iter().any(|n| n.id == h))), "held by a living notable: {posts:?}");
    // The API listing sees them.
    assert!(db::list_notables(&st.pool, None, true, 5000).await.unwrap().len() >= alive.len());
}

/// A measurement, not a test: what the real tick (database included) costs at a population per village.
/// `DATABASE_URL=... POP_TIERS=250,1000,5000 cargo test --release tick_cost_by_tier -- --ignored --nocapture`
#[sqlx::test(migrations = "./migrations")]
#[ignore = "a measurement, run by hand"]
async fn tick_cost_by_tier(pool: PgPool) {
    use crate::db::population as db;
    let (st, _fake) = setup(pool, 1_000_000).await;
    let tiers: Vec<i64> = std::env::var("POP_TIERS").ok().map(|v| v.split(',').filter_map(|t| t.trim().parse().ok()).collect()).unwrap_or_else(|| vec![250, 1_000, 5_000, 20_000]);
    let villages: i64 = sqlx::query_scalar("SELECT count(*) FROM villages").fetch_one(&st.pool).await.unwrap();
    db::put_setting(&st.pool, "default", "", "notable_start_share", 0.01).await.unwrap();
    db::put_setting(&st.pool, "default", "", "post_storekeeper", 5.0).await.unwrap();
    db::set_enabled(&st.pool, true).await.unwrap();
    println!("\n{villages} villages");
    println!("{:>10} {:>11} {:>9} {:>16} {:>18}", "per village", "notables", "founding", "ms/tick (steady)", "ms/tick (a day)");
    for tier in tiers {
        for t in ["notables", "population_cohorts", "village_funds", "village_posts", "population_embodiments"] {
            sqlx::query(&format!("TRUNCATE {t} CASCADE")).execute(&st.pool).await.ok();
        }
        sqlx::query("UPDATE villages SET population = $1").bind(tier).execute(&st.pool).await.unwrap();
        sqlx::query("UPDATE population_state SET years = 0, last_step_at = NULL").execute(&st.pool).await.unwrap();
        let started = std::time::Instant::now();
        simulation::tick(&st, true).await.unwrap();
        let founding = started.elapsed().as_secs_f64() * 1000.0;
        let mut one = 0.0;
        for _ in 0..5 {
            sqlx::query("UPDATE population_state SET last_step_at = now() - interval '1 hour 1 minute'").execute(&st.pool).await.unwrap();
            let started = std::time::Instant::now();
            simulation::tick(&st, true).await.unwrap();
            one += started.elapsed().as_secs_f64() * 1000.0 / 5.0;
        }
        sqlx::query("UPDATE population_state SET last_step_at = now() - interval '24 hours 1 minute'").execute(&st.pool).await.unwrap();
        let started = std::time::Instant::now();
        simulation::tick(&st, true).await.unwrap();
        let day = started.elapsed().as_secs_f64() * 1000.0;
        let notables: i64 = sqlx::query_scalar("SELECT count(*) FROM notables WHERE died_years IS NULL").fetch_one(&st.pool).await.unwrap();
        println!("{tier:>10} {notables:>11} {founding:>9.0} {one:>16.0} {day:>18.0}");
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn a_test_tier_starts_the_population_over_at_a_size_per_village(pool: PgPool) {
    use crate::db::population as db;
    let (st, _fake) = setup(pool, 1_000_000).await;
    let admin = [("x-player-id", "00000000-0000-0000-0000-0000000000ad"), ("x-player-roles", "admin")];
    db::put_setting(&st.pool, "default", "", "notable_start_share", 0.1).await.unwrap();
    db::set_enabled(&st.pool, true).await.unwrap();
    simulation::tick(&st, true).await.unwrap();
    for _ in 0..2 {
        sqlx::query("UPDATE population_state SET last_step_at = now() - interval '24 hours 10 minutes'").execute(&st.pool).await.unwrap();
        simulation::tick(&st, true).await.unwrap();
    }
    assert!(!db::list_notables(&st.pool, None, true, 5000).await.unwrap().is_empty());
    // Refused without the confirmation, out of range, or by a non-admin.
    assert_eq!(call(&st, "POST", "/api/admin/population/reset", &admin, Some(json!({ "perVillage": 2000, "confirm": false }))).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(call(&st, "POST", "/api/admin/population/reset", &admin, Some(json!({ "perVillage": 0, "confirm": true }))).await.0, StatusCode::BAD_REQUEST);
    let player = [("x-player-id", "00000000-0000-0000-0000-000000000077")];
    assert_eq!(call(&st, "POST", "/api/admin/population/reset", &player, Some(json!({ "confirm": true }))).await.0, StatusCode::FORBIDDEN);
    assert!(!db::list_notables(&st.pool, None, true, 5000).await.unwrap().is_empty(), "nothing was lost by the refusals");
    // Confirmed: emptied, the clock at zero, every village at the size.
    let (status, _) = call(&st, "POST", "/api/admin/population/reset", &admin, Some(json!({ "perVillage": 2000, "confirm": true }))).await;
    assert_eq!(status, StatusCode::OK);
    assert!(db::list_notables(&st.pool, None, false, 5000).await.unwrap().is_empty());
    assert!(db::load_cohorts(&st.pool).await.unwrap().is_empty());
    assert_eq!(db::state(&st.pool).await.unwrap().years, 0.0);
    let sizes: Vec<i64> = sqlx::query_scalar("SELECT DISTINCT population FROM villages").fetch_all(&st.pool).await.unwrap();
    assert_eq!(sizes, vec![2000]);
    // One village alone: the others keep theirs.
    simulation::tick(&st, true).await.unwrap();
    let before = db::load_cohorts(&st.pool).await.unwrap();
    let (status, _) = call(&st, "POST", "/api/admin/population/reset", &admin, Some(json!({ "perVillage": 300, "villageId": id(V1), "confirm": true }))).await;
    assert_eq!(status, StatusCode::OK);
    let after = db::load_cohorts(&st.pool).await.unwrap();
    assert!(!after.contains_key(&id(V1)), "that village starts over");
    assert_eq!(after.get(&id(V2)), before.get(&id(V2)), "the others are untouched");
    assert_eq!(call(&st, "POST", "/api/admin/population/reset", &admin, Some(json!({ "villageId": Uuid::from_u128(0xdead), "confirm": true }))).await.0, StatusCode::NOT_FOUND);
    simulation::tick(&st, true).await.unwrap();
    assert_eq!(db::load_cohorts(&st.pool).await.unwrap()[&id(V1)].total(), 300, "refounded at its own size");
    // Everything again: the engine founds its cohorts from the size.
    call(&st, "POST", "/api/admin/population/reset", &admin, Some(json!({ "perVillage": 2000, "confirm": true }))).await;
    // And the engine founds its cohorts again from that size.
    simulation::tick(&st, true).await.unwrap();
    let cohorts = db::load_cohorts(&st.pool).await.unwrap();
    assert!(cohorts.values().all(|c| c.total() == 2000), "{cohorts:?}");
    // A village is given inhabitants without starting over; its ages keep their shares.
    let here = format!("/api/admin/villages/{}", id(V2));
    let (status, said) = call(&st, "PUT", &here, &admin, Some(json!({ "population": 1234 }))).await;
    assert_eq!(status, StatusCode::OK, "{said}");
    let (_, facts) = call(&st, "GET", &format!("/api/villages/{}/population", id(V2)), &admin, None).await;
    assert_eq!(facts["total"], 1234);
    assert_eq!(call(&st, "PUT", &here, &admin, Some(json!({ "population": -1 }))).await.0, StatusCode::BAD_REQUEST);
}

#[sqlx::test(migrations = "./migrations")]
async fn an_admin_names_the_holder_of_a_post_by_hand(pool: PgPool) {
    use crate::db::population as db;
    let (st, _fake) = setup(pool, 1_000_000).await;
    let admin = [("x-player-id", "00000000-0000-0000-0000-0000000000ad"), ("x-player-roles", "admin")];
    db::put_setting(&st.pool, "default", "", "notable_start_share", 0.1).await.unwrap();
    db::put_setting(&st.pool, "default", "", "post_storekeeper", 1.0).await.unwrap();
    db::put_setting(&st.pool, "default", "", "post_vacancy_years", 1000.0).await.unwrap();
    db::set_enabled(&st.pool, true).await.unwrap();
    simulation::tick(&st, true).await.unwrap();
    for _ in 0..5 {
        sqlx::query("UPDATE population_state SET last_step_at = now() - interval '24 hours 10 minutes'").execute(&st.pool).await.unwrap();
        simulation::tick(&st, true).await.unwrap();
    }
    let alive = db::list_notables(&st.pool, Some(id(V1)), true, 1000).await.unwrap();
    let years = db::state(&st.pool).await.unwrap().years;
    let n = alive.iter().find(|a| years - a.born_years >= 15.0).expect("an adult notable").id;
    let path = format!("/api/admin/villages/{}/posts/storekeeper", id(V1));
    // The delay is long: the village's own rule fills nothing, only the hand does.
    let (status, body) = call(&st, "PUT", &path, &admin, Some(json!({ "notableId": n }))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let posts = db::list_posts(&st.pool, Some(id(V1))).await.unwrap();
    assert_eq!(posts.iter().find(|p| p.post == "storekeeper").unwrap().holder, Some(n));
    // Unknown post, notable of another village, no admin: refused.
    assert_eq!(call(&st, "PUT", &format!("/api/admin/villages/{}/posts/pirate", id(V1)), &admin, Some(json!({ "notableId": n }))).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(call(&st, "PUT", &format!("/api/admin/villages/{}/posts/storekeeper", id(V2)), &admin, Some(json!({ "notableId": n }))).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(call(&st, "PUT", &path, &[("x-player-id", "00000000-0000-0000-0000-000000000077")], Some(json!({ "notableId": n }))).await.0, StatusCode::FORBIDDEN);
    // Another slot of the same trade: named separately; a slot number that does not exist is refused.
    assert_eq!(call(&st, "PUT", &format!("/api/admin/villages/{}/posts/storekeeper_2", id(V1)), &admin, Some(json!({ "notableId": n }))).await.0, StatusCode::OK);
    for bad in ["storekeeper_1", "storekeeper_0", "storekeeper_x", "mayor_999x"] {
        assert_eq!(call(&st, "PUT", &format!("/api/admin/villages/{}/posts/{bad}", id(V1)), &admin, Some(json!({ "notableId": n }))).await.0, StatusCode::BAD_REQUEST, "{bad}");
    }
    // Leaving it vacant.
    assert_eq!(call(&st, "PUT", &path, &admin, Some(json!({ "notableId": null }))).await.0, StatusCode::OK);
    assert_eq!(db::list_posts(&st.pool, Some(id(V1))).await.unwrap().iter().find(|p| p.post == "storekeeper").unwrap().holder, None);
}

#[sqlx::test(migrations = "./migrations")]
async fn the_game_reads_the_facts_of_a_village_and_says_where_players_are(pool: PgPool) {
    use crate::db::population as db;
    let (st, _fake) = setup(pool, 1_000_000).await;
    let player = [("x-player-id", "00000000-0000-0000-0000-000000000077")];
    let path = format!("/api/villages/{}/population", id(V1));
    // Engine off: the world file's population, flagged as not live.
    let (status, res) = call(&st, "GET", &path, &player, None).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["live"], false);
    assert_eq!(res["total"], 500);
    assert_eq!(res["playersPresent"], 0);
    assert_eq!((res["revision"].as_i64(), res["crowd"].as_i64()), (Some(0), Some(500)), "not live: nothing moves, the revision stays 0");
    assert_eq!(res["drawCap"], 300, "the display budget, by default");
    db::put_setting(&st.pool, "village", &id(V1).to_string(), "crowd_draw_cap", 900.0).await.unwrap();
    let (_, res) = call(&st, "GET", &path, &player, None).await;
    assert_eq!(res["drawCap"], 900, "set for one village, it is read by the game");
    db::delete_setting(&st.pool, "village", &id(V1).to_string(), "crowd_draw_cap").await.unwrap();
    // Its mix of statuses: the lore's by default, more refugees where some are taken in.
    assert_eq!(res["statuses"], json!({ "refugee": 0.09, "worker": 0.03, "foreman": 0.03 }));
    let convoy = &res["events"]["convoy"];
    assert_eq!(convoy["share"], 0.04);
    assert!(convoy["number"].as_u64() > Some(0) && convoy["until"].as_i64() > convoy["at"].as_i64(), "{convoy}");
    db::put_setting(&st.pool, "village", &id(V1).to_string(), "status_refugee_share", 0.4).await.unwrap();
    let (_, res) = call(&st, "GET", &path, &player, None).await;
    assert_eq!(res["statuses"]["refugee"], 0.44);
    db::put_setting(&st.pool, "village", &id(V1).to_string(), "event_convoy_every_days", 0.0).await.unwrap();
    let (_, res) = call(&st, "GET", &path, &player, None).await;
    assert_eq!((&res["statuses"]["refugee"], &res["events"]["convoy"]), (&json!(0.4), &json!(null)), "no convoy, nobody from one");
    db::delete_setting(&st.pool, "village", &id(V1).to_string(), "event_convoy_every_days").await.unwrap();
    db::delete_setting(&st.pool, "village", &id(V1).to_string(), "status_refugee_share").await.unwrap();
    // Unknown village.
    let (status, _) = call(&st, "GET", &format!("/api/villages/{}/population", Uuid::from_u128(0xdead)), &player, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // The game server says where players are (a village the simulator does not know is skipped).
    let body = json!({ "villages": [{ "villageId": id(V1), "players": 3 }, { "villageId": Uuid::from_u128(0xdead), "players": 1 }] });
    let (status, res) = call(&st, "PUT", "/api/internal/population/presence", &[SERVICE], Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["saved"], 1);
    let (_, res) = call(&st, "GET", &path, &player, None).await;
    assert_eq!(res["playersPresent"], 3);
    // The list is replaced, not merged.
    call(&st, "PUT", "/api/internal/population/presence", &[SERVICE], Some(json!({ "villages": [] }))).await;
    let (_, res) = call(&st, "GET", &path, &player, None).await;
    assert_eq!(res["playersPresent"], 0);
    let (status, _) = call(&st, "PUT", "/api/internal/population/presence", &[SERVICE], Some(json!({ "villages": [{ "villageId": id(V1), "players": -1 }] }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // Once the engine runs the figures are live and the seed is stable.
    db::set_enabled(&st.pool, true).await.unwrap();
    simulation::tick(&st, true).await.unwrap();
    sqlx::query("UPDATE population_state SET last_step_at = now() - interval '2 hours 5 minutes'").execute(&st.pool).await.unwrap();
    simulation::tick(&st, true).await.unwrap();
    let (_, a) = call(&st, "GET", &path, &player, None).await;
    assert_eq!(a["live"], true);
    assert!(a["notables"].as_i64().unwrap() >= 1);
    let (_, b) = call(&st, "GET", &path, &player, None).await;
    assert_eq!(a["identitySeed"], b["identitySeed"]);
    // Two machines that ask the same moment hold the very same figures, and the figures name their step.
    assert_eq!(a, b);
    assert!(a["revision"].as_i64().unwrap() > 0);
    assert_eq!(a["crowd"].as_i64().unwrap(), crate::db::population::crowd_size(a["total"].as_i64().unwrap(), a["notables"].as_i64().unwrap()));
    // The next tick moves the revision, not the identity seed.
    sqlx::query("UPDATE population_state SET last_step_at = now() - interval '1 hour 5 minutes'").execute(&st.pool).await.unwrap();
    simulation::tick(&st, true).await.unwrap();
    let (_, c) = call(&st, "GET", &path, &player, None).await;
    assert!(c["revision"].as_i64().unwrap() > a["revision"].as_i64().unwrap());
    assert_eq!(c["identitySeed"], a["identitySeed"]);
}

#[sqlx::test(migrations = "./migrations")]
async fn the_living_population_drives_per_thousand_flows_only_when_coupled(pool: PgPool) {
    use crate::db::population as db;
    use crate::population::Cohorts;
    let (st, _fake) = setup(pool, 1_000_000).await;
    let water_id = catalog::find_resource(&st.pool, Some("water"), None).await.unwrap().unwrap().id;
    let flow = world::create_flow(&st.pool, &world::FlowInput { village_id: id(V2), resource_id: water_id, rate_per_hour: -10.0, per_thousand: true, source: "manual".into(), label: None }).await.unwrap();
    let world_pop = world::get_village(&st.pool, id(V2)).await.unwrap().unwrap().population as f64;
    db::save_cohorts(&mut st.pool.acquire().await.unwrap(), id(V2), &Cohorts { child: 100, adult: 300, elder: 100 }).await.unwrap();
    let rate = |st: &AppState| {
        let pool = st.pool.clone();
        async move { world::list_flows(&pool, Some(id(V2)), None).await.unwrap().into_iter().find(|f| f.id == flow.id).unwrap().rate_per_hour }
    };
    assert!((rate(&st).await - (-10.0 * world_pop / 1000.0)).abs() < 1e-9, "cohorts exist but the coupling is off");
    db::put_setting(&st.pool, "default", "", "couple_economy", 1.0).await.unwrap();
    assert!((rate(&st).await - (-5.0)).abs() < 1e-9, "500 living people");
    db::save_cohorts(&mut st.pool.acquire().await.unwrap(), id(V2), &Cohorts { child: 200, adult: 600, elder: 200 }).await.unwrap();
    assert!((rate(&st).await - (-10.0)).abs() < 1e-9, "follows the population");
    db::put_setting(&st.pool, "default", "", "couple_economy", 0.0).await.unwrap();
    assert!((rate(&st).await - (-10.0 * world_pop / 1000.0)).abs() < 1e-9, "switched off again");
}

#[sqlx::test(migrations = "./migrations")]
async fn post_holders_are_asked_for_in_a_body_and_the_move_is_followed(pool: PgPool) {
    use crate::db::population as db;
    let (st, _fake) = setup(pool, 1_000_000).await;
    db::put_setting(&st.pool, "default", "", "notable_start_share", 0.1).await.unwrap();
    db::put_setting(&st.pool, "default", "", "post_vacancy_years", 0.0).await.unwrap();
    db::set_enabled(&st.pool, true).await.unwrap();
    simulation::tick(&st, true).await.unwrap();
    sqlx::query("UPDATE population_state SET last_step_at = now() - interval '3 hours 5 minutes'").execute(&st.pool).await.unwrap();
    simulation::tick(&st, true).await.unwrap();
    let (status, res) = call(&st, "GET", &format!("/api/internal/population/embodiments?village={}", id(V1)), &[SERVICE], None).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    let items = res["items"].as_array().unwrap();
    assert!(!items.is_empty() && items.len() <= 2, "at most the mayor and the merchant: {res}");
    assert!(items.iter().all(|e| e["state"] == "requested" && e["post"].is_string() && e["appearanceUuid"].is_string()));
    let notable = items[0]["notableId"].as_str().unwrap().to_string();
    let path = format!("/api/internal/population/embodiments/{notable}");
    let npc = Uuid::from_u128(0x99);
    let (status, res) = call(&st, "PUT", &path, &[SERVICE], Some(json!({ "state": "embodied" }))).await;
    assert_eq!(status, StatusCode::CONFLICT, "requested cannot jump to embodied: {res}");
    let (status, res) = call(&st, "PUT", &path, &[SERVICE], Some(json!({ "state": "arriving", "npcId": npc }))).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    let (_, res) = call(&st, "PUT", &path, &[SERVICE], Some(json!({ "state": "embodied", "arrivalVillageId": id(V2) }))).await;
    assert_eq!((res["state"].as_str(), res["npcId"].as_str().map(str::to_string)), (Some("embodied"), Some(npc.to_string())));
    assert_eq!(res["arrivalVillageId"], json!(id(V2)), "the village Horizon chose, noted after the arrival");
    assert_eq!(res["appearanceUuid"], json!(npc), "the notable takes the face of the NPC that embodies it");
    let listed = db::list_notables(&st.pool, Some(id(V1)), true, 1000).await.unwrap();
    let bodies: Vec<_> = listed.iter().filter_map(|n| n.npc_id.map(|body| (n.id.to_string(), body))).collect();
    assert_eq!(bodies, [(notable.clone(), npc)], "only who has a body in the game leads to it");
    let (status, _) = call(&st, "PUT", &path, &[SERVICE], Some(json!({ "state": "nonsense" }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(&st, "PUT", &format!("/api/internal/population/embodiments/{}", Uuid::from_u128(1)), &[SERVICE], Some(json!({ "state": "arriving" }))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // A notable who dies is released, its NPC detached.
    sqlx::query("UPDATE notables SET died_years = 1 WHERE id = $1").bind(notable.parse::<Uuid>().unwrap()).execute(&st.pool).await.unwrap();
    let (_, res) = call(&st, "GET", &format!("/api/internal/population/embodiments?village={}", id(V1)), &[SERVICE], None).await;
    let dead = res["items"].as_array().unwrap().iter().find(|e| e["notableId"] == json!(notable)).unwrap();
    assert_eq!(dead["state"], "released");
}

#[sqlx::test(migrations = "./migrations")]
async fn the_crowd_earns_and_spends_only_when_switched_on(pool: PgPool) {
    use crate::db::population as db;
    let (st, _fake) = setup(pool, 1_000_000).await;
    let st = AppState { cfg: Arc::new(Config { sim_time_scale: 1.0, ..config() }), ..st }; // pay follows the game's hours
    db::set_enabled(&st.pool, true).await.unwrap();
    simulation::tick(&st, true).await.unwrap();
    let three_hours_later = || async {
        sqlx::query("UPDATE population_state SET last_step_at = now() - interval '3 hours 5 minutes'").execute(&st.pool).await.unwrap();
        let r = simulation::tick(&st, true).await.unwrap();
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        db::list_economy(&st.pool, Some(id(V1))).await.unwrap().remove(0)
    };
    for (key, value) in [("pay_worker_hour", 12.0), ("pay_itinerant_day", 60.0), ("crowd_spend_share_day", 0.25)] {
        db::put_setting(&st.pool, "default", "", key, value).await.unwrap();
    }
    let off = three_hours_later().await;
    assert_eq!((off.fund, off.wages_paid, off.spent), (0, 0, 0), "amounts without the switch move nothing");
    db::put_setting(&st.pool, "village", &id(V1).to_string(), "crowd_economy", 1.0).await.unwrap();
    let on = three_hours_later().await;
    assert!(on.wages_paid > 0 && on.spent > 0, "{on:?}");
    assert_eq!(on.fund + on.spent + on.imported, on.wages_paid, "money is moved, never made");
    let books = db::power_books(&st.pool).await.unwrap().remove(0);
    assert_eq!((books.wages_paid, books.returned, books.unaccounted), (on.wages_paid, on.spent, 0), "{books:?}");
    let other = db::list_economy(&st.pool, Some(id(V2))).await.unwrap().remove(0);
    assert_eq!(other.wages_paid, 0, "one village at a time");
    let later = three_hours_later().await;
    assert!(later.wages_paid > on.wages_paid, "the ledger is read back: {later:?}");
}

/// A forecast writes nothing, and says what the engine then does.
#[sqlx::test(migrations = "./migrations")]
async fn a_forecast_tries_settings_without_saving_them(pool: PgPool) {
    use crate::db::population as db;
    let (st, _fake) = setup(pool, 1_000_000).await;
    let st = AppState { cfg: Arc::new(Config { sim_time_scale: 1.0, ..config() }), ..st };
    db::set_enabled(&st.pool, true).await.unwrap();
    for (key, value) in [("crowd_economy", 1.0), ("pay_worker_hour", 12.0), ("pay_itinerant_day", 60.0), ("crowd_spend_share_day", 0.25)] {
        db::put_setting(&st.pool, "default", "", key, value).await.unwrap();
    }
    simulation::tick(&st, true).await.unwrap();
    let uri = format!("/api/admin/villages/{}/forecast", id(V1));
    let ask = |body: Value| {
        let (st, uri) = (st.clone(), uri.clone());
        async move { call(&st, "POST", &uri, &[("x-player-id", "11111111-1111-1111-1111-111111111111"), ("x-player-roles", "moderator")], Some(body)).await }
    };
    let before = db::list_settings(&st.pool).await.unwrap().len();
    let (status, plain) = ask(json!({ "days": 2 })).await;
    assert_eq!(status, StatusCode::OK, "{plain}");
    assert_eq!((plain["current"].as_array().unwrap().len(), &plain["tried"]), (49, &Value::Null));
    assert_eq!(plain["levers"]["pay_itinerant_day"], 60.0);
    let (_, tried) = ask(json!({ "days": 2, "settings": { "pay_itinerant_day": 120.0 } })).await;
    let end = |f: &Value, curve: &str| f[curve][48]["fund"].as_i64().unwrap();
    assert_eq!(end(&tried, "current"), end(&plain, "current"));
    assert!(end(&tried, "tried") > end(&tried, "current"));
    for refused in [json!({ "days": 31 }), json!({ "settings": { "step_hours": 2.0 } }), json!({ "settings": { "pay_itinerant_day": -1.0 } }), json!({ "deliveries": { id(0xF00).to_string(): 10.0 } })] {
        assert_eq!(ask(refused.clone()).await.0, StatusCode::BAD_REQUEST, "{refused}");
    }
    assert_eq!(db::list_settings(&st.pool).await.unwrap().len(), before, "nothing saved");
    assert_eq!(db::list_economy(&st.pool, Some(id(V1))).await.unwrap().first().map_or(0, |e| e.wages_paid), 0);
    sqlx::query("UPDATE population_state SET last_step_at = now() - interval '3 hours 5 minutes'").execute(&st.pool).await.unwrap();
    simulation::tick(&st, true).await.unwrap();
    let played = db::list_economy(&st.pool, Some(id(V1))).await.unwrap().remove(0).fund;
    let foreseen = plain["current"][3]["fund"].as_i64().unwrap();
    assert!((played - foreseen).abs() * 100 <= played, "played {played}, foreseen {foreseen}");
}

/// The world file of ARES as it ships: its economy balances to the credit, and what players do not deliver has a cost.
#[sqlx::test(migrations = "./migrations")]
async fn every_credit_of_the_shipped_world_is_accounted_for(pool: PgPool) {
    use crate::db::population as db;
    let shipped: import::WorldFile = serde_json::from_str(include_str!("../seeds/tarsis_3-ares.json")).unwrap();
    let fake = Arc::new(FakeWorld::new());
    populate(&fake);
    let st = state(pool, fake.clone(), Config { sim_time_scale: 1.0, ..config() });
    let mut file = world_file(1_000_000);
    (file.federation.population, file.federation.citizen_offices) = (shipped.federation.population, shipped.federation.citizen_offices);
    (file.federation.offices, file.federation.npc_only) = (shipped.federation.offices, shipped.federation.npc_only);
    let r = import::import(&st, file).await.unwrap();
    assert!(r.settings_proposed > 10);
    let fed = catalog::list_federations(&st.pool).await.unwrap().remove(0);
    assert!(fake.with(|s| s.npc_only.contains(&fed.political_entity_id)));
    // V1's work takes far more than it has.
    sqlx::query("UPDATE village_flows SET source = 'industry', rate_per_hour = -5000 WHERE village_id = $1").bind(id(V1)).execute(&st.pool).await.unwrap();
    db::set_enabled(&st.pool, true).await.unwrap();
    simulation::tick(&st, true).await.unwrap();
    for _ in 0..4 {
        sqlx::query("UPDATE population_state SET last_step_at = now() - interval '12 hours 5 minutes'").execute(&st.pool).await.unwrap();
        let r = simulation::tick(&st, true).await.unwrap();
        assert!(r.errors.is_empty(), "{:?}", r.errors);
    }
    let books = db::power_books(&st.pool).await.unwrap().remove(0);
    assert!(books.wages_paid > 0 && books.returned > 0 && books.held > 0 && books.abroad > books.convoys, "{books:?}");
    assert!(books.convoys > 0, "goods nobody delivered are bought: {books:?}");
    assert_eq!(books.unaccounted, 0, "{books:?}");
    let v1 = world::get_village(&st.pool, id(V1)).await.unwrap().unwrap();
    let facts = db::village_facts(&st.pool, &v1).await.unwrap();
    assert!(facts.work_is_short);
    assert_eq!(facts.officers.iter().map(|o| o.title.as_str()).collect::<Vec<_>>(), ["Second", "Greffier"]);
    // What somebody set since is theirs.
    db::put_setting(&st.pool, "default", "", "pay_itinerant_day", 80.0).await.unwrap();
    let mut again = world_file(1_000_000);
    again.federation.population = serde_json::from_value(serde_json::json!({ "defaults": { "pay_itinerant_day": 60 } })).unwrap();
    assert_eq!(import::import(&st, again).await.unwrap().settings_proposed, 0);
}

/// A preview makes no order, and its pay is the one the mission then offers.
#[sqlx::test(migrations = "./migrations")]
async fn an_order_is_previewed_at_the_price_it_then_pays(pool: PgPool) {
    let (st, _fake) = setup(pool, 1_000_000).await;
    simulation::tick(&st, true).await.unwrap();
    let ore = catalog::find_resource(&st.pool, Some("ore_fer"), None).await.unwrap().unwrap().id;
    let body = json!({ "resourceId": ore, "quantity": 30, "originVillageId": id(V1), "destinationVillageId": id(V2) });
    let ask = |uri: &'static str, role: &'static str, body: Value| {
        let st = st.clone();
        async move { call(&st, "POST", uri, &[("x-player-id", "11111111-1111-1111-1111-111111111111"), ("x-player-roles", role)], Some(body)).await }
    };
    let count = || async { sqlx::query_scalar::<_, i64>("SELECT count(*) FROM supply_orders").fetch_one(&st.pool).await.unwrap() };
    let before = count().await;
    let (status, preview) = ask("/api/admin/orders/preview", "admin", body.clone()).await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    assert_eq!((&preview["originVillageId"], count().await), (&json!(id(V1)), before));
    assert_eq!(ask("/api/admin/orders/preview", "moderator", body.clone()).await.0, StatusCode::FORBIDDEN);
    let mut same = body.clone();
    same["originVillageId"] = json!(id(V2));
    assert_eq!(ask("/api/admin/orders/preview", "admin", same).await.0, StatusCode::CONFLICT, "no way to itself");
    let (status, order) = ask("/api/admin/orders", "admin", body).await;
    assert_eq!(status, StatusCode::CREATED, "{order}");
    assert_eq!(order["path"], preview["path"]);
    let fed = catalog::get_federation(&st.pool, order["federationId"].as_str().unwrap().parse().unwrap()).await.unwrap().unwrap();
    let res = catalog::get_resource(&st.pool, ore).await.unwrap().unwrap();
    let pay = crate::simulation::publisher::Pay::of(&st, &fed, id(V2), &res).await.unwrap();
    let of = Uuid::parse_str(order["id"].as_str().unwrap()).unwrap();
    let legs: Vec<f64> = sqlx::query_scalar("SELECT distance_m FROM supply_order_legs WHERE order_id = $1").bind(of).fetch_all(&st.pool).await.unwrap();
    assert!(!legs.is_empty());
    assert_eq!(preview["reward"], json!(legs.iter().map(|m| pay.leg("transport", 30, *m, &res)).sum::<i64>()));
}

/// Sales, deliveries, damages and repairs come in one list, by player, kind and page (ADR 0030).
#[sqlx::test(migrations = "./migrations")]
async fn what_players_did_is_read_as_one_list(pool: PgPool) {
    let (st, _fake) = setup(pool, 1_000_000).await;
    let (seller, culprit) = (Uuid::new_v4(), id(CULPRIT));
    for (key, player) in [("sale-1", seller), ("sale-2", culprit)] {
        let (status, res) = call(&st, "POST", "/api/internal/warehouse-sales", &[SERVICE], Some(sale_body(key, player, 40))).await;
        assert_eq!(status, StatusCode::CREATED, "{res}");
    }
    put_damages(&st, damaged(id(CRATE), -8_000.0, Some(culprit), json!({}))).await;
    let staff = Uuid::new_v4().to_string();
    let admin = [("x-player-id", staff.as_str()), ("x-player-roles", "admin")];
    let read = |query: String| {
        let st = st.clone();
        async move {
            let (status, res) = call(&st, "GET", &format!("/api/admin/doings{query}"), &admin, None).await;
            assert_eq!(status, StatusCode::OK, "{res}");
            res["items"].as_array().unwrap().clone()
        }
    };
    let kinds = |items: &[Value]| items.iter().map(|i| i["kind"].as_str().unwrap().to_owned()).collect::<Vec<_>>();

    let all = read(String::new()).await;
    assert_eq!(kinds(&all), ["damage", "sale", "sale"], "the latest first");
    assert_eq!((&all[0]["playerId"], &all[0]["settled"], &all[0]["objectKind"]), (&json!(culprit), &json!(false), &json!("crate")));
    assert_eq!((&all[2]["playerId"], &all[2]["quantity"], &all[2]["accepted"], &all[2]["settled"]), (&json!(seller), &json!(40), &json!(40), &json!(true)));
    assert_eq!(kinds(&read(format!("?player={culprit}")).await), ["damage", "sale"]);
    assert_eq!(read("?kind=sale".into()).await.len(), 2);
    assert_eq!(read(format!("?village={}", Uuid::new_v4())).await.len(), 0);
    // The next page starts after the last one read.
    let first = read("?limit=1".into()).await;
    let at = first[0]["at"].as_str().unwrap();
    assert_eq!(kinds(&read(format!("?before={at}")).await), ["sale", "sale"]);

    let repaired = json!({ "scene": "tarsis_3", "repaired": [{ "id": id(CRATE), "playerId": seller }] });
    put_damages(&st, repaired).await;
    let after = read(String::new()).await;
    assert_eq!(kinds(&after), ["repair", "damage", "sale", "sale"]);
    assert_eq!((&after[0]["playerId"], &after[1]["settled"]), (&json!(seller), &json!(true)));

    let (status, _) = call(&st, "GET", "/api/admin/doings?kind=theft", &admin, None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}
