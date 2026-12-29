//! The events people planned for the villages (ADR 0028).

use sqlx::{PgPool, Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::error::Result;

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct PlannedEvent {
    pub id: Uuid,
    pub village_id: Uuid,
    pub kind: String,
    pub starts_at: OffsetDateTime,
    pub begun_at: Option<OffsetDateTime>,
}

const COLS: &str = "p.id, p.village_id, p.kind, p.starts_at, p.begun_at";

/// Those of a village that were not cancelled, whatever their moment, the first first.
pub async fn of_village<'e>(db: impl sqlx::PgExecutor<'e>, village: Uuid) -> Result<Vec<PlannedEvent>> {
    Ok(sqlx::query_as(&format!("SELECT {COLS} FROM planned_events p WHERE p.village_id = $1 AND p.cancelled_at IS NULL ORDER BY p.starts_at, p.id"))
        .bind(village)
        .fetch_all(db)
        .await?)
}

/// Those of a federation that start from [since] on, or that wait for the tick, the first first.
pub async fn since(pool: &PgPool, federation: Uuid, since: OffsetDateTime) -> Result<Vec<PlannedEvent>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {COLS} FROM planned_events p JOIN villages v ON v.id = p.village_id
         WHERE v.federation_id = $1 AND p.cancelled_at IS NULL AND p.starts_at >= $2 ORDER BY p.starts_at, p.id"
    ))
    .bind(federation)
    .bind(since)
    .fetch_all(pool)
    .await?)
}

/// Those of a kind whose moment has come and that the tick has not begun.
pub async fn due(pool: &PgPool, federation: Uuid, kind: &str) -> Result<Vec<PlannedEvent>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {COLS} FROM planned_events p JOIN villages v ON v.id = p.village_id
         WHERE v.federation_id = $1 AND p.kind = $2 AND p.cancelled_at IS NULL AND p.begun_at IS NULL AND p.starts_at <= now()
         ORDER BY p.starts_at, p.id"
    ))
    .bind(federation)
    .bind(kind)
    .fetch_all(pool)
    .await?)
}

/// One plan at a time in a village: what is free is looked at, then taken.
pub async fn lock(tx: &mut Transaction<'_, Postgres>, village: Uuid) -> Result<()> {
    sqlx::query("SELECT 1 FROM villages WHERE id = $1 FOR UPDATE").bind(village).execute(&mut **tx).await?;
    Ok(())
}

pub async fn insert(tx: &mut Transaction<'_, Postgres>, village: Uuid, kind: &str, starts_at: OffsetDateTime, by: &str) -> Result<PlannedEvent> {
    Ok(sqlx::query_as(
        "INSERT INTO planned_events (village_id, kind, starts_at, planned_by) VALUES ($1, $2, $3, $4)
         RETURNING id, village_id, kind, starts_at, begun_at",
    )
    .bind(village)
    .bind(kind)
    .bind(starts_at)
    .bind(by)
    .fetch_one(&mut **tx)
    .await?)
}

pub async fn get(pool: &PgPool, id: Uuid) -> Result<Option<PlannedEvent>> {
    Ok(sqlx::query_as(&format!("SELECT {COLS} FROM planned_events p WHERE p.id = $1 AND p.cancelled_at IS NULL")).bind(id).fetch_optional(pool).await?)
}

/// Only what has not come yet; returns whether it was cancelled.
pub async fn cancel(pool: &PgPool, id: Uuid, by: &str) -> Result<bool> {
    let done = sqlx::query(
        "UPDATE planned_events SET cancelled_at = now(), cancelled_by = $2
         WHERE id = $1 AND cancelled_at IS NULL AND begun_at IS NULL AND starts_at > now()",
    )
    .bind(id)
    .bind(by)
    .execute(pool)
    .await?;
    Ok(done.rows_affected() == 1)
}

pub async fn set_begun(pool: &PgPool, id: Uuid) -> Result<()> {
    sqlx::query("UPDATE planned_events SET begun_at = now() WHERE id = $1").bind(id).execute(pool).await?;
    Ok(())
}
