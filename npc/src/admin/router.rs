use axum::{
    Router, middleware,
    routing::{delete, get, patch, post, put},
};
use tower_http::trace::TraceLayer;

use super::{gateway_tokens, llm, misc, moderation, npcs, schedule};
use crate::{auth, state::AppState};

pub fn build_router(st: AppState) -> Router {
    let admin = Router::new()
        .route("/settings", get(misc::settings).put(misc::set_settings))
        .route("/npcs", get(npcs::list).post(npcs::create))
        .route("/npcs/bulk", post(npcs::bulk))
        .route("/npcs/{id}", get(npcs::get).patch(npcs::patch).delete(npcs::delete))
        .route("/npcs/{id}/spawn", post(npcs::spawn))
        .route("/npcs/{id}/despawn", post(npcs::despawn))
        .route("/npcs/{id}/reassign", post(npcs::reassign))
        .route("/npcs/{id}/reset-credentials", post(npcs::reset_credentials))
        .route("/npcs/{id}/logs", get(npcs::logs))
        .route("/npcs/{id}/events", get(npcs::npc_events))
        .route("/npcs/{id}/tasks", get(npcs::list_tasks).post(npcs::create_task))
        .route("/npcs/{id}/tasks/{task_id}", delete(npcs::cancel_task))
        .route("/npcs/{id}/memories", get(llm::list_memories).delete(llm::clear_memories))
        .route("/npcs/{id}/memories/{memory_id}", delete(llm::delete_memory))
        .route("/npcs/{id}/moderation", get(moderation::status))
        .route("/npcs/{id}/quiet", post(moderation::quiet).delete(moderation::unquiet))
        .route("/npcs/{id}/move", post(moderation::move_npc))
        .route("/npcs/{id}/stop", post(moderation::stop))
        .route("/npcs/{id}/kick", post(moderation::kick))
        .route("/npcs/{id}/quarantine", post(moderation::quarantine).delete(moderation::unquarantine))
        .route("/npcs/{id}/ban", post(moderation::ban).delete(moderation::unban))
        .route("/gateway-tokens", get(gateway_tokens::list).post(gateway_tokens::create))
        .route("/gateway-tokens/{id}", patch(gateway_tokens::patch).delete(gateway_tokens::delete))
        .route("/gateway-tokens/{id}/rotate", post(gateway_tokens::rotate))
        .route("/gateway-tokens/{id}/npcs", post(gateway_tokens::attach))
        .route("/gateway-tokens/{id}/npcs/{npc}", delete(gateway_tokens::detach))
        .route("/npcs/{id}/remote/forget", post(moderation::forget))
        .route("/npcs/{id}/remote/dialogue", post(moderation::dialogue))
        .route("/remote-npcs/dialogue", post(moderation::dialogue_to_many))
        .route("/npcs/{id}/remote/memories", get(moderation::remote_memories))
        .route("/remote-npcs", get(moderation::remotes))
        .route("/llm", get(llm::status).put(llm::set_switch))
        .route("/events", get(npcs::all_events))
        .route("/task-kinds", get(npcs::task_kinds))
        .route("/schedule/patterns", get(schedule::list).post(schedule::create))
        .route(
            "/schedule/patterns/{name}",
            get(schedule::get).put(schedule::update).delete(schedule::delete),
        )
        .route("/schedule/import", post(schedule::import))
        .route(
            "/schedule/activity-actions",
            get(schedule::activity_actions).put(schedule::set_activity_actions),
        )
        .route("/schedule/legend", get(schedule::legend))
        .route("/villages", get(misc::villages))
        .route("/villages/{code}/workplace", put(misc::set_workplace).delete(misc::delete_workplace))
        .route("/debug/world", get(misc::debug_world))
        .route("/debug/routes/{from}/{to}", get(misc::debug_route))
        .route("/health/keycloak", get(misc::keycloak_health))
        .layer(middleware::from_fn_with_state(st.clone(), auth::admin_layer));

    Router::new()
        .route("/healthz", get(misc::healthz))
        // Clients of remote NPCs: their gateway key, no staff role.
        .route("/gateway/control", get(crate::gateway::remote::control))
        .nest("/api/admin", admin)
        .layer(TraceLayer::new_for_http())
        .with_state(st)
}
