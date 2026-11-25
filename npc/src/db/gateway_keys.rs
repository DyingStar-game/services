//! `gateway_keys`: which NPCs are played by a remote client, and their keys.

use std::collections::HashSet;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rand::{RngCore, rngs::OsRng};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use uuid::Uuid;

use crate::error::Result;

const PREFIX: &str = "npcgw_";

fn hash(key: &str) -> Vec<u8> {
    Sha256::digest(key.as_bytes()).to_vec()
}

/// Issue an NPC's key, replacing any previous one. It cannot be read back.
pub async fn issue(pool: &PgPool, npc: Uuid, by: &str, vehicles: bool) -> Result<String> {
    let mut raw = [0u8; 32];
    OsRng.fill_bytes(&mut raw);
    let key = format!("{PREFIX}{}", URL_SAFE_NO_PAD.encode(raw));
    sqlx::query(
        "INSERT INTO gateway_keys (npc_id, key_hash, created_by, vehicles) VALUES ($1, $2, $3, $4)
         ON CONFLICT (npc_id) DO UPDATE SET key_hash = $2, created_by = $3, vehicles = $4, created_at = now()",
    )
    .bind(npc)
    .bind(hash(&key))
    .bind(by)
    .bind(vehicles)
    .execute(pool)
    .await?;
    Ok(key)
}

/// Back to the service: `false` when the NPC had no key.
pub async fn revoke(pool: &PgPool, npc: Uuid) -> Result<bool> {
    let r = sqlx::query("DELETE FROM gateway_keys WHERE npc_id = $1").bind(npc).execute(pool).await?;
    Ok(r.rows_affected() > 0)
}

pub async fn npc_of(pool: &PgPool, key: &str) -> Result<Option<Uuid>> {
    Ok(lookup(pool, key).await?.map(|(id, _)| id))
}

/// The NPC a key opens, and whether it is granted vehicles.
pub async fn lookup(pool: &PgPool, key: &str) -> Result<Option<(Uuid, bool)>> {
    if !key.starts_with(PREFIX) {
        return Ok(None);
    }
    Ok(sqlx::query_as("SELECT npc_id, vehicles FROM gateway_keys WHERE key_hash = $1")
        .bind(hash(key))
        .fetch_optional(pool)
        .await?)
}

/// NPCs the service does not run itself.
pub async fn remote_npcs(pool: &PgPool) -> Result<HashSet<Uuid>> {
    let ids: Vec<Uuid> = sqlx::query_scalar("SELECT npc_id FROM gateway_keys").fetch_all(pool).await?;
    Ok(ids.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_key_opens_its_npc_until_replaced_or_revoked() {
        let Some(pool) = crate::db::testdb::fresh().await else { return };
        let id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO npcs (id, login, password_enc, first_name, last_name, display_name)
             VALUES ($1, 'l', '\\x00', 'a', 'b', 'a b')",
        )
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
        let k1 = issue(&pool, id, "adm", true).await.unwrap();
        assert_eq!(npc_of(&pool, &k1).await.unwrap(), Some(id));
        let k2 = issue(&pool, id, "adm", false).await.unwrap();
        assert_eq!(npc_of(&pool, &k1).await.unwrap(), None, "replaced");
        assert_eq!(lookup(&pool, &k2).await.unwrap(), Some((id, false)), "and its grant");
        assert_eq!(npc_of(&pool, "npcgw_x").await.unwrap(), None);
        assert!(remote_npcs(&pool).await.unwrap().contains(&id));
        assert!(revoke(&pool, id).await.unwrap() && !revoke(&pool, id).await.unwrap());
        assert_eq!(npc_of(&pool, &k2).await.unwrap(), None);
    }
}
