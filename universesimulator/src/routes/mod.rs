//! REST API: public, player (`/api`), internal (`/api/internal`) and admin (`/api/admin`).

pub mod game_map;
pub mod admin;
pub mod damages;
pub mod deliveries;
pub mod sales;
pub mod events;
pub mod forecast;
pub mod health;
pub mod inspections;
pub mod machines;
pub mod moves;
pub mod population;
pub mod reads;
pub mod views;
pub mod issuers;
pub mod steps;
pub mod written;

use axum::{
    middleware,
    routing::{delete, get, post, put},
    Router,
};

use crate::auth;
use crate::state::AppState;

/// Read routes shared by players and services.
fn reads() -> Router<AppState> {
    Router::new()
        .route("/federations", get(reads::federations))
        .route("/resources", get(reads::resources))
        .route("/prices", get(reads::prices))
        .route("/market", get(reads::market))
        .route("/breakdowns", get(machines::broken))
        .route("/villages", get(reads::villages))
        .route("/villages/{id}", get(reads::village))
        .route("/villages/{id}/population", get(population::village_facts))
        .route("/warehouses", get(reads::warehouses))
        .route("/warehouses/{id}", get(reads::warehouse))
        .route("/entities", get(reads::entities))
        .route("/entities/{id}/stock", get(reads::entity_stock))
        .route("/paths", get(reads::path))
        .route("/orders", get(reads::orders))
        .route("/orders/{id}", get(reads::order))
}

/// Admin routes extend the read routes; axum merges the methods of a repeated path.
pub fn build(st: AppState) -> Router {
    let player = reads().layer(middleware::from_fn_with_state(st.clone(), auth::player_layer));

    let internal = reads()
        .route("/warehouses/by-poi/{uuid}", get(reads::warehouse))
        .route("/warehouse-deliveries", post(deliveries::create))
        .route("/warehouse-sales", post(sales::create))
        .route("/inspection-sites/ungrounded", get(inspections::ungrounded))
        .route("/inspection-sites/{id}/ground", put(inspections::set_ground))
        .route("/machines", put(machines::list))
        .route("/breakdowns/{id}/repaired", put(machines::repaired))
        .route("/damages", put(damages::report))
        .route("/population/presence", put(population::put_presence))
        .route("/player-moves", post(moves::take))
        .route("/game-map", put(game_map::report))
        .route("/population/kept", put(population::put_kept))
        .route("/population/embodiments", get(population::embodiments))
        .route("/population/embodiments/{id}", put(population::put_embodiment))
        .route("/orders", post(admin::create_order_internal))
        .layer(middleware::from_fn_with_state(st.clone(), auth::service_layer));

    let admin = reads()
        // Supervision views (adminpanel)
        .route("/dashboard", get(views::dashboard))
        .route("/network", get(views::network))
        .route("/roads", get(views::roads))
        .route("/past", get(views::past))
        .route("/stock-history", get(views::stock_history))
        .route("/price-history", get(views::price_history))
        .route("/local-prices", get(views::local_prices))
        .route("/incoming", get(views::incoming))
        .route("/mint-events", get(views::mint_events))
        // Configuration
        .route("/federations", post(admin::create_federation))
        .route("/federations/{id}", put(admin::update_federation))
        .route("/resources", post(admin::upsert_resource))
        .route("/resources/{id}", delete(admin::delete_resource))
        .route("/villages/{id}", put(admin::update_village))
        .route("/warehouses/{id}", delete(admin::deactivate_warehouse))
        .route("/warehouses/{id}/refresh-poi", post(admin::refresh_warehouse_poi))
        .route("/travel-routes", get(admin::list_routes).post(admin::upsert_route))
        .route("/travel-routes/{id}", delete(admin::delete_route))
        .route("/village-policies", get(admin::list_policies).put(admin::upsert_policy))
        .route("/village-policies/many", put(admin::set_policies))
        .route("/village-policies/{village}/{resource}", delete(admin::delete_policy))
        .route("/warehouse-capacities", get(admin::list_capacities).put(admin::upsert_capacity))
        .route("/warehouse-capacities/{warehouse}/{resource}", delete(admin::delete_capacity))
        .route("/flows", get(admin::list_flows).post(admin::create_flow))
        .route("/flows/{id}", put(admin::update_flow).delete(admin::delete_flow))
        .route("/mineral-sources", get(admin::list_mineral_sources).put(admin::upsert_mineral_source))
        .route("/mineral-sources/{id}", delete(admin::delete_mineral_source))
        // Orders
        .route("/orders", post(admin::create_order_admin))
        .route("/orders/preview", post(admin::preview_order))
        .route("/orders/{id}/cancel", post(admin::cancel_order))
        // Population engine (observation mode)
        .route("/population", get(population::state).put(population::update_state))
        .route("/population/settings", get(population::list_settings).put(population::put_setting))
        .route("/population/history", get(population::history))
        .route("/population/economy", get(population::economy))
        .route("/population/notables", get(population::notables))
        .route("/population/reset", post(population::reset))
        .route("/population/posts", get(population::posts))
        .route("/villages/{id}/posts/{post}", put(population::put_post))
        // Simulation
        .route("/simulation", get(admin::simulation_state))
        .route("/simulation/tick", post(admin::force_tick))
        .route("/simulation/pause", post(admin::pause))
        .route("/simulation/resume", post(admin::resume))
        .route("/import", post(admin::import))
        .layer(middleware::from_fn_with_state(st.clone(), auth::admin_layer));

    // What players did, one by one: the moderation's.
    let players = Router::new()
        .route("/doings", get(views::doings))
        .layer(middleware::from_fn_with_state(st.clone(), auth::moderation_layer));

    // The narration teams write these (ADR 0028); a forecast only reads.
    let events = Router::new()
        .route("/events", get(events::list).post(events::plan))
        .route("/events/{id}", delete(events::cancel))
        .route("/dust-walls", post(events::call_dust_wall))
        .route("/machines", get(events::machines))
        .route("/machines/{id}/break", post(events::break_down))
        .route("/players/{id}/move", post(moves::order))
        .route("/game-map", get(game_map::read))
        .route("/event-runs", post(events::play))
        .route("/event-runs/{id}", delete(events::stop))
        .route("/written-missions", get(written::list).post(written::write))
        .route("/written-missions/issuers", get(issuers::list))
        .route("/written-missions/issuers/{id}", get(issuers::purse))
        .route("/written-missions/issuers/{id}/funds", post(issuers::fund))
        .route("/written-missions/{id}", delete(written::withdraw))
        .route("/villages/{id}/forecast", post(forecast::forecast))
        .route("/scenarios", get(events::list_scenarios).post(events::create_scenario))
        .route("/scenarios/{id}", put(events::change_scenario).delete(events::delete_scenario))
        .layer(middleware::from_fn_with_state(st.clone(), auth::events_layer));

    Router::new()
        .route("/healthz", get(health::healthz))
        .route("/openapi.yaml", get(health::openapi))
        .nest("/api/internal", internal)
        .nest("/api/admin", admin.merge(events).merge(players))
        .nest("/api", player)
        .with_state(st)
}
