//! The missions people wrote (ADR 0032).

use serde::{Deserialize, Serialize};
use sqlx::{types::Json, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::error::Result;

/// What a mission asks for, as the panel says it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum Step {
    /// Go there.
    Visit { village_id: Uuid },
    /// Shelve a good in its warehouse, wherever it comes from.
    Deliver { village_id: Uuid, resource_id: Uuid, quantity: i64 },
    /// Take a good off a warehouse and shelve it in another.
    Transport { from_village_id: Uuid, village_id: Uuid, resource_id: Uuid, quantity: i64 },
}

impl Step {
    /// Where it ends.
    pub fn village(&self) -> Uuid {
        match self {
            Self::Visit { village_id } | Self::Deliver { village_id, .. } | Self::Transport { village_id, .. } => *village_id,
        }
    }

    pub fn carries(&self) -> bool {
        !matches!(self, Self::Visit { .. })
    }
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Written {
    pub mission_id: Uuid,
    /// Where it ends.
    pub village_id: Uuid,
    pub steps: Json<Vec<Step>>,
    pub title_en: String,
    pub title_fr: String,
    pub credits: i64,
    /// Who offers it, and pays.
    pub issuer_id: Uuid,
    pub issuer_type: String,
    pub issuer_name: String,
    #[serde(with = "time::serde::rfc3339")]
    pub written_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
}

/// Goods a transport of one is to take off a warehouse.
#[derive(Debug, Clone)]
pub struct Take {
    pub step: i32,
    pub warehouse_id: Uuid,
    pub resource_id: Uuid,
    pub quantity: i64,
}

const COLS: &str = "mission_id, village_id, steps, title_en, title_fr, credits, issuer_id, issuer_type, issuer_name, written_at, expires_at";

pub async fn insert(pool: &PgPool, w: &Written, takes: &[Take], by: &str) -> Result<()> {
    let mut tx = pool.begin().await?;
    sqlx::query("INSERT INTO written_missions (mission_id, village_id, title_en, title_fr, credits, issuer_id, issuer_type, issuer_name, written_at, expires_at, written_by, steps) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)")
        .bind(w.mission_id)
        .bind(w.village_id)
        .bind(&w.title_en)
        .bind(&w.title_fr)
        .bind(w.credits)
        .bind(w.issuer_id)
        .bind(&w.issuer_type)
        .bind(&w.issuer_name)
        .bind(w.written_at)
        .bind(w.expires_at)
        .bind(by)
        .bind(&w.steps)
        .execute(&mut *tx)
        .await?;
    for t in takes {
        sqlx::query("INSERT INTO written_takes (mission_id, step, warehouse_id, resource_id, quantity) VALUES ($1, $2, $3, $4, $5)")
            .bind(w.mission_id)
            .bind(t.step)
            .bind(t.warehouse_id)
            .bind(t.resource_id)
            .bind(t.quantity)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Those whose time is not over and that nobody finished, the newest first.
pub async fn on_offer(pool: &PgPool) -> Result<Vec<Written>> {
    Ok(sqlx::query_as(&format!("SELECT {COLS} FROM written_missions WHERE expires_at > now() AND closed_at IS NULL ORDER BY written_at DESC")).fetch_all(pool).await?)
}

/// Nobody can do them any more: the goods they counted on are free again.
pub async fn close(pool: &PgPool, ids: &[Uuid]) -> Result<()> {
    sqlx::query("UPDATE written_missions SET closed_at = now() WHERE mission_id = ANY($1)").bind(ids).execute(pool).await?;
    Ok(())
}

/// What those on offer are to take of [good] off [warehouse].
pub async fn promised(pool: &PgPool, warehouse: Uuid, good: Uuid) -> Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT COALESCE(sum(t.quantity), 0)::BIGINT FROM written_takes t JOIN written_missions w USING (mission_id)
         WHERE t.warehouse_id = $1 AND t.resource_id = $2 AND w.closed_at IS NULL AND w.expires_at > now()",
    )
    .bind(warehouse)
    .bind(good)
    .fetch_one(pool)
    .await?)
}

pub async fn get(pool: &PgPool, id: Uuid) -> Result<Option<Written>> {
    Ok(sqlx::query_as(&format!("SELECT {COLS} FROM written_missions WHERE mission_id = $1")).bind(id).fetch_optional(pool).await?)
}

pub async fn delete(pool: &PgPool, id: Uuid) -> Result<()> {
    sqlx::query("DELETE FROM written_missions WHERE mission_id = $1").bind(id).execute(pool).await?;
    Ok(())
}
