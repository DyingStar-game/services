//! The objects a game server reported damaged, their repair missions and their fines (ADR 0022).

use sqlx::PgPool;
use uuid::Uuid;

use crate::error::Result;

/// A damage report, open or waiting for its money to be settled.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Report {
    pub id: Uuid,
    pub object_id: Uuid,
    pub village_id: Uuid,
    pub kind: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub distance_m: f64,
    pub culprit_id: Option<Uuid>,
    pub reported_at: time::OffsetDateTime,
    pub publish_after: time::OffsetDateTime,
    pub mission_id: Option<Uuid>,
    pub published_at: Option<time::OffsetDateTime>,
    pub published_reward: Option<i64>,
    pub attempts: i32,
    pub closed_at: Option<time::OffsetDateTime>,
    pub closed_as: Option<String>,
    pub holder_id: Option<Uuid>,
    pub compensation: Option<i64>,
    pub paid_out: Option<i64>,
    pub fine_planned: Option<i64>,
    pub fine_settled_at: Option<time::OffsetDateTime>,
}

impl Report {
    pub fn is_open(&self) -> bool {
        self.closed_at.is_none()
    }
}

const COLS: &str = "id, object_id, village_id, kind, x, y, z, distance_m, culprit_id, reported_at, publish_after,
    mission_id, published_at, published_reward, attempts, closed_at, closed_as, holder_id, compensation, paid_out,
    fine_planned, fine_settled_at";

/// What a game server says of a damaged object.
#[derive(Debug, Clone)]
pub struct Sighting<'a> {
    pub object: Uuid,
    pub federation: Uuid,
    pub village: Uuid,
    pub kind: &'a str,
    pub vehicle: bool,
    pub position: [f64; 3],
    pub distance_m: f64,
    pub health: f64,
    pub culprit: Option<Uuid>,
    /// A vehicle someone drives: its repair waits [idle_minutes] more.
    pub in_use: bool,
    pub idle_minutes: i64,
}

/// The open report of [object], if any.
pub async fn open_of(pool: &PgPool, object: Uuid) -> Result<Option<Report>> {
    Ok(sqlx::query_as(&format!("SELECT {COLS} FROM damage_reports WHERE object_id = $1 AND closed_at IS NULL"))
        .bind(object)
        .fetch_optional(pool)
        .await?)
}

/// A damaged object reported: a new report, or the open one seen again (where it is now, how damaged).
/// The culprit is kept from the report's making; a vehicle starts idle-deferred, and is deferred again
/// while somebody drives it.
pub async fn upsert_open(pool: &PgPool, s: &Sighting<'_>) -> Result<()> {
    let defer = if s.vehicle { s.idle_minutes.max(0) } else { 0 };
    sqlx::query(
        "INSERT INTO damage_reports (object_id, federation_id, village_id, kind, vehicle, x, y, z, distance_m, health,
             culprit_id, publish_after)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, now() + make_interval(mins => $12::int))
         ON CONFLICT (object_id) WHERE closed_at IS NULL DO UPDATE SET
             federation_id = $2, village_id = $3, kind = $4, vehicle = $5, x = $6, y = $7, z = $8, distance_m = $9,
             health = $10, seen_at = now(),
             publish_after = CASE WHEN $13 THEN greatest(damage_reports.publish_after, now() + make_interval(mins => $12::int))
                                  ELSE damage_reports.publish_after END",
    )
    .bind(s.object)
    .bind(s.federation)
    .bind(s.village)
    .bind(s.kind)
    .bind(s.vehicle)
    .bind(s.position[0])
    .bind(s.position[1])
    .bind(s.position[2])
    .bind(s.distance_m)
    .bind(s.health as f32)
    .bind(s.culprit)
    .bind(defer as i32)
    .bind(s.in_use)
    .execute(pool)
    .await?;
    Ok(())
}

/// Closes the open report of [object] as [how]: `repaired` by [by] ([holder]: another player held its
/// mission), `gone` or `expired`. Returns whether there was one.
pub async fn close(pool: &PgPool, object: Uuid, how: &str, by: Option<Uuid>, holder: Option<Uuid>) -> Result<bool> {
    let done = sqlx::query(
        "UPDATE damage_reports SET closed_at = now(), closed_as = $2, repaired_by = $3, holder_id = $4
         WHERE object_id = $1 AND closed_at IS NULL",
    )
    .bind(object)
    .bind(how)
    .bind(by)
    .bind(holder.filter(|h| Some(*h) != by))
    .execute(pool)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// Closes as `expired` the open reports of [federation] no game server has reported for [days].
pub async fn expire_unseen(pool: &PgPool, federation: Uuid, days: i64) -> Result<u64> {
    let done = sqlx::query(
        "UPDATE damage_reports SET closed_at = now(), closed_as = 'expired'
         WHERE federation_id = $1 AND closed_at IS NULL AND seen_at < now() - make_interval(days => $2::int)",
    )
    .bind(federation)
    .bind(days as i32)
    .execute(pool)
    .await?;
    Ok(done.rows_affected())
}

/// The reports of a federation the tick has work on: open ones, closed ones whose mission was not read
/// as ended yet, and those whose compensation or fine is not settled. The oldest first.
pub async fn pending(pool: &PgPool, federation: Uuid) -> Result<Vec<Report>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {COLS} FROM damage_reports
         WHERE federation_id = $1 AND (closed_at IS NULL OR mission_id IS NOT NULL
             OR (compensation IS NOT NULL AND paid_out IS NULL)
             OR (paid_out IS NOT NULL AND culprit_id IS NOT NULL AND fine_settled_at IS NULL))
         ORDER BY reported_at, id"
    ))
    .bind(federation)
    .fetch_all(pool)
    .await?)
}

