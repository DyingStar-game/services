//! The NPCs' identities: a Keycloak account each (login, sealed password),
//! names, their planet, and the token whose client declared them. What they do,
//! and when they play, is their client's (`docs/NPC_GATEWAY.md`).

use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::error::{NpcError, Result};

/// One NPC as stored. The sealed password never leaves the service.
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct NpcRow {
    pub id: Uuid,
    pub login: String,
    #[serde(skip)]
    pub password_enc: Vec<u8>,
    #[serde(skip)]
    pub password_key_id: i16,
    pub first_name: String,
    pub last_name: String,
    pub display_name: String,
    /// The token whose client holds it.
    pub token_id: Option<Uuid>,
    /// Its planet (its clock); `None` = the service's default.
    pub planet: Option<String>,
    pub kc_state: String,
    pub kc_error: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_seen_at: Option<OffsetDateTime>,
    pub notes: Option<String>,
    pub created_by: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

const COLS: &str = "id, login, password_enc, password_key_id, first_name, last_name, display_name,
    (SELECT g.token_id FROM gateway_token_npcs g WHERE g.npc_id = npcs.id) AS token_id, planet, kc_state, kc_error, last_seen_at, notes, created_by, created_at, updated_at";

/// A row to insert (Keycloak account already created).
pub struct NewNpc {
    pub id: Uuid,
    pub login: String,
    pub password_enc: Vec<u8>,
    pub first_name: String,
    pub last_name: String,
    pub display_name: String,
    pub planet: Option<String>,
    pub created_by: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NpcFilter {
    /// The NPCs of one token.
    pub token: Option<Uuid>,
    /// Matches display name, login or a former name (case-insensitive substring).
    pub q: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

pub async fn list(pool: &PgPool, f: &NpcFilter) -> Result<(Vec<NpcRow>, i64)> {
    let filter =
        "($1::UUID IS NULL OR EXISTS (SELECT 1 FROM gateway_token_npcs g WHERE g.npc_id = npcs.id AND g.token_id = $1))
        AND ($2::TEXT IS NULL OR display_name ILIKE '%' || $2 || '%' OR login ILIKE '%' || $2 || '%'
             -- A former name finds it too: its moderation follows it, not its name.
             OR EXISTS (SELECT 1 FROM npc_names h WHERE h.npc_id = npcs.id AND h.old_name ILIKE '%' || $2 || '%'))";
    let total: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM npcs WHERE {filter}"))
        .bind(f.token)
        .bind(&f.q)
        .fetch_one(pool)
        .await?;
    let rows =
        sqlx::query_as(&format!("SELECT {COLS} FROM npcs WHERE {filter} ORDER BY created_at, id LIMIT $3 OFFSET $4"))
            .bind(f.token)
            .bind(&f.q)
            .bind(f.limit.unwrap_or(100).clamp(1, 1000))
            .bind(f.offset.unwrap_or(0).max(0))
            .fetch_all(pool)
            .await?;
    Ok((rows, total))
}

pub async fn get(pool: &PgPool, id: Uuid) -> Result<Option<NpcRow>> {
    Ok(sqlx::query_as(&format!("SELECT {COLS} FROM npcs WHERE id = $1")).bind(id).fetch_optional(pool).await?)
}

pub async fn require(pool: &PgPool, id: Uuid) -> Result<NpcRow> {
    get(pool, id).await?.ok_or_else(|| NpcError::NotFound(format!("NPC {id}")))
}

pub async fn display_name_taken(pool: &PgPool, name: &str) -> Result<bool> {
    Ok(sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM npcs WHERE lower(display_name) = lower($1))")
        .bind(name)
        .fetch_one(pool)
        .await?)
}

pub async fn insert<'e, E>(exec: E, n: &NewNpc) -> Result<NpcRow>
where
    E: sqlx::Executor<'e, Database = sqlx::Postgres>,
{
    Ok(sqlx::query_as(&format!(
        "INSERT INTO npcs (id, login, password_enc, password_key_id, first_name, last_name, display_name,
             planet, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
         RETURNING {COLS}"
    ))
    .bind(n.id)
    .bind(&n.login)
    .bind(&n.password_enc)
    .bind(crate::crypto::KEY_ID)
    .bind(&n.first_name)
    .bind(&n.last_name)
    .bind(&n.display_name)
    .bind(&n.planet)
    .bind(&n.created_by)
    .fetch_one(exec)
    .await?)
}

/// Write back every editable column of `row` (the caller validated it).
pub async fn save(pool: &PgPool, row: &NpcRow) -> Result<NpcRow> {
    Ok(sqlx::query_as(&format!(
        "UPDATE npcs SET first_name = $2, last_name = $3, display_name = $4,
             planet = $5, notes = $6, updated_at = now()
         WHERE id = $1 RETURNING {COLS}"
    ))
    .bind(row.id)
    .bind(&row.first_name)
    .bind(&row.last_name)
    .bind(&row.display_name)
    .bind(&row.planet)
    .bind(&row.notes)
    .fetch_one(pool)
    .await?)
}

/// How many NPCs, and how many a client holds.
pub async fn counts(pool: &PgPool) -> Result<(i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT count(*), count(*) FILTER (WHERE EXISTS (SELECT 1 FROM gateway_token_npcs g WHERE g.npc_id = npcs.id))
         FROM npcs",
    )
    .fetch_one(pool)
    .await?)
}

