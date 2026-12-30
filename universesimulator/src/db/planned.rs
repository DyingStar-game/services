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
    /// What it was planned together with, and under which name.
    pub run_id: Option<Uuid>,
    pub run_name: Option<String>,
    /// The good it bears on, and when that was over (`shortage`).
    pub resource_id: Option<Uuid>,
    pub over_at: Option<OffsetDateTime>,
}

const COLS: &str = "p.id, p.village_id, p.kind, p.starts_at, p.begun_at, p.run_id, r.name AS run_name, p.resource_id, p.over_at";
const FROM: &str = "planned_events p LEFT JOIN event_runs r ON r.id = p.run_id";

/// Those of a village that were not cancelled, whatever their moment, the first first.
pub async fn of_village<'e>(db: impl sqlx::PgExecutor<'e>, village: Uuid) -> Result<Vec<PlannedEvent>> {
    Ok(sqlx::query_as(&format!("SELECT {COLS} FROM {FROM} WHERE p.village_id = $1 AND p.cancelled_at IS NULL ORDER BY p.starts_at, p.id"))
        .bind(village)
        .fetch_all(db)
        .await?)
}

/// Those of a federation that start from [since] on, or that wait for the tick, the first first.
pub async fn since(pool: &PgPool, federation: Uuid, since: OffsetDateTime) -> Result<Vec<PlannedEvent>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {COLS} FROM {FROM} JOIN villages v ON v.id = p.village_id
         WHERE v.federation_id = $1 AND p.cancelled_at IS NULL AND p.starts_at >= $2 ORDER BY p.starts_at, p.id"
    ))
    .bind(federation)
    .bind(since)
    .fetch_all(pool)
    .await?)
}

/// Those of a kind that have to begin by a moment and have not.
pub async fn due(pool: &PgPool, kind: &str, by: OffsetDateTime) -> Result<Vec<PlannedEvent>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {COLS} FROM {FROM} WHERE p.kind = $1 AND p.cancelled_at IS NULL AND p.begun_at IS NULL AND p.starts_at <= $2 ORDER BY p.starts_at, p.id"
    ))
    .bind(kind)
    .bind(by)
    .fetch_all(pool)
    .await?)
}

/// One plan at a time in a village: what is free is looked at, then taken.
pub async fn lock(tx: &mut Transaction<'_, Postgres>, village: Uuid) -> Result<()> {
    sqlx::query("SELECT 1 FROM villages WHERE id = $1 FOR UPDATE").bind(village).execute(&mut **tx).await?;
    Ok(())
}

/// What is planned together, under one name.
pub async fn insert_run(tx: &mut Transaction<'_, Postgres>, name: &str, by: &str) -> Result<Uuid> {
    Ok(sqlx::query_scalar("INSERT INTO event_runs (name, planned_by) VALUES ($1, $2) RETURNING id").bind(name).bind(by).fetch_one(&mut **tx).await?)
}

/// Adds it to its run, if it has one; its `id` is given here.
pub async fn insert(tx: &mut Transaction<'_, Postgres>, event: &PlannedEvent, by: &str) -> Result<Uuid> {
    Ok(sqlx::query_scalar("INSERT INTO planned_events (village_id, kind, starts_at, planned_by, run_id) VALUES ($1, $2, $3, $4, $5) RETURNING id")
        .bind(event.village_id)
        .bind(&event.kind)
        .bind(event.starts_at)
        .bind(by)
        .bind(event.run_id)
        .fetch_one(&mut **tx)
        .await?)
}

/// Those of a run that were not cancelled.
pub async fn of_run(pool: &PgPool, run: Uuid) -> Result<Vec<PlannedEvent>> {
    Ok(sqlx::query_as(&format!("SELECT {COLS} FROM {FROM} WHERE p.run_id = $1 AND p.cancelled_at IS NULL")).bind(run).fetch_all(pool).await?)
}

pub async fn get(pool: &PgPool, id: Uuid) -> Result<Option<PlannedEvent>> {
    Ok(sqlx::query_as(&format!("SELECT {COLS} FROM {FROM} WHERE p.id = $1 AND p.cancelled_at IS NULL")).bind(id).fetch_optional(pool).await?)
}

/// Only what has not come yet; returns how many were cancelled.
pub async fn cancel(pool: &PgPool, ids: &[Uuid], by: &str) -> Result<u64> {
    let done = sqlx::query(
        "UPDATE planned_events SET cancelled_at = now(), cancelled_by = $2
         WHERE id = ANY($1) AND cancelled_at IS NULL AND begun_at IS NULL AND starts_at > now()",
    )
    .bind(ids)
    .bind(by)
    .execute(pool)
    .await?;
    Ok(done.rows_affected())
}

/// Takes one to begin it: once, however many of us ask. Returns whether it is ours.
pub async fn claim(pool: &PgPool, id: Uuid) -> Result<bool> {
    let done = sqlx::query("UPDATE planned_events SET begun_at = now() WHERE id = $1 AND begun_at IS NULL AND cancelled_at IS NULL").bind(id).execute(pool).await?;
    Ok(done.rows_affected() == 1)
}

/// The good it bears on.
pub async fn set_resource(pool: &PgPool, id: Uuid, resource: Uuid) -> Result<()> {
    sqlx::query("UPDATE planned_events SET resource_id = $2 WHERE id = $1").bind(id).bind(resource).execute(pool).await?;
    Ok(())
}

/// Ends the shortages whose good is back at its threshold, or has none any more.
pub async fn end_shortages(pool: &PgPool, federation: Uuid) -> Result<()> {
    sqlx::query(
        "UPDATE planned_events p SET over_at = now() FROM villages v
         WHERE v.id = p.village_id AND v.federation_id = $1 AND p.kind = 'shortage' AND p.begun_at IS NOT NULL AND p.over_at IS NULL
           AND NOT EXISTS (
               SELECT 1 FROM village_policies o
               WHERE o.village_id = p.village_id AND o.resource_id = p.resource_id AND o.min_threshold > (
                   SELECT coalesce(sum(s.quantity - s.held), 0) FROM stock_levels s JOIN warehouses w ON w.id = s.warehouse_id
                   WHERE w.village_id = p.village_id AND w.active AND s.resource_id = p.resource_id))",
    )
    .bind(federation)
    .execute(pool)
    .await?;
    Ok(())
}

/// Gives it back: it could not begin, and is tried again.
pub async fn release(pool: &PgPool, id: Uuid) -> Result<()> {
    sqlx::query("UPDATE planned_events SET begun_at = NULL WHERE id = $1").bind(id).execute(pool).await?;
    Ok(())
}
