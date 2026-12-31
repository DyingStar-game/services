use axum::{
    middleware,
    routing::{get, patch, post},
    Router,
};
use tower_http::trace::TraceLayer;

use super::{gateway_tokens, misc, moderation, npcs, reports, speech};

use crate::{auth, state::AppState};

pub fn build_router(st: AppState) -> Router {
    let admin = Router::new()
        .route("/settings", get(misc::settings).put(misc::set_settings))
        .route("/npcs/bulk-delete", post(npcs::bulk_delete))
        .route("/npcs/{id}", patch(npcs::patch).delete(npcs::delete))
        .route("/npcs/{id}/reset-credentials", post(npcs::reset_credentials))
        .route("/npcs/{id}/events", get(npcs::npc_events))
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
        .route("/npcs/{id}/remote/forget", post(moderation::forget))
        .route("/npcs/{id}/remote/dialogue", post(moderation::dialogue))
        .route("/remote-npcs/dialogue", post(moderation::dialogue_to_many))
        .route("/npcs/{id}/remote/memories", get(moderation::remote_memories))
        .route("/reports", get(reports::list))
        .route("/reports/{id}/handle", post(reports::handle))
        .route("/speech-blocklist", get(speech::list).post(speech::add))
        .route("/speech-blocklist/test", post(speech::test))
        .route("/speech-blocklist/{id}", axum::routing::delete(speech::remove))
        .route("/moderation/audit", get(moderation::audit_log))
        .route("/events", get(npcs::all_events))
        .route("/debug/routes/{from}/{to}", get(misc::debug_route))
        .route("/health/keycloak", get(misc::keycloak_health))
        .layer(middleware::from_fn_with_state(st.clone(), auth::admin_layer));

    // The narration teams read these as well.
    let reads = Router::new()
        .route("/npcs", get(npcs::list))
        .route("/npcs/{id}", get(npcs::get))
        .route("/npcs/{id}/names", get(npcs::names))
        .route("/remote-npcs", get(moderation::remotes))
        .layer(middleware::from_fn_with_state(st.clone(), auth::reading_layer));

    Router::new()
        .route("/healthz", get(misc::healthz))
        // A player reports an NPC: any signed-in player, rate-limited.
        .route("/api/npcs/{id}/report", post(reports::report))
        // Clients of remote NPCs: their gateway key, no staff role.
        .route("/gateway/control", get(crate::gateway::remote::control))
        // The cluster client takes over what the service knew of its NPCs, once.
        .route("/gateway/legacy", get(super::legacy::read).delete(super::legacy::done))
        .nest("/api/admin", admin.merge(reads))
        .layer(TraceLayer::new_for_http())
        .with_state(st)
}
