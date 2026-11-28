//! `gateway_tokens`: what opens the gateway, for which NPCs, and how many.

use std::collections::HashSet;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rand::{RngCore, rngs::OsRng};
use serde::Serialize;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::error::{NpcError, Result};

const PREFIX: &str = "npcgw_";
pub const MAX_NPCS: i32 = 500;

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Token {
    pub id: Uuid,
    pub label: String,
    /// How many NPCs it may play.
    pub max_npcs: i32,
    /// Vehicle skills are granted to them.
    pub vehicles: bool,
    /// The project's own client: plays every enabled NPC no other token holds,
    /// and is trusted with what the service did itself (`docs/MIGRATION_CLIENT_MAISON.md`).
    pub house: bool,
    /// The game's services its NPCs may use, and how (`gateway::services`).
    pub services: sqlx::types::Json<crate::gateway::services::Grants>,
    pub created_by: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

const COLS: &str = "id, label, max_npcs, vehicles, house, services, created_by, created_at";

fn hash(key: &str) -> Vec<u8> {
    Sha256::digest(key.as_bytes()).to_vec()
}

fn new_key() -> String {
    let mut raw = [0u8; 32];
    OsRng.fill_bytes(&mut raw);
    format!("{PREFIX}{}", URL_SAFE_NO_PAD.encode(raw))
}

fn checked(max_npcs: i32) -> Result<i32> {
    if !(1..=MAX_NPCS).contains(&max_npcs) {
        return Err(NpcError::BadRequest(format!("maxNpcs must be within 1..={MAX_NPCS}")));
    }
    Ok(max_npcs)
}

fn missing(id: Uuid) -> NpcError {
    NpcError::NotFound(format!("gateway token {id}"))
}

/// A new token and its key, which cannot be read back.
pub async fn create(
    pool: &PgPool,
    label: &str,
    max_npcs: i32,
    vehicles: bool,
    services: &crate::gateway::services::Grants,
    by: &str,
) -> Result<(Token, String)> {
    let label = label.trim();
    if label.is_empty() || label.chars().count() > 100 {
        return Err(NpcError::BadRequest("label must be 1..=100 characters".into()));
    }
    let key = new_key();
    let t = sqlx::query_as(&format!(
        "INSERT INTO gateway_tokens (label, key_hash, max_npcs, vehicles, services, created_by)
         VALUES ($1, $2, $3, $4, $5, $6) RETURNING {COLS}"
    ))
    .bind(label)
    .bind(hash(&key))
    .bind(checked(max_npcs)?)
    .bind(vehicles)
    .bind(sqlx::types::Json(services))
    .bind(by)
    .fetch_one(pool)
    .await?;
    Ok((t, key))
}

pub async fn get(pool: &PgPool, id: Uuid) -> Result<Token> {
    sqlx::query_as(&format!("SELECT {COLS} FROM gateway_tokens WHERE id = $1"))
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| missing(id))
}

/// The NPCs a token plays: those attached to it, or for the house token those
/// attached to none.
pub async fn played_by(pool: &PgPool, t: &Token) -> Result<Vec<Uuid>> {
    if !t.house {
        return npcs(pool, t.id).await;
    }
    Ok(sqlx::query_scalar(
        "SELECT id FROM npcs n WHERE NOT EXISTS (SELECT 1 FROM gateway_token_npcs g WHERE g.npc_id = n.id) ORDER BY id",
    )
    .fetch_all(pool)
    .await?)
}

pub async fn all(pool: &PgPool) -> Result<Vec<Token>> {
    Ok(sqlx::query_as(&format!("SELECT {COLS} FROM gateway_tokens ORDER BY created_at")).fetch_all(pool).await?)
}

/// Change the limit or the vehicle grant. The limit never goes below what is
/// already attached: detach first, so it is clear which NPCs go.
pub async fn update(
    pool: &PgPool,
    id: Uuid,
    max_npcs: Option<i32>,
    vehicles: Option<bool>,
    services: Option<&crate::gateway::services::Grants>,
) -> Result<Token> {
    let mut tx = pool.begin().await?;
    let t = lock(&mut tx, id).await?;
    let max = checked(max_npcs.unwrap_or(t.max_npcs))?;
    let attached = count(&mut tx, id).await?;
    if attached > i64::from(max) {
        return Err(NpcError::Conflict(format!("{attached} NPCs are attached to this token; detach some first")));
    }
    let t = sqlx::query_as(&format!(
        "UPDATE gateway_tokens SET max_npcs = $2, vehicles = $3, services = $4 WHERE id = $1 RETURNING {COLS}"
    ))
        .bind(id)
        .bind(max)
        .bind(vehicles.unwrap_or(t.vehicles))
        .bind(sqlx::types::Json(services.cloned().unwrap_or(t.services.0)))
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(t)
}

