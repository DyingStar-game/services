//! The scenarios: several events told as one story (ADR 0029).

use serde::{Deserialize, Serialize};
use sqlx::{types::Json, PgPool};
use uuid::Uuid;

use crate::error::Result;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub kind: String,
    /// Seconds after the step before it; after it is played, for the first.
    pub after: i64,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Scenario {
    pub id: Uuid,
    pub name: String,
    pub steps: Json<Vec<Step>>,
}

pub async fn list(pool: &PgPool) -> Result<Vec<Scenario>> {
    Ok(sqlx::query_as("SELECT id, name, steps FROM scenarios ORDER BY lower(name), id").fetch_all(pool).await?)
}

pub async fn get(pool: &PgPool, id: Uuid) -> Result<Option<Scenario>> {
    Ok(sqlx::query_as("SELECT id, name, steps FROM scenarios WHERE id = $1").bind(id).fetch_optional(pool).await?)
}

/// Writes one, over the one it replaces if any.
pub async fn put(pool: &PgPool, id: Uuid, name: &str, steps: &[Step], by: &str) -> Result<Scenario> {
    Ok(sqlx::query_as(
        "INSERT INTO scenarios (id, name, steps, written_by) VALUES ($1, $2, $3, $4)
         ON CONFLICT (id) DO UPDATE SET name = $2, steps = $3, written_by = $4, written_at = now() RETURNING id, name, steps",
    )
    .bind(id)
    .bind(name)
    .bind(Json(steps))
    .bind(by)
    .fetch_one(pool)
    .await?)
}

pub async fn delete(pool: &PgPool, id: Uuid) -> Result<()> {
    sqlx::query("DELETE FROM scenarios WHERE id = $1").bind(id).execute(pool).await?;
    Ok(())
}
