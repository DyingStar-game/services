//! `npc_memories` : mémoire longue du harnais LLM (voir `llm::memory`).

use async_trait::async_trait;
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::llm::{
    LlmError,
    memory::{KEEP_PER_NPC, Memory, MemoryNote, MemoryStore},
};

/// Un souvenir tel que le montre l'API admin (modération : ce sont des notes
/// écrites par le modèle à partir de ce que disent les joueurs).
#[derive(Debug, Clone, serde::Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct MemoryRow {
    pub id: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub subject_uuid: Option<String>,
    pub subject_name: Option<String>,
    pub note: String,
    pub importance: i16,
}

/// Les souvenirs d'un PNJ, les plus importants puis les plus récents d'abord.
pub async fn list(pool: &PgPool, npc: Uuid, limit: i64) -> crate::error::Result<(Vec<MemoryRow>, i64)> {
    let items = sqlx::query_as(
        "SELECT id, created_at, subject_uuid, subject_name, note, importance FROM npc_memories
         WHERE npc_id = $1 ORDER BY importance DESC, created_at DESC LIMIT $2",
    )
    .bind(npc)
    .bind(limit.clamp(1, 500))
    .fetch_all(pool)
    .await?;
    let total = sqlx::query_scalar("SELECT count(*) FROM npc_memories WHERE npc_id = $1")
        .bind(npc)
        .fetch_one(pool)
        .await?;
    Ok((items, total))
}

/// Supprime un souvenir de ce PNJ ; `false` s'il n'existe pas (ou est à un autre).
pub async fn delete(pool: &PgPool, npc: Uuid, id: i64) -> crate::error::Result<bool> {
    let r = sqlx::query("DELETE FROM npc_memories WHERE npc_id = $1 AND id = $2")
        .bind(npc)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(r.rows_affected() > 0)
}

/// Efface toute la mémoire d'un PNJ ; renvoie le nombre de notes supprimées.
pub async fn clear(pool: &PgPool, npc: Uuid) -> crate::error::Result<u64> {
    Ok(sqlx::query("DELETE FROM npc_memories WHERE npc_id = $1").bind(npc).execute(pool).await?.rows_affected())
}

pub struct PgMemoryStore {
    pool: PgPool,
}

impl PgMemoryStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn store_err(e: sqlx::Error) -> LlmError {
    LlmError::Store(e.to_string())
}

#[async_trait]
impl MemoryStore for PgMemoryStore {
    async fn recall(&self, npc: Uuid, subject: Option<&str>, limit: usize) -> Result<Vec<Memory>, LlmError> {
        let rows: Vec<(OffsetDateTime, Option<String>, String, i16)> = sqlx::query_as(
            "SELECT created_at, subject_name, note, importance FROM npc_memories
             WHERE npc_id = $1 AND (subject_uuid IS NULL OR subject_uuid = $2)
             ORDER BY importance DESC, created_at DESC
             LIMIT $3",
        )
        .bind(npc)
        .bind(subject)
        .bind(limit as i64)
        .fetch_all(&self.pool)
        .await
        .map_err(store_err)?;
        Ok(rows
            .into_iter()
            .map(|(at, subject_name, note, importance)| Memory {
                at,
                subject_name,
                note,
                importance: importance.clamp(1, 5) as u8,
            })
            .collect())
    }