/// A new key for the token; the old one no longer opens anything.
pub async fn rotate(pool: &PgPool, id: Uuid) -> Result<String> {
    let key = new_key();
    let r = sqlx::query("UPDATE gateway_tokens SET key_hash = $2 WHERE id = $1")
        .bind(id)
        .bind(hash(&key))
        .execute(pool)
        .await?;
    if r.rows_affected() == 0 {
        return Err(missing(id));
    }
    Ok(key)
}

/// The house token, with this key: created, or its key replaced. Idempotent,
/// so the service can set it at every start from a secret.
pub async fn ensure_house(pool: &PgPool, key: &str) -> Result<Token> {
    if !key.starts_with(PREFIX) || key.len() < PREFIX.len() + 32 {
        return Err(NpcError::Config(format!("the house key must start with '{PREFIX}' and be long enough")));
    }
    Ok(sqlx::query_as(&format!(
        "INSERT INTO gateway_tokens (label, key_hash, max_npcs, vehicles, house, services, created_by)
         VALUES ('house', $1, $2, TRUE, TRUE, $3, 'service')
         ON CONFLICT (house) WHERE house DO UPDATE SET key_hash = EXCLUDED.key_hash, services = EXCLUDED.services
         RETURNING {COLS}"
    ))
    .bind(hash(key))
    .bind(MAX_NPCS)
    .bind(sqlx::types::Json(crate::gateway::services::all()))
    .fetch_one(pool)
    .await?)
}

/// A house token, with a new key shown once. Refused if there is one already.
pub async fn create_house(pool: &PgPool, by: &str) -> Result<(Token, String)> {
    let key = new_key();
    let t = sqlx::query_as(&format!(
        "INSERT INTO gateway_tokens (label, key_hash, max_npcs, vehicles, house, services, created_by)
         VALUES ('house', $1, $2, TRUE, TRUE, $3, $4)
         ON CONFLICT (house) WHERE house DO NOTHING RETURNING {COLS}"
    ))
    .bind(hash(&key))
    .bind(MAX_NPCS)
    .bind(sqlx::types::Json(crate::gateway::services::all()))
    .bind(by)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| NpcError::Conflict("there is a house token already".into()))?;
    Ok((t, key))
}

/// Its NPCs go back to the service.
pub async fn delete(pool: &PgPool, id: Uuid) -> Result<()> {
    let r = sqlx::query("DELETE FROM gateway_tokens WHERE id = $1").bind(id).execute(pool).await?;
    if r.rows_affected() == 0 {
        return Err(missing(id));
    }
    Ok(())
}

/// Attach NPCs, all or none. Refused past the token's limit, or when one is
/// already played by another token.
pub async fn attach(pool: &PgPool, id: Uuid, npcs: &[Uuid]) -> Result<()> {
    let mut tx = pool.begin().await?;
    let t = lock(&mut tx, id).await?;
    if t.house {
        return Err(NpcError::BadRequest("the house token plays every NPC no other token holds".into()));
    }
    for npc in npcs {
        let holder: Option<Uuid> = sqlx::query_scalar(
            "INSERT INTO gateway_token_npcs (npc_id, token_id) VALUES ($1, $2)
             ON CONFLICT (npc_id) DO UPDATE SET npc_id = EXCLUDED.npc_id RETURNING token_id",
        )
        .bind(npc)
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        if holder != Some(id) {
            return Err(NpcError::Conflict(format!("NPC {npc} is already attached to another token")));
        }
    }
    let n = count(&mut tx, id).await?;
    if n > i64::from(t.max_npcs) {
        return Err(NpcError::Conflict(format!("this token may play {} NPCs, {n} asked", t.max_npcs)));
    }
    tx.commit().await?;
    Ok(())
}

pub async fn detach(pool: &PgPool, id: Uuid, npc: Uuid) -> Result<()> {
    let r = sqlx::query("DELETE FROM gateway_token_npcs WHERE token_id = $1 AND npc_id = $2")
        .bind(id)
        .bind(npc)
        .execute(pool)
        .await?;
    if r.rows_affected() == 0 {
        return Err(NpcError::NotFound(format!("NPC {npc} on this token")));
    }
    Ok(())
}

