//! The missions people wrote (ADR 0032).

use serde::Serialize;
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::error::Result;

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Written {
    pub mission_id: Uuid,
    pub village_id: Uuid,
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

const COLS: &str = "mission_id, village_id, title_en, title_fr, credits, issuer_id, issuer_type, issuer_name, written_at, expires_at";

pub async fn insert(pool: &PgPool, w: &Written, by: &str) -> Result<()> {
    sqlx::query("INSERT INTO written_missions (mission_id, village_id, title_en, title_fr, credits, issuer_id, issuer_type, issuer_name, written_at, expires_at, written_by) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)")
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
        .execute(pool)
        .await?;
    Ok(())
}

/// Those whose time is not over, the newest first.
pub async fn on_offer(pool: &PgPool) -> Result<Vec<Written>> {
    Ok(sqlx::query_as(&format!("SELECT {COLS} FROM written_missions WHERE expires_at > now() ORDER BY written_at DESC")).fetch_all(pool).await?)
}

pub async fn get(pool: &PgPool, id: Uuid) -> Result<Option<Written>> {
    Ok(sqlx::query_as(&format!("SELECT {COLS} FROM written_missions WHERE mission_id = $1")).bind(id).fetch_optional(pool).await?)
}

pub async fn delete(pool: &PgPool, id: Uuid) -> Result<()> {
    sqlx::query("DELETE FROM written_missions WHERE mission_id = $1").bind(id).execute(pool).await?;
    Ok(())
}
