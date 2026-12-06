//! The sentences players said that no dialogue of an NPC took, kept for its owner: to see
//! what players really type, and to add it to a dialogue as a keyword (`GET
//! /api/npcs/{id}/unheard`). Not who said it, only what: a week, a hundred lines an NPC.

use std::sync::Arc;

use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use super::store::Store;
use crate::{dialogue::normalize, error::Result};

/// How long a sentence is kept, and how many per NPC.
const KEEP_DAYS: i64 = 7;
const KEEP_LINES: i64 = 100;
const MAX_CHARS: usize = 200;

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    /// The sentence as first said; `key` is it without case, accents or punctuation.
    pub text: String,
    pub key: String,
    pub times: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub last_at: OffsetDateTime,
}

impl Store {
    /// Keep a sentence no dialogue took (its count goes up when it is said again).
    pub async fn note_unheard(&self, npc: Uuid, text: &str) -> Result<()> {
        let text: String = text.trim().chars().take(MAX_CHARS).collect();
        let key = normalize(&text);
        if key.is_empty() {
            return Ok(());
        }
        let (id, now) = (npc.to_string(), OffsetDateTime::now_utc());
        let at = now.format(&time::format_description::well_known::Rfc3339).unwrap_or_default();
        let old = (now - Duration::days(KEEP_DAYS))
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap_or_default();
        let pool = self.pool();
        for (sql, binds) in [
            (
                "INSERT INTO unheard (npc_id, key, text, times, last_at) VALUES ($1, $2, $3, 1, $4)
                 ON CONFLICT (npc_id, key) DO UPDATE SET times = unheard.times + 1, last_at = $4",
                vec![id.clone(), key, text, at],
            ),
            ("DELETE FROM unheard WHERE npc_id = $1 AND last_at < $2", vec![id.clone(), old]),
        ] {
            let mut q = sqlx::query(sql);
            for b in binds {
                q = q.bind(b);
            }
            q.execute(pool).await.map_err(super::store::db_err)?;
        }
        sqlx::query(
            "DELETE FROM unheard WHERE npc_id = $1 AND key NOT IN
               (SELECT key FROM unheard WHERE npc_id = $1 ORDER BY last_at DESC LIMIT $2)",
        )
        .bind(id)
        .bind(KEEP_LINES)
        .execute(pool)
        .await
        .map_err(super::store::db_err)?;
        Ok(())
    }

    /// What the NPC did not understand, the most said first.
    pub async fn unheard(&self, npc: Uuid) -> Result<Vec<Line>> {
        let rows = sqlx::query_as::<_, (String, String, i64, String)>(
            "SELECT text, key, times, last_at FROM unheard WHERE npc_id = $1 ORDER BY times DESC, last_at DESC",
        )
        .bind(npc.to_string())
        .fetch_all(self.pool())
        .await
        .map_err(super::store::db_err)?;
        Ok(rows
            .into_iter()
            .map(|(text, key, times, at)| Line {
                text,
                key,
                times,
                last_at: OffsetDateTime::parse(&at, &time::format_description::well_known::Rfc3339)
                    .unwrap_or(OffsetDateTime::UNIX_EPOCH),
            })
            .collect())
    }

    /// Forget one sentence (by its key), or all of the NPC's; how many went.
    pub async fn forget_unheard(&self, npc: Uuid, key: Option<&str>) -> Result<u64> {
        let q = match key {
            None => sqlx::query("DELETE FROM unheard WHERE npc_id = $1").bind(npc.to_string()),
            Some(k) => sqlx::query("DELETE FROM unheard WHERE npc_id = $1 AND key = $2")
                .bind(npc.to_string())
                .bind(k.to_string()),
        };
        Ok(q.execute(self.pool()).await.map_err(super::store::db_err)?.rows_affected())
    }
}

/// The client's store as the dialogues' place to keep what they did not understand.
pub struct Keep(pub Arc<Store>);

impl crate::dialogue::Unheard for Keep {
    fn note(&self, npc: Uuid, text: &str) {
        let (store, text) = (Arc::clone(&self.0), text.to_string());
        // Outside the conversation: a slow disk never makes an NPC late to answer.
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            rt.spawn(async move {
                if let Err(e) = store.note_unheard(npc, &text).await {
                    tracing::debug!(error = %e, "an unheard sentence was not kept");
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn what_no_dialogue_took_is_counted_and_forgotten() {
        let (store, npc) = (Store::in_memory().await.unwrap(), Uuid::new_v4());
        store.note_unheard(npc, "Tu vends des épées ?").await.unwrap();
        store.note_unheard(npc, "tu vends des EPEES").await.unwrap();
        store.note_unheard(npc, "il fait beau").await.unwrap();
        store.note_unheard(npc, "  ?! ").await.unwrap();
        let lines = store.unheard(npc).await.unwrap();
        assert_eq!(lines.len(), 2, "the same sentence once, nothing for punctuation");
        assert_eq!((lines[0].text.as_str(), lines[0].times), ("Tu vends des épées ?", 2));
        assert_eq!(lines[0].key, "tu vends des epees");
        assert_eq!(store.forget_unheard(npc, Some("il fait beau")).await.unwrap(), 1);
        assert_eq!(store.forget_unheard(npc, None).await.unwrap(), 1);
        assert!(store.unheard(npc).await.unwrap().is_empty());
        assert!(store.unheard(Uuid::new_v4()).await.unwrap().is_empty(), "another NPC's");
    }

    #[tokio::test]
    async fn a_hundred_lines_at_most_per_npc() {
        let (store, npc) = (Store::in_memory().await.unwrap(), Uuid::new_v4());
        for n in 0..(KEEP_LINES + 5) {
            store.note_unheard(npc, &format!("phrase numero {n}")).await.unwrap();
        }
        assert_eq!(store.unheard(npc).await.unwrap().len(), KEEP_LINES as usize);
    }
}