async fn lock(tx: &mut sqlx::PgConnection, id: Uuid) -> Result<Token> {
    sqlx::query_as(&format!("SELECT {COLS} FROM gateway_tokens WHERE id = $1 FOR UPDATE"))
        .bind(id)
        .fetch_optional(tx)
        .await?
        .ok_or_else(|| missing(id))
}

async fn count(tx: &mut sqlx::PgConnection, id: Uuid) -> Result<i64> {
    Ok(sqlx::query_scalar("SELECT count(*) FROM gateway_token_npcs WHERE token_id = $1")
        .bind(id)
        .fetch_one(tx)
        .await?)
}

pub async fn by_key(pool: &PgPool, key: &str) -> Result<Option<Token>> {
    if !key.starts_with(PREFIX) {
        return Ok(None);
    }
    Ok(sqlx::query_as(&format!("SELECT {COLS} FROM gateway_tokens WHERE key_hash = $1"))
        .bind(hash(key))
        .fetch_optional(pool)
        .await?)
}

/// Does `key` play `npc`? The house token plays those no other token holds.
pub async fn plays(pool: &PgPool, key: &str, npc: Uuid) -> Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM gateway_token_npcs n JOIN gateway_tokens t ON t.id = n.token_id
                        WHERE t.key_hash = $1 AND n.npc_id = $2)
             OR EXISTS (SELECT 1 FROM gateway_tokens t WHERE t.key_hash = $1 AND t.house
                        AND NOT EXISTS (SELECT 1 FROM gateway_token_npcs n WHERE n.npc_id = $2))",
    )
    .bind(hash(key))
    .bind(npc)
    .fetch_one(pool)
    .await?)
}

/// NPCs attached to a token.
pub async fn npcs(pool: &PgPool, id: Uuid) -> Result<Vec<Uuid>> {
    Ok(sqlx::query_scalar("SELECT npc_id FROM gateway_token_npcs WHERE token_id = $1 ORDER BY npc_id")
        .bind(id)
        .fetch_all(pool)
        .await?)
}

/// Those of them that may be in game now, with their names. Nobody while the
/// global switch is off, as for the NPCs the service runs.
pub async fn roster(pool: &PgPool, t: &Token) -> Result<Vec<(Uuid, String)>> {
    let mine = if t.house {
        "NOT EXISTS (SELECT 1 FROM gateway_token_npcs g WHERE g.npc_id = n.id)"
    } else {
        "EXISTS (SELECT 1 FROM gateway_token_npcs g WHERE g.npc_id = n.id AND g.token_id = $1)"
    };
    Ok(sqlx::query_as(&format!(
        "SELECT n.id, n.display_name FROM npcs n
         LEFT JOIN npc_moderation m ON m.npc_id = n.id
         WHERE {mine} AND n.enabled
           AND COALESCE((SELECT npcs_enabled FROM settings LIMIT 1), FALSE)
           AND NOT COALESCE(m.quarantined, FALSE) AND NOT COALESCE(m.banned, FALSE)
         ORDER BY n.id"
    ))
    .bind(t.id)
    .fetch_all(pool)
    .await?)
}

