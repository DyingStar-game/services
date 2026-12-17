//! The words and phrases no NPC may say (`gateway::speech_filter`).

use serde::Serialize;
use sqlx::PgPool;
use time::OffsetDateTime;

use crate::error::Result;

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: i64,
    pub phrase: String,
    pub added_by: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub added_at: OffsetDateTime,
}

pub async fn list(pool: &PgPool) -> Result<Vec<Entry>> {
    Ok(sqlx::query_as("SELECT id, phrase, added_by, added_at FROM speech_blocklist ORDER BY phrase")
        .fetch_all(pool)
        .await?)
}

/// Add a phrase (already normalised); `None`: it was already there.
pub async fn add(pool: &PgPool, phrase: &str, by: Option<&str>) -> Result<Option<Entry>> {
    Ok(sqlx::query_as(
        "INSERT INTO speech_blocklist (phrase, added_by) VALUES ($1, $2)
         ON CONFLICT (phrase) DO NOTHING RETURNING id, phrase, added_by, added_at",
    )
    .bind(phrase)
    .bind(by)
    .fetch_optional(pool)
    .await?)
}

/// `false`: there was no such entry.
pub async fn remove(pool: &PgPool, id: i64) -> Result<bool> {
    Ok(sqlx::query("DELETE FROM speech_blocklist WHERE id = $1").bind(id).execute(pool).await?.rows_affected() > 0)
}
