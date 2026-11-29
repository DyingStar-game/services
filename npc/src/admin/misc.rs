//! `/api/admin/…`: the global switch, a road route (debug) and the Keycloak
//! consistency report.

use std::{collections::HashSet, sync::Arc};

use axum::{
    Extension, Json,
    extract::{Path, State},
};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    auth::Caller,
    db,
    error::{NpcError, Result},
    state::AppState,
    world_data::{WorldData, geo},
};

pub async fn healthz() -> &'static str {
    "ok"
}

/// How many NPCs, may play, are played by a client, are in game.
async fn counts(st: &AppState) -> Result<Value> {
    let (total, enabled) = db::npcs::counts(st.mgr.pool()).await?;
    let remotes = st.remotes.list();
    let in_game = remotes.iter().filter(|(id, _)| st.remotes.get(*id).is_some_and(|r| r.live_status().connected)).count();
    Ok(json!({ "total": total, "enabled": enabled, "running": remotes.len(), "connected": in_game }))
}

pub async fn settings(State(st): State<AppState>) -> Result<Json<Value>> {
    let s = db::settings::get(st.mgr.pool()).await?;
    Ok(Json(json!({ "settings": s, "counts": counts(&st).await? })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsBody {
    pub npcs_enabled: bool,
}

/// The global switch: let every enabled NPC play, or none (out of game now).
pub async fn set_settings(
    State(st): State<AppState>,
    Extension(caller): Extension<Caller>,
    Json(b): Json<SettingsBody>,
) -> Result<Json<Value>> {
    caller.require_admin()?;
    let s = db::settings::set_enabled(st.mgr.pool(), b.npcs_enabled, Some(&caller.label())).await?;
    st.mgr.events().global(
        "global_switch",
        format!("NPCs {} by {}", if b.npcs_enabled { "enabled" } else { "disabled" }, caller.label()),
        Some(json!({ "npcsEnabled": b.npcs_enabled })),
    );
    if !b.npcs_enabled {
        for (id, _) in st.remotes.list() {
            st.remotes.close(id);
        }
    }
    Ok(Json(json!({ "settings": s, "counts": counts(&st).await? })))
}

fn world_data() -> Result<Arc<WorldData>> {
    WorldData::shared().ok_or_else(|| NpcError::Config("no world data loaded (see WORLD_DATA_DIR)".into()))
}

/// The road route between two villages (by name, e.g. `M0012` → `F0003`), as
/// GeoJSON — drop it into QGIS over the road layer.
pub async fn debug_route(Path((from, to)): Path<(String, String)>) -> Result<Json<Value>> {
    let wd = world_data()?;
    let a = wd.villages.by_name(&from).ok_or_else(|| NpcError::NotFound(from.clone()))?;
    let b = wd.villages.by_name(&to).ok_or_else(|| NpcError::NotFound(to.clone()))?;
    let access = wd.graph.locate(b.unit).ok_or_else(|| NpcError::NotFound(format!("road near {to}")))?;
    let end = geo::scale(geo::lonlat_to_unit(access.lonlat.0, access.lonlat.1), wd.radius_m());
    let route = wd
        .route(wd.village_position(a), end)
        .ok_or_else(|| NpcError::NotFound(format!("road route {from} -> {to}")))?;
    Ok(Json(route.to_geojson(json!({
        "from": a.name,
        "to": b.name,
        "length_m": route.length_m.round(),
        "points": route.points.len(),
    }))))
}

/// Keycloak users of group `npcs` without a row (orphans, never deleted
/// automatically) and rows without a user.
pub async fn keycloak_health(State(st): State<AppState>) -> Result<Json<Value>> {
    let members = st.mgr.kc.list_group_members().await?;
    let rows: Vec<(Uuid, String)> = sqlx::query_as("SELECT id, login FROM npcs").fetch_all(st.mgr.pool()).await?;
    let row_ids: HashSet<Uuid> = rows.iter().map(|r| r.0).collect();
    let member_ids: HashSet<Uuid> = members.iter().map(|m| m.id).collect();
    let orphans: Vec<Value> = members
        .iter()
        .filter(|m| !row_ids.contains(&m.id))
        .map(|m| json!({ "id": m.id, "username": m.username }))
        .collect();
    let missing: Vec<Value> = rows
        .iter()
        .filter(|r| !member_ids.contains(&r.0))
        .map(|r| json!({ "id": r.0, "login": r.1 }))
        .collect();
    Ok(Json(json!({ "groupMembers": members.len(), "orphans": orphans, "missing": missing })))
}
