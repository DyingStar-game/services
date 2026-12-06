//! Players' reports of an NPC (`POST /api/npcs/{id}/report`), read and handled by the staff.

use serde::Serialize;
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::error::Result;

pub const REASONS: [&str; 3] = ["speech", "behaviour", "other"];
pub const MAX_NOTE: usize = 300;
/// What one player may report in an hour, and the same NPC in a day.
pub const PER_HOUR: i64 = 10;

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub id: i64,
    pub npc_id: Uuid,
    pub reporter: Uuid,
    pub reason: String,
    pub note: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub handled_by: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub handled_at: Option<OffsetDateTime>,
}

const COLS: &str = "id, npc_id, reporter, reason, note, created_at, handled_by, handled_at";

/// File a report; `None`: the player reported too much (or this NPC again today).
pub async fn add(pool: &PgPool, npc: Uuid, reporter: Uuid, reason: &str, note: &str) -> Result<Option<Report>> {
    let mut tx = pool.begin().await?;
    // One player's reports are counted one at a time.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1))").bind(reporter.to_string()).execute(&mut *tx).await?;
    let (hour, same): (i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE created_at > now() - interval '1 hour'),
                count(*) FILTER (WHERE npc_id = $2 AND created_at > now() - interval '1 day')
           FROM npc_reports WHERE reporter = $1",
    )
    .bind(reporter)
    .bind(npc)
    .fetch_one(&mut *tx)
    .await?;
    if hour >= PER_HOUR || same >= 1 {
        return Ok(None);
    }
    let r = sqlx::query_as(&format!(
        "INSERT INTO npc_reports (npc_id, reporter, reason, note) VALUES ($1, $2, $3, $4) RETURNING {COLS}"
    ))
    .bind(npc)
    .bind(reporter)
    .bind(reason)
    .bind(note)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Some(r))
}

/// The newest first; `open`: only those nobody handled.
pub async fn list(pool: &PgPool, open: bool, npc: Option<Uuid>, limit: i64) -> Result<Vec<Report>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {COLS} FROM npc_reports
          WHERE (NOT $1 OR handled_at IS NULL) AND ($2::uuid IS NULL OR npc_id = $2)
          ORDER BY id DESC LIMIT $3"
    ))
    .bind(open)
    .bind(npc)
    .bind(limit.clamp(1, 200))
    .fetch_all(pool)
    .await?)
}

/// Mark one handled; `false`: no such report, or already handled.
pub async fn handle(pool: &PgPool, id: i64, by: &str) -> Result<bool> {
    Ok(sqlx::query("UPDATE npc_reports SET handled_by = $2, handled_at = now() WHERE id = $1 AND handled_at IS NULL")
        .bind(id)
        .bind(by)
        .execute(pool)
        .await?
        .rows_affected()
        > 0)
}
