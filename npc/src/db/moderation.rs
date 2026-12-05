//! `npc_moderation` and `moderation_audit` (see `gateway`).

use std::collections::HashSet;

use serde::Serialize;
use serde_json::Value;
use sqlx::{types::Json, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{error::Result, gateway::mute::Mute};

#[derive(Debug, Clone, Default, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct ModerationRow {
    pub muted: bool,
    #[serde(with = "time::serde::rfc3339::option")]
    pub muted_until: Option<OffsetDateTime>,
    pub muted_by: Option<String>,
    pub muted_reason: Option<String>,
    pub quarantined: bool,
    pub banned: bool,
}

impl ModerationRow {
    /// The stored silence (it may have expired: [`crate::gateway::mute::MuteState`] decides).
    pub fn mute(&self) -> Option<Mute> {
        self.muted.then(|| Mute {
            until_s: self.muted_until.map(|t| t.unix_timestamp().max(0) as u64),
            by: self.muted_by.clone().unwrap_or_default(),
            reason: self.muted_reason.clone(),
        })
    }
}

pub async fn get(pool: &PgPool, npc: Uuid) -> Result<ModerationRow> {
    Ok(sqlx::query_as(
        "SELECT muted, muted_until, muted_by, muted_reason, quarantined, banned
         FROM npc_moderation WHERE npc_id = $1",
    )
    .bind(npc)
    .fetch_optional(pool)
    .await?
    .unwrap_or_default())
}

/// Store a silence, or lift it with `None`.
pub async fn set_mute(pool: &PgPool, npc: Uuid, mute: Option<&Mute>) -> Result<()> {
    let until =
        mute.and_then(|m| m.until_s).and_then(|s| OffsetDateTime::from_unix_timestamp(i64::try_from(s).ok()?).ok());
    sqlx::query(
        "INSERT INTO npc_moderation (npc_id, muted, muted_until, muted_by, muted_reason)
         VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (npc_id) DO UPDATE SET muted = $2, muted_until = $3, muted_by = $4,
            muted_reason = $5, updated_at = now()",
    )
    .bind(npc)
    .bind(mute.is_some())
    .bind(until)
    .bind(mute.map(|m| &m.by))
    .bind(mute.and_then(|m| m.reason.as_ref()))
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn set_quarantined(pool: &PgPool, npc: Uuid, on: bool) -> Result<()> {
    sqlx::query(
        "INSERT INTO npc_moderation (npc_id, quarantined) VALUES ($1, $2)
         ON CONFLICT (npc_id) DO UPDATE SET quarantined = $2, updated_at = now()",
    )
    .bind(npc)
    .bind(on)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn set_banned(pool: &PgPool, npc: Uuid, on: bool) -> Result<()> {
    sqlx::query(
        "INSERT INTO npc_moderation (npc_id, banned) VALUES ($1, $2)
         ON CONFLICT (npc_id) DO UPDATE SET banned = $2, updated_at = now()",
    )
    .bind(npc)
    .bind(on)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn quarantined(pool: &PgPool) -> Result<HashSet<Uuid>> {
    let ids: Vec<Uuid> =
        sqlx::query_scalar("SELECT npc_id FROM npc_moderation WHERE quarantined").fetch_all(pool).await?;
    Ok(ids.into_iter().collect())
}

pub async fn audit(pool: &PgPool, npc: Uuid, moderator: Uuid, kind: &str, data: &Value) -> Result<()> {
    sqlx::query("INSERT INTO moderation_audit (npc_id, moderator_id, kind, data) VALUES ($1, $2, $3, $4)")
        .bind(npc)
        .bind(moderator)
        .bind(kind)
        .bind(Json(data))
        .execute(pool)
        .await?;
    Ok(())
}

#[derive(Debug, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct AuditRow {
    pub id: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub ts: OffsetDateTime,
    pub kind: String,
    pub moderator_id: Uuid,
    pub data: Json<Value>,
}

pub async fn audit_of(pool: &PgPool, npc: Uuid, limit: i64) -> Result<Vec<AuditRow>> {
    Ok(sqlx::query_as(
        "SELECT id, ts, kind, moderator_id, data FROM moderation_audit
         WHERE npc_id = $1 ORDER BY id DESC LIMIT $2",
    )
    .bind(npc)
    .bind(limit.clamp(1, 200))
    .fetch_all(pool)
    .await?)
}

/// An intervention, with the NPC it was on.
#[derive(Debug, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct AuditEntry {
    pub id: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub ts: OffsetDateTime,
    pub npc_id: Uuid,
    pub kind: String,
    pub moderator_id: Uuid,
    pub data: Json<Value>,
}

/// The audit of every NPC, newest first; `before` is the `id` to continue after, `kind` and `npc`
/// narrow it.
pub async fn audit_all(
    pool: &PgPool,
    kind: Option<&str>,
    npc: Option<Uuid>,
    before: Option<i64>,
    limit: i64,
) -> Result<Vec<AuditEntry>> {
    Ok(sqlx::query_as(
        "SELECT id, ts, npc_id, kind, moderator_id, data FROM moderation_audit
         WHERE ($1::text IS NULL OR kind = $1)
           AND ($2::uuid IS NULL OR npc_id = $2)
           AND ($3::bigint IS NULL OR id < $3)
         ORDER BY id DESC LIMIT $4",
    )
    .bind(kind)
    .bind(npc)
    .bind(before)
    .bind(limit.clamp(1, 200))
    .fetch_all(pool)
    .await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn silence_and_sanctions_persist_independently() {
        let Some(pool) = crate::db::testdb::fresh().await else { return };
        let id = Uuid::new_v4();
        assert!(get(&pool, id).await.unwrap().mute().is_none());
        let m = Mute { until_s: Some(2_000_000_000), by: "mod".into(), reason: Some("r".into()) };
        set_mute(&pool, id, Some(&m)).await.unwrap();
        set_quarantined(&pool, id, true).await.unwrap();
        let row = get(&pool, id).await.unwrap();
        assert_eq!(row.mute(), Some(m));
        assert!(row.quarantined && !row.banned);
        set_mute(&pool, id, None).await.unwrap();
        assert!(get(&pool, id).await.unwrap().mute().is_none());
        assert!(quarantined(&pool).await.unwrap().contains(&id));
        audit(&pool, id, Uuid::new_v4(), "mod_quiet", &serde_json::json!({"outcome": "done"})).await.unwrap();
        assert_eq!(audit_of(&pool, id, 10).await.unwrap().len(), 1);
        let all = audit_all(&pool, Some("mod_quiet"), Some(id), None, 10).await.unwrap();
        assert_eq!(all.len(), 1);
        assert!(audit_all(&pool, Some("mod_kick"), Some(id), None, 10).await.unwrap().is_empty());
        assert!(audit_all(&pool, None, None, Some(all[0].id), 10).await.unwrap().is_empty(), "before the first");
    }
}
