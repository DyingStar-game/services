//! `gateway_tokens`: what opens the gateway, and the NPCs each token's client
//! declared (`gateway_token_npcs`), within its limit.

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use rand::{rngs::OsRng, RngCore};
use serde::Serialize;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::error::{NpcError, Result};

const PREFIX: &str = "npcgw_";
pub const MAX_NPCS: i32 = 500;
/// The cluster client's own (`provisioned`): it holds the project's NPCs.
pub const CLUSTER_MAX_NPCS: i32 = 5000;

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Token {
    pub id: Uuid,
    pub label: String,
    /// How many NPCs it may play.
    pub max_npcs: i32,
    /// Vehicle skills are granted to them.
    pub vehicles: bool,
    /// Its key is set by the service at start (`GATEWAY_CLUSTER_KEY`): the client
    /// the project runs in the cluster. Nothing more than that.
    pub provisioned: bool,
    /// The game's services its NPCs may use, and how (`gateway::services`).
    pub services: sqlx::types::Json<crate::gateway::services::Grants>,
    /// Writes to the game's services per hour (0: no limit); `None`: `SERVICE_WRITES_PER_HOUR`.
    pub writes_per_hour: Option<i32>,
    /// Sentences per minute, each NPC; `None`: the gateway's own (60).
    pub say_per_minute: Option<i32>,
    pub created_by: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

const COLS: &str =
    "id, label, max_npcs, vehicles, provisioned, services, writes_per_hour, say_per_minute, created_by, created_at";

fn hash(key: &str) -> Vec<u8> {
    Sha256::digest(key.as_bytes()).to_vec()
}

fn new_key() -> String {
    let mut raw = [0u8; 32];
    OsRng.fill_bytes(&mut raw);
    format!("{PREFIX}{}", URL_SAFE_NO_PAD.encode(raw))
}

fn checked(max_npcs: i32, provisioned: bool) -> Result<i32> {
    let most = if provisioned { CLUSTER_MAX_NPCS } else { MAX_NPCS };
    if !(1..=most).contains(&max_npcs) {
        return Err(NpcError::BadRequest(format!("maxNpcs must be within 1..={most}")));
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
    .bind(checked(max_npcs, false)?)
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

pub async fn all(pool: &PgPool) -> Result<Vec<Token>> {
    Ok(sqlx::query_as(&format!("SELECT {COLS} FROM gateway_tokens ORDER BY created_at")).fetch_all(pool).await?)
}

/// The rates a patch sets: `None` leaves it, `Some(None)` goes back to the default.
#[derive(Debug, Clone, Copy, Default)]
pub struct Rates {
    pub writes_per_hour: Option<Option<i32>>,
    pub say_per_minute: Option<Option<i32>>,
}

/// Change the limit, the vehicle grant, the services or the rates. The limit never goes
/// below what its client declared: its client releases some first.
pub async fn update(
    pool: &PgPool,
    id: Uuid,
    max_npcs: Option<i32>,
    vehicles: Option<bool>,
    services: Option<&crate::gateway::services::Grants>,
    rates: Rates,
) -> Result<Token> {
    let mut tx = pool.begin().await?;
    let t = lock(&mut tx, id).await?;
    let max = checked(max_npcs.unwrap_or(t.max_npcs), t.provisioned)?;
    let attached = count(&mut tx, id).await?;
    if attached > i64::from(max) {
        return Err(NpcError::Conflict(format!(
            "this token's client declared {attached} NPCs; it releases some first"
        )));
    }
    let t = sqlx::query_as(&format!(
        "UPDATE gateway_tokens SET max_npcs = $2, vehicles = $3, services = $4,
                writes_per_hour = $5, say_per_minute = $6 WHERE id = $1 RETURNING {COLS}"
    ))
    .bind(id)
    .bind(max)
    .bind(vehicles.unwrap_or(t.vehicles))
    .bind(sqlx::types::Json(services.cloned().unwrap_or(t.services.0)))
    .bind(rates.writes_per_hour.unwrap_or(t.writes_per_hour))
    .bind(rates.say_per_minute.unwrap_or(t.say_per_minute))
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

/// The cluster's token, with this key: created, or its key replaced. Idempotent,
/// so the service can set it at every start from a secret. The NPCs no token
/// holds become its own: those of a database migrated from the service that
/// played them itself (`develop`), whose migration ran before this token was.
pub async fn ensure_provisioned(pool: &PgPool, key: &str) -> Result<Token> {
    if !key.starts_with(PREFIX) || key.len() < PREFIX.len() + 32 {
        return Err(NpcError::Config(format!("GATEWAY_CLUSTER_KEY must start with '{PREFIX}' and be long enough")));
    }
    let mut tx = pool.begin().await?;
    let t: Token = sqlx::query_as(&format!(
        "INSERT INTO gateway_tokens (label, key_hash, max_npcs, vehicles, provisioned, services, created_by)
         VALUES ('cluster', $1, $2, TRUE, TRUE, $3, 'service')
         ON CONFLICT (provisioned) WHERE provisioned DO UPDATE SET key_hash = EXCLUDED.key_hash
         RETURNING {COLS}"
    ))
    .bind(hash(key))
    .bind(CLUSTER_MAX_NPCS)
    .bind(sqlx::types::Json(crate::gateway::services::all()))
    .fetch_one(&mut *tx)
    .await?;
    let adopted = sqlx::query(
        "INSERT INTO gateway_token_npcs (npc_id, token_id)
         SELECT n.id, $1 FROM npcs n
          WHERE NOT EXISTS (SELECT 1 FROM gateway_token_npcs g WHERE g.npc_id = n.id)",
    )
    .bind(t.id)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    tx.commit().await?;
    if adopted > 0 {
        tracing::info!(adopted, "NPCs no token held are the cluster client's now");
    }
    Ok(t)
}

/// The token only: the caller deletes its NPCs first.
pub async fn delete(pool: &PgPool, id: Uuid) -> Result<()> {
    let r = sqlx::query("DELETE FROM gateway_tokens WHERE id = $1").bind(id).execute(pool).await?;
    if r.rows_affected() == 0 {
        return Err(missing(id));
    }
    Ok(())
}

/// `npc` now belongs to token `id`, within its limit: a new NPC its client
/// declared, or one another client handed over. In the caller's transaction.
pub async fn take(tx: &mut sqlx::PgConnection, id: Uuid, npc: Uuid) -> Result<()> {
    let t = lock(&mut *tx, id).await?;
    if count(&mut *tx, id).await? >= i64::from(t.max_npcs) {
        return Err(NpcError::Conflict(format!("this token may hold {} NPCs", t.max_npcs)));
    }
    sqlx::query(
        "INSERT INTO gateway_token_npcs (npc_id, token_id) VALUES ($1, $2)
         ON CONFLICT (npc_id) DO UPDATE SET token_id = EXCLUDED.token_id",
    )
    .bind(npc)
    .bind(id)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

/// The token an NPC belongs to.
pub async fn owner(pool: &PgPool, npc: Uuid) -> Result<Option<Uuid>> {
    Ok(sqlx::query_scalar("SELECT token_id FROM gateway_token_npcs WHERE npc_id = $1")
        .bind(npc)
        .fetch_optional(pool)
        .await?)
}

async fn lock(tx: &mut sqlx::PgConnection, id: Uuid) -> Result<Token> {
    sqlx::query_as(&format!("SELECT {COLS} FROM gateway_tokens WHERE id = $1 FOR UPDATE"))
        .bind(id)
        .fetch_optional(tx)
        .await?
        .ok_or_else(|| missing(id))
}

async fn count(tx: &mut sqlx::PgConnection, id: Uuid) -> Result<i64> {
    Ok(sqlx::query_scalar("SELECT count(*) FROM gateway_token_npcs WHERE token_id = $1").bind(id).fetch_one(tx).await?)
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

/// Does `key` hold `npc`?
pub async fn plays(pool: &PgPool, key: &str, npc: Uuid) -> Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM gateway_token_npcs n JOIN gateway_tokens t ON t.id = n.token_id
                        WHERE t.key_hash = $1 AND n.npc_id = $2)",
    )
    .bind(hash(key))
    .bind(npc)
    .fetch_one(pool)
    .await?)
}

/// The NPCs a token holds.
pub async fn npcs(pool: &PgPool, id: Uuid) -> Result<Vec<Uuid>> {
    Ok(sqlx::query_scalar("SELECT npc_id FROM gateway_token_npcs WHERE token_id = $1 ORDER BY npc_id")
        .bind(id)
        .fetch_all(pool)
        .await?)
}

/// The NPCs a token holds, with their names, and whether each may be in game
/// now: nobody while the global switch is off, nor one barred by moderation; and
/// the planet each lives on, if set.
pub async fn roster(pool: &PgPool, t: &Token) -> Result<Vec<(Uuid, String, bool, Option<String>)>> {
    Ok(sqlx::query_as(
        "SELECT n.id, n.display_name,
                COALESCE((SELECT npcs_enabled FROM settings LIMIT 1), FALSE)
                AND NOT COALESCE(m.quarantined, FALSE) AND NOT COALESCE(m.banned, FALSE),
                n.planet
         FROM gateway_token_npcs g JOIN npcs n ON n.id = g.npc_id
         LEFT JOIN npc_moderation m ON m.npc_id = n.id
         WHERE g.token_id = $1
         ORDER BY n.id",
    )
    .bind(t.id)
    .fetch_all(pool)
    .await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn npc(pool: &PgPool, name: &str) -> Uuid {
        let id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO npcs (id, login, password_enc, first_name, last_name, display_name)
             VALUES ($1, $2, '\\x00', 'a', 'b', $2)",
        )
        .bind(id)
        .bind(name)
        .execute(pool)
        .await
        .unwrap();
        id
    }

    async fn give(pool: &PgPool, t: Uuid, npc: Uuid) -> Result<()> {
        let mut tx = pool.begin().await?;
        take(&mut tx, t, npc).await?;
        tx.commit().await?;
        Ok(())
    }

    #[tokio::test]
    async fn a_token_holds_its_npcs_up_to_its_limit() {
        let Some(pool) = crate::db::testdb::fresh().await else { return };
        let (a, b, c) = (npc(&pool, "a").await, npc(&pool, "b").await, npc(&pool, "c").await);
        let (t, key) = create(&pool, "farm", 2, true, &Default::default(), "adm").await.unwrap();
        assert!(create(&pool, "x", 0, true, &Default::default(), "adm").await.is_err());
        give(&pool, t.id, a).await.unwrap();
        give(&pool, t.id, b).await.unwrap();
        assert!(give(&pool, t.id, c).await.is_err(), "over the limit");
        assert!(update(&pool, t.id, Some(1), None, None, Rates::default()).await.is_err(), "below what it holds");
        assert!(plays(&pool, &key, a).await.unwrap() && !plays(&pool, &key, c).await.unwrap());
        assert_eq!(owner(&pool, a).await.unwrap(), Some(t.id));

        crate::db::moderation::set_quarantined(&pool, b, true).await.unwrap();
        let off = roster(&pool, &t).await.unwrap();
        assert_eq!(off.len(), 2);
        assert!(off.iter().all(|(_, _, may, _)| !may), "global switch off: listed, none may play");
        crate::db::settings::set_enabled(&pool, true, None).await.unwrap();
        sqlx::query("UPDATE npcs SET planet = 'tarsis_3' WHERE id = $1").bind(a).execute(&pool).await.unwrap();
        let listed = roster(&pool, &t).await.unwrap();
        let planet = |id| listed.iter().find(|n| n.0 == id).unwrap().3.as_deref();
        assert_eq!((planet(a), planet(b)), (Some("tarsis_3"), None));
        let may: Vec<(Uuid, bool)> = listed.iter().map(|(i, _, m, _)| (*i, *m)).collect();
        assert!(may.contains(&(a, true)) && may.contains(&(b, false)), "the quarantined one stays out");

        // Handed over to another client.
        let (u, other) = create(&pool, "other", 5, false, &Default::default(), "adm").await.unwrap();
        give(&pool, u.id, a).await.unwrap();
        assert!(plays(&pool, &other, a).await.unwrap() && !plays(&pool, &key, a).await.unwrap());
        assert_eq!(npcs(&pool, t.id).await.unwrap(), [b]);

        let new = rotate(&pool, t.id).await.unwrap();
        assert!(by_key(&pool, &key).await.unwrap().is_none() && !plays(&pool, &key, b).await.unwrap());
        assert!(by_key(&pool, &new).await.unwrap().is_some_and(|x| x.vehicles && x.max_npcs == 2));
        update(&pool, t.id, Some(1), Some(false), None, Rates::default()).await.unwrap();
        // Rates: set, left alone by a patch that does not name them, and back to the default.
        let r = update(
            &pool,
            t.id,
            None,
            None,
            None,
            Rates { writes_per_hour: Some(Some(50)), say_per_minute: Some(Some(20)) },
        )
        .await
        .unwrap();
        assert_eq!((r.writes_per_hour, r.say_per_minute), (Some(50), Some(20)));
        let r = update(&pool, t.id, None, Some(true), None, Rates::default()).await.unwrap();
        assert_eq!((r.writes_per_hour, r.say_per_minute), (Some(50), Some(20)), "not named: kept");
        let r = update(&pool, t.id, None, None, None, Rates { writes_per_hour: Some(None), say_per_minute: None })
            .await
            .unwrap();
        assert_eq!((r.writes_per_hour, r.say_per_minute), (None, Some(20)), "null: the default again");
        delete(&pool, t.id).await.unwrap();
    }

    #[tokio::test]
    async fn the_cluster_token_is_set_by_the_service_and_is_a_token_like_another() {
        let Some(pool) = crate::db::testdb::fresh().await else { return };
        assert!(ensure_provisioned(&pool, "npcgw_short").await.is_err());
        let key = format!("{PREFIX}{}", "k".repeat(40));
        let h = ensure_provisioned(&pool, &key).await.unwrap();
        assert_eq!((h.label.as_str(), h.provisioned), ("cluster", true));
        assert_eq!(h.services.0, crate::gateway::services::all());
        // It holds the project's NPCs: more than a player's token ever may.
        assert_eq!(h.max_npcs, CLUSTER_MAX_NPCS);
        let set = |id, max| update(&pool, id, Some(max), None, None, Rates::default());
        assert!(set(h.id, CLUSTER_MAX_NPCS + 1).await.is_err());
        assert_eq!(set(h.id, MAX_NPCS + 1).await.unwrap().max_npcs, MAX_NPCS + 1);
        let (player, _) = create(&pool, "player", 2, false, &Default::default(), "adm").await.unwrap();
        assert!(set(player.id, MAX_NPCS + 1).await.is_err());
        assert!(create(&pool, "player 2", MAX_NPCS + 1, false, &Default::default(), "adm").await.is_err());
        assert_eq!(ensure_provisioned(&pool, &key).await.unwrap().id, h.id, "idempotent");
        let a = npc(&pool, "a").await;
        assert!(!plays(&pool, &key, a).await.unwrap(), "only what its client declared");
        give(&pool, h.id, a).await.unwrap();
        assert!(plays(&pool, &key, a).await.unwrap());
    }

    #[tokio::test]
    async fn simultaneous_declarations_cannot_pass_the_limit() {
        let Some(pool) = crate::db::testdb::fresh().await else { return };
        let (t, _) = create(&pool, "farm", 3, false, &Default::default(), "adm").await.unwrap();
        let mut tasks = Vec::new();
        for i in 0..10 {
            let id = npc(&pool, &format!("n{i}")).await;
            let pool = pool.clone();
            tasks.push(tokio::spawn(async move { give(&pool, t.id, id).await.is_ok() }));
        }
        let mut ok = 0;
        for t in tasks {
            ok += usize::from(t.await.unwrap());
        }
        assert_eq!((ok, npcs(&pool, t.id).await.unwrap().len()), (3, 3));
    }
}