/// The open reports on the planet [scene], whatever their federation: (object, report, mission).
pub async fn open_on(pool: &PgPool, scene: &str) -> Result<Vec<(Uuid, Uuid, Option<Uuid>)>> {
    Ok(sqlx::query_as(
        "SELECT d.object_id, d.id, d.mission_id FROM damage_reports d JOIN federations f ON f.id = d.federation_id
         WHERE d.closed_at IS NULL AND f.planet_internal_name = $1 ORDER BY d.reported_at, d.id",
    )
    .bind(scene)
    .fetch_all(pool)
    .await?)
}

pub async fn set_published(pool: &PgPool, report: Uuid, mission: Uuid, reward: i64) -> Result<()> {
    sqlx::query("UPDATE damage_reports SET mission_id = $2, published_at = now(), published_reward = $3 WHERE id = $1")
        .bind(report)
        .bind(mission)
        .bind(reward)
        .execute(pool)
        .await?;
    Ok(())
}

/// The report's mission is over. Its next one, if the object is still damaged, is another attempt.
pub async fn clear_mission(pool: &PgPool, report: Uuid) -> Result<()> {
    sqlx::query("UPDATE damage_reports SET mission_id = NULL, published_at = NULL, attempts = attempts + 1 WHERE id = $1")
        .bind(report)
        .execute(pool)
        .await?;
    Ok(())
}

/// The repair mission was completed: its reward was paid. The object is repaired, if not said yet, and
/// nobody is owed a compensation any more.
pub async fn completed(pool: &PgPool, report: Uuid, reward: i64) -> Result<()> {
    sqlx::query(
        "UPDATE damage_reports SET paid_out = $2, compensation = NULL, mission_id = NULL, published_at = NULL,
             attempts = attempts + 1, closed_at = coalesce(closed_at, now()), closed_as = coalesce(closed_as, 'repaired')
         WHERE id = $1",
    )
    .bind(report)
    .bind(reward)
    .execute(pool)
    .await?;
    Ok(())
}

/// The mission of a report repaired by somebody else was cancelled: its holder is owed [amount].
pub async fn owe_compensation(pool: &PgPool, report: Uuid, amount: i64) -> Result<()> {
    sqlx::query(
        "UPDATE damage_reports SET compensation = $2, mission_id = NULL, published_at = NULL, attempts = attempts + 1
         WHERE id = $1 AND paid_out IS NULL",
    )
    .bind(report)
    .bind(amount)
    .execute(pool)
    .await?;
    Ok(())
}

/// The compensation reached its holder. Once: returns whether this call recorded it.
pub async fn compensation_paid(pool: &PgPool, report: Uuid) -> Result<bool> {
    let done = sqlx::query("UPDATE damage_reports SET paid_out = compensation WHERE id = $1 AND paid_out IS NULL AND compensation IS NOT NULL")
        .bind(report)
        .execute(pool)
        .await?;
    Ok(done.rows_affected() > 0)
}

/// The amount the fine debits, under its one key: written before the debit, lowered when the player
/// cannot pay it all.
pub async fn plan_fine(pool: &PgPool, report: Uuid, amount: i64) -> Result<()> {
    sqlx::query("UPDATE damage_reports SET fine_planned = $2 WHERE id = $1 AND fine_settled_at IS NULL")
        .bind(report)
        .bind(amount)
        .execute(pool)
        .await?;
    Ok(())
}

/// The fine is settled: [debited] taken, [standing] points of standing lost for the rest. Once: returns
/// whether this call settled it (only that call applies the standing and tells the player).
pub async fn settle_fine(pool: &PgPool, report: Uuid, debited: i64, standing: i64) -> Result<bool> {
    let done = sqlx::query(
        "UPDATE damage_reports SET fine_debited = $2, fine_standing = $3, fine_settled_at = now()
         WHERE id = $1 AND fine_settled_at IS NULL",
    )
    .bind(report)
    .bind(debited)
    .bind(standing)
    .execute(pool)
    .await?;
    Ok(done.rows_affected() > 0)
}
