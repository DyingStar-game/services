//! What the service of `develop` knew of its NPCs, set apart by migration 0009
//! (`legacy_*` tables) for the cluster client to take over once: their roles,
//! villages, storekeeper slots, shifts, places, the shift patterns and the
//! villages' warehouses as the admin panel left them. Read, then dropped.

use serde_json::{json, Value};
use sqlx::PgPool;

use crate::error::Result;

const TABLES: [&str; 4] =
    ["legacy_npcs", "legacy_schedule_patterns", "legacy_activity_actions", "legacy_village_workplaces"];

/// Whether anything is left to take over.
pub async fn pending(pool: &PgPool) -> Result<bool> {
    Ok(sqlx::query_scalar::<_, bool>("SELECT to_regclass('legacy_npcs') IS NOT NULL").fetch_one(pool).await?)
}

/// All of it, as JSON (the shapes of the client's own store); `None`: nothing left.
pub async fn read(pool: &PgPool) -> Result<Option<Value>> {
    if !pending(pool).await? {
        return Ok(None);
    }
    let rows = |sql: &'static str| async move {
        sqlx::query_scalar::<_, Value>(sql).fetch_all(pool).await.map_err(crate::error::NpcError::from)
    };
    let npcs = rows(
        "SELECT jsonb_build_object(
            'npcId', npc_id, 'role', role, 'roleLocked', role_locked, 'village', village_code,
            'slot', storekeeper_slot, 'schedulePattern', schedule_pattern, 'actionProfile', to_jsonb(action_profile),
            'placeWhereWork', place_where_work, 'home', home, 'actionTiming', action_timing,
            'actionConfig', action_config, 'enabled', enabled)
           FROM legacy_npcs ORDER BY npc_id",
    )
    .await?;
    let patterns = rows(
        "SELECT jsonb_build_object('name', name, 'description', description, 'days', to_jsonb(days),
                'source', source, 'updatedBy', updated_by) FROM legacy_schedule_patterns ORDER BY name",
    )
    .await?;
    let activity_actions = rows(
        "SELECT jsonb_build_object('activity', activity, 'actions', to_jsonb(actions))
           FROM legacy_activity_actions ORDER BY activity",
    )
    .await?;
    let workplaces = rows(
        "SELECT jsonb_build_object('village', village_code, 'warehouseId', warehouse_id,
                'warehouseCode', warehouse_code, 'scenename', scenename, 'updatedBy', updated_by)
           FROM legacy_village_workplaces ORDER BY village_code",
    )
    .await?;
    Ok(Some(json!({
        "npcs": npcs,
        "patterns": patterns,
        "activityActions": activity_actions,
        "workplaces": workplaces,
    })))
}

/// Taken over: gone for good.
pub async fn drop_all(pool: &PgPool) -> Result<()> {
    for t in TABLES {
        sqlx::query(&format!("DROP TABLE IF EXISTS {t}")).execute(pool).await?;
    }
    Ok(())
}