/// NPCs the service does not run itself: those a token holds, and all of them
/// while there is a house token.
pub async fn remote_npcs(pool: &PgPool) -> Result<HashSet<Uuid>> {
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT npc_id FROM gateway_token_npcs
         UNION SELECT id FROM npcs WHERE EXISTS (SELECT 1 FROM gateway_tokens WHERE house)",
    )
    .fetch_all(pool)
    .await?;
    Ok(ids.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn npc(pool: &PgPool, name: &str) -> Uuid {
        let id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO npcs (id, login, password_enc, first_name, last_name, display_name, enabled)
             VALUES ($1, $2, '\\x00', 'a', 'b', $2, TRUE)",
        )
        .bind(id)
        .bind(name)
        .execute(pool)
        .await
        .unwrap();
        id
    }

    #[tokio::test]
    async fn a_token_plays_its_npcs_up_to_its_limit() {
        let Some(pool) = crate::db::testdb::fresh().await else { return };
        let (a, b, c) = (npc(&pool, "a").await, npc(&pool, "b").await, npc(&pool, "c").await);
        let (t, key) = create(&pool, "farm", 2, true, &Default::default(), "adm").await.unwrap();
        assert!(create(&pool, "x", 0, true, &Default::default(), "adm").await.is_err());
        assert!(attach(&pool, t.id, &[a, b, c]).await.is_err(), "over the limit");
        assert!(npcs(&pool, t.id).await.unwrap().is_empty(), "all or none");
        attach(&pool, t.id, &[a, b]).await.unwrap();
        attach(&pool, t.id, &[a]).await.unwrap();
        assert!(attach(&pool, t.id, &[c]).await.is_err());
        assert!(update(&pool, t.id, Some(1), None, None).await.is_err(), "below what is attached");
        assert!(plays(&pool, &key, a).await.unwrap() && !plays(&pool, &key, c).await.unwrap());

        let (u, _) = create(&pool, "other", 5, false, &Default::default(), "adm").await.unwrap();
        assert!(attach(&pool, u.id, &[c, a]).await.is_err(), "a is taken");
        assert!(!remote_npcs(&pool).await.unwrap().contains(&c), "all or none");

        crate::db::moderation::set_quarantined(&pool, b, true).await.unwrap();
        assert!(roster(&pool, &t).await.unwrap().is_empty(), "global switch off");
        crate::db::settings::set_enabled(&pool, true, None).await.unwrap();
        assert_eq!(roster(&pool, &t).await.unwrap(), [(a, "a".to_string())]);

        let new = rotate(&pool, t.id).await.unwrap();
        assert!(by_key(&pool, &key).await.unwrap().is_none() && !plays(&pool, &key, a).await.unwrap());
        assert!(by_key(&pool, &new).await.unwrap().is_some_and(|x| x.vehicles && x.max_npcs == 2));
        detach(&pool, t.id, b).await.unwrap();
        update(&pool, t.id, Some(1), Some(false), None).await.unwrap();
        delete(&pool, t.id).await.unwrap();
        assert!(remote_npcs(&pool).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn the_house_token_plays_every_npc_no_other_token_holds() {
        let Some(pool) = crate::db::testdb::fresh().await else { return };
        crate::db::settings::set_enabled(&pool, true, None).await.unwrap();
        let (a, b) = (npc(&pool, "a").await, npc(&pool, "b").await);
        let (t, _) = create(&pool, "player", 1, false, &Default::default(), "adm").await.unwrap();
        attach(&pool, t.id, &[a]).await.unwrap();
        assert_eq!(remote_npcs(&pool).await.unwrap().len(), 1, "no house: the service runs b");

        assert!(ensure_house(&pool, "npcgw_short").await.is_err());
        let key = format!("{PREFIX}{}", "k".repeat(40));
        let h = ensure_house(&pool, &key).await.unwrap();
        assert_eq!(h.services.0, crate::gateway::services::all(), "the house client may use every service");
        assert_eq!(ensure_house(&pool, &key).await.unwrap().id, h.id, "idempotent");
        assert!(create_house(&pool, "adm").await.is_err(), "one house token");
        assert!(attach(&pool, h.id, &[b]).await.is_err(), "nothing to attach");
        assert_eq!(roster(&pool, &h).await.unwrap(), [(b, "b".to_string())]);
        assert!(plays(&pool, &key, b).await.unwrap() && !plays(&pool, &key, a).await.unwrap());
        assert_eq!(remote_npcs(&pool).await.unwrap().len(), 2, "the service runs none");
        assert_eq!(played_by(&pool, &h).await.unwrap(), [b]);
        delete(&pool, h.id).await.unwrap();
        assert_eq!(remote_npcs(&pool).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn simultaneous_attachments_cannot_pass_the_limit() {
        let Some(pool) = crate::db::testdb::fresh().await else { return };
        let (t, _) = create(&pool, "farm", 3, false, &Default::default(), "adm").await.unwrap();
        let mut tasks = Vec::new();
        for i in 0..10 {
            let id = npc(&pool, &format!("n{i}")).await;
            let pool = pool.clone();
            tasks.push(tokio::spawn(async move { attach(&pool, t.id, &[id]).await.is_ok() }));
        }
        let mut ok = 0;
        for t in tasks {
            ok += usize::from(t.await.unwrap());
        }
        assert_eq!((ok, npcs(&pool, t.id).await.unwrap().len()), (3, 3));
    }
}