    async fn remember(
        &self,
        npc: Uuid,
        subject: Option<(&str, Option<&str>)>,
        note: &MemoryNote,
    ) -> Result<(), LlmError> {
        let mut tx = self.pool.begin().await.map_err(store_err)?;
        sqlx::query(
            "INSERT INTO npc_memories (npc_id, subject_uuid, subject_name, note, importance)
             VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(npc)
        .bind(subject.map(|(u, _)| u))
        .bind(subject.and_then(|(_, n)| n))
        .bind(&note.text)
        .bind(i16::from(note.importance))
        .execute(&mut *tx)
        .await
        .map_err(store_err)?;
        // Plafond par PNJ : on oublie d'abord le moins important, puis le plus ancien.
        sqlx::query(
            "DELETE FROM npc_memories WHERE id IN (
                 SELECT id FROM npc_memories WHERE npc_id = $1
                 ORDER BY importance DESC, created_at DESC OFFSET $2)",
        )
        .bind(npc)
        .bind(KEEP_PER_NPC)
        .execute(&mut *tx)
        .await
        .map_err(store_err)?;
        tx.commit().await.map_err(store_err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{npcs, testdb};

    fn note(text: &str, importance: u8) -> MemoryNote {
        MemoryNote { text: text.into(), importance }
    }

    async fn npc(pool: &PgPool) -> Uuid {
        let id = Uuid::new_v4();
        npcs::insert(
            pool,
            &npcs::NewNpc {
                id,
                login: format!("npc-{}", &id.simple().to_string()[..8]),
                password_enc: vec![0; 40],
                first_name: "T".into(),
                last_name: "T".into(),
                display_name: format!("T {id}"),
                enabled: false,
                role: "custom".into(),
                role_locked: true,
                village_code: None,
                schedule_pattern: None,
                action_profile: vec![],
                created_by: None,
            },
        )
        .await
        .unwrap();
        id
    }

    #[tokio::test]
    async fn recalls_by_subject_importance_then_recency_and_survives_a_reconnect() {
        let Some(pool) = testdb::fresh().await else { return };
        let store = PgMemoryStore::new(pool.clone());
        let id = npc(&pool).await;
        store.remember(id, Some(("alice", Some("Alice"))), &note("cherche un véhicule", 3)).await.unwrap();
        store.remember(id, Some(("alice", Some("Alice"))), &note("aime le café", 1)).await.unwrap();
        store.remember(id, Some(("bob", None)), &note("note de Bob", 5)).await.unwrap();
        store.remember(id, None, &note("le puits est à l'est", 4)).await.unwrap();

        let got = store.recall(id, Some("alice"), 6).await.unwrap();
        let notes: Vec<_> = got.iter().map(|m| m.note.as_str()).collect();
        assert_eq!(notes, ["le puits est à l'est", "cherche un véhicule", "aime le café"], "pas les notes de Bob");
        assert_eq!(store.recall(id, Some("alice"), 1).await.unwrap().len(), 1);
        // Un autre PNJ ne voit rien.
        let other = npc(&pool).await;
        assert!(store.recall(other, Some("alice"), 6).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn keeps_only_the_most_important_and_recent_notes() {
        let Some(pool) = testdb::fresh().await else { return };
        let store = PgMemoryStore::new(pool.clone());
        let id = npc(&pool).await;
        store.remember(id, None, &note("capital", 5)).await.unwrap();
        for i in 0..(KEEP_PER_NPC + 20) {
            store.remember(id, None, &note(&format!("anecdote {i}"), 1)).await.unwrap();
        }
        let n: i64 = sqlx::query_scalar("SELECT count(*) FROM npc_memories WHERE npc_id = $1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(n, KEEP_PER_NPC);
        assert_eq!(store.recall(id, None, 1).await.unwrap()[0].note, "capital", "l'important n'est pas oublié");
    }

    #[tokio::test]
    async fn admin_can_list_delete_one_and_clear() {
        let Some(pool) = testdb::fresh().await else { return };
        let store = PgMemoryStore::new(pool.clone());
        let (a, b) = (npc(&pool).await, npc(&pool).await);
        store.remember(a, Some(("p", Some("Alice"))), &note("un", 1)).await.unwrap();
        store.remember(a, None, &note("deux", 5)).await.unwrap();
        store.remember(b, None, &note("autre PNJ", 3)).await.unwrap();

        let (items, total) = list(&pool, a, 10).await.unwrap();
        assert_eq!((total, items.iter().map(|m| m.note.as_str()).collect::<Vec<_>>()), (2, vec!["deux", "un"]));
        assert!(!delete(&pool, b, items[0].id).await.unwrap(), "pas celui d'un autre PNJ");
        assert!(delete(&pool, a, items[0].id).await.unwrap());
        assert!(!delete(&pool, a, items[0].id).await.unwrap(), "déjà supprimé");
        assert_eq!(clear(&pool, a).await.unwrap(), 1);
        assert_eq!(list(&pool, b, 10).await.unwrap().1, 1, "l'autre PNJ garde sa mémoire");
    }

    #[tokio::test]
    async fn memories_go_with_the_npc() {
        let Some(pool) = testdb::fresh().await else { return };
        let store = PgMemoryStore::new(pool.clone());
        let id = npc(&pool).await;
        store.remember(id, None, &note("x", 2)).await.unwrap();
        sqlx::query("DELETE FROM npcs WHERE id = $1").bind(id).execute(&pool).await.unwrap();
        let n: i64 = sqlx::query_scalar("SELECT count(*) FROM npc_memories").fetch_one(&pool).await.unwrap();
        assert_eq!(n, 0, "ON DELETE CASCADE");
    }
}