pub async fn delete(pool: &PgPool, id: Uuid) -> Result<bool> {
    let res = sqlx::query("DELETE FROM npcs WHERE id = $1").bind(id).execute(pool).await?;
    Ok(res.rows_affected() > 0)
}

pub async fn set_password(pool: &PgPool, id: Uuid, password_enc: &[u8]) -> Result<()> {
    sqlx::query(
        "UPDATE npcs SET password_enc = $2, password_key_id = $3, kc_state = 'ready', kc_error = NULL,
             updated_at = now()
         WHERE id = $1",
    )
    .bind(id)
    .bind(password_enc)
    .bind(crate::crypto::KEY_ID)
    .execute(pool)
    .await?;
    Ok(())
}

/// Record a Keycloak login problem (`error`) or its resolution (`ready`).
/// Leaves `updated_at` alone: this is not a configuration change.
pub async fn set_kc_state(pool: &PgPool, id: Uuid, state: &str, error: Option<&str>) -> Result<()> {
    sqlx::query("UPDATE npcs SET kc_state = $2, kc_error = $3 WHERE id = $1")
        .bind(id)
        .bind(state)
        .bind(error)
        .execute(pool)
        .await?;
    Ok(())
}

/// Stamp a game session start.
pub async fn touch_seen(pool: &PgPool, id: Uuid) -> Result<()> {
    sqlx::query("UPDATE npcs SET last_seen_at = now() WHERE id = $1").bind(id).execute(pool).await?;
    Ok(())
}

/// One name an NPC was known by (`npc_names`).
#[derive(Debug, Clone, serde::Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct NameChange {
    pub old_name: String,
    pub new_name: String,
    pub by_whom: String,
    pub by_client: bool,
    #[serde(with = "time::serde::rfc3339")]
    pub at: time::OffsetDateTime,
}

/// Its names, newest first.
pub async fn names(pool: &PgPool, npc: Uuid) -> Result<Vec<NameChange>> {
    Ok(sqlx::query_as(
        "SELECT old_name, new_name, by_whom, by_client, at FROM npc_names WHERE npc_id = $1 ORDER BY id DESC LIMIT 100",
    )
    .bind(npc)
    .fetch_all(pool)
    .await?)
}

/// When its client last renamed it.
pub async fn last_client_rename(pool: &PgPool, npc: Uuid) -> Result<Option<time::OffsetDateTime>> {
    Ok(sqlx::query_scalar("SELECT max(at) FROM npc_names WHERE npc_id = $1 AND by_client")
        .bind(npc)
        .fetch_one(pool)
        .await?)
}

/// Keep a rename in its history.
pub async fn name_changed(pool: &PgPool, npc: Uuid, old: &str, new: &str, by: &str, by_client: bool) -> Result<()> {
    sqlx::query("INSERT INTO npc_names (npc_id, old_name, new_name, by_whom, by_client) VALUES ($1, $2, $3, $4, $5)")
        .bind(npc)
        .bind(old)
        .bind(new)
        .bind(by)
        .bind(by_client)
        .execute(pool)
        .await?;
    Ok(())
}
