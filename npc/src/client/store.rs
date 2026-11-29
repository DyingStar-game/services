//! What a client keeps of its NPCs, in one SQLite file on its own machine: their
//! notes (`NPC_CLIENT.md` §4.5) and the roles it gave them. Nothing of it goes
//! through the gateway; the game's moderation reads the notes only through the
//! control channel's queries.

use std::collections::HashSet;
use std::{path::Path, str::FromStr};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use sqlx::{
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions},
    Row, SqlitePool,
};
use time::OffsetDateTime;
use tokio::sync::Mutex;
use tracing::{info, warn};
use uuid::Uuid;

use crate::{
    error::{NpcError, Result},
    llm::{
        memory::{Memory, MemoryNote, MemoryStore, KEEP_PER_NPC, MAX_NOTE_CHARS},
        LlmError,
    },
};

pub const PAGE: usize = 50;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS memories (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    npc_id        TEXT    NOT NULL,
    at            TEXT    NOT NULL,
    subject       TEXT,
    subject_name  TEXT,
    note          TEXT    NOT NULL,
    importance    INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS memories_npc ON memories (npc_id, importance, at);
CREATE TABLE IF NOT EXISTS assignments (
    npc_id       TEXT PRIMARY KEY,
    role         TEXT NOT NULL,
    village      TEXT,
    slot         INTEGER,
    depot        TEXT,
    depot_scene  TEXT,
    assigned_at  TEXT NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS assignments_one_slot ON assignments (village, slot) WHERE slot IS NOT NULL;
CREATE TABLE IF NOT EXISTS needs (
    npc_id  TEXT PRIMARY KEY,
    needs   TEXT NOT NULL,
    at      TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS promises (
    npc_id   TEXT PRIMARY KEY,
    promises TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS content (
    kind     TEXT    NOT NULL,
    name     TEXT    NOT NULL,
    version  INTEGER NOT NULL,
    yaml     TEXT,
    note     TEXT,
    at       TEXT    NOT NULL,
    PRIMARY KEY (kind, name, version)
);
CREATE TABLE IF NOT EXISTS paused (
    npc_id  TEXT PRIMARY KEY
);
CREATE TABLE IF NOT EXISTS declared (
    npc_id      TEXT PRIMARY KEY,
    definition  TEXT NOT NULL
);
";

/// What an NPC is, as one client hands it to another (`npc-client export`):
/// its memory, its needs, its promises. Its role is not carried: the client
/// that takes it gives it one of its own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Package {
    pub format_version: u32,
    pub npc: Uuid,
    pub name: String,
    /// The gateway's transfer code, to claim it with.
    pub code: String,
    pub memories: Vec<Note>,
    pub needs: Option<std::collections::HashMap<String, f64>>,
    pub promises: Vec<crate::mind::promise::Promise>,
}

/// A note, as the moderation's queries show it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub id: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    pub subject: Option<String>,
    pub subject_name: Option<String>,
    pub note: String,
    pub importance: u8,
}

/// The role the client gave an NPC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assignment {
    /// `storekeeper` or `villager`.
    pub role: String,
    pub village: Option<String>,
    pub slot: Option<u8>,
    /// The warehouse a storekeeper works at.
    pub depot: Option<String>,
    pub depot_scene: Option<String>,
}

pub struct Store {
    pool: SqlitePool,
    /// One assignment at a time: the free slot found is the slot taken.
    assigning: Mutex<()>,
}

fn now() -> String {
    OffsetDateTime::now_utc().format(&time::format_description::well_known::Rfc3339).unwrap_or_default()
}

fn parse_at(s: &str) -> OffsetDateTime {
    OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339).unwrap_or(OffsetDateTime::UNIX_EPOCH)
}

fn db_err(e: sqlx::Error) -> NpcError {
    NpcError::Config(format!("client store: {e}"))
}

impl Store {
    /// Open (or create) the store at `path`.
    pub async fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)?;
        }
        let opts = SqliteConnectOptions::from_str(&format!("sqlite://{}", path.display()))
            .map_err(db_err)?
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal);
        let pool = SqlitePoolOptions::new().max_connections(4).connect_with(opts).await.map_err(db_err)?;
        sqlx::raw_sql(SCHEMA).execute(&pool).await.map_err(db_err)?;
        Ok(Self { pool, assigning: Mutex::new(()) })
    }

    /// An in-memory store (tests).
    pub async fn in_memory() -> Result<Self> {
        let opts = SqliteConnectOptions::from_str("sqlite::memory:").map_err(db_err)?;
        // One connection: each `:memory:` connection is a database of its own.
        let pool = SqlitePoolOptions::new().max_connections(1).connect_with(opts).await.map_err(db_err)?;
        sqlx::raw_sql(SCHEMA).execute(&pool).await.map_err(db_err)?;
        Ok(Self { pool, assigning: Mutex::new(()) })
    }

    /// Take in the notes of the former JSON files (`<npc>.memory.json` in
    /// `dir`), once: a file taken in is renamed `.imported`.
    pub async fn import_json(&self, dir: &Path) -> Result<()> {
        let Ok(entries) = std::fs::read_dir(dir) else { return Ok(()) };
        for e in entries.flatten() {
            let path = e.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
            let Some(npc) = name.strip_suffix(".memory.json").and_then(|n| Uuid::parse_str(n).ok()) else { continue };
            let notes: Vec<Note> =
                match std::fs::read(&path).map_err(NpcError::from).and_then(|b| Ok(serde_json::from_slice(&b)?)) {
                    Ok(n) => n,
                    Err(err) => {
                        warn!(file = %path.display(), error = %err, "cannot read an old memory file; left as is");
                        continue;
                    }
                };
            for n in &notes {
                self.insert(npc, n.at, n.subject.as_deref(), n.subject_name.as_deref(), &n.note, n.importance).await?;
            }
            std::fs::rename(&path, path.with_extension("imported"))?;
            info!(%npc, notes = notes.len(), "old memory file taken in");
        }
        Ok(())
    }

    async fn insert(
        &self,
        npc: Uuid,
        at: OffsetDateTime,
        subject: Option<&str>,
        subject_name: Option<&str>,
        note: &str,
        importance: u8,
    ) -> Result<()> {
        let at = at.format(&time::format_description::well_known::Rfc3339).unwrap_or_else(|_| now());
        sqlx::query(
            "INSERT INTO memories (npc_id, at, subject, subject_name, note, importance) VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(npc.to_string())
        .bind(at)
        .bind(subject)
        .bind(subject_name)
        .bind(note.chars().take(MAX_NOTE_CHARS).collect::<String>())
        .bind(i64::from(importance))
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        // The least important, then oldest, go first.
        sqlx::query(
            "DELETE FROM memories WHERE id IN (
                 SELECT id FROM memories WHERE npc_id = ?
                 ORDER BY importance DESC, at DESC, id DESC LIMIT -1 OFFSET ?)",
        )
        .bind(npc.to_string())
        .bind(KEEP_PER_NPC)
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    fn note(r: &sqlx::sqlite::SqliteRow) -> Note {
        Note {
            id: r.get("id"),
            at: parse_at(r.get::<&str, _>("at")),
            subject: r.get("subject"),
            subject_name: r.get("subject_name"),
            note: r.get("note"),
            importance: r.get::<i64, _>("importance").clamp(0, 255) as u8,
        }
    }

    /// One page of an NPC's notes, newest first, and the next page if any.
    /// `filter`: a word of the note, or the subject's id.
    pub async fn list(
        &self,
        npc: Uuid,
        filter: Option<&str>,
        page: Option<&str>,
    ) -> Result<(Vec<Note>, Option<String>)> {
        let start: i64 = page.and_then(|p| p.parse().ok()).unwrap_or(0).max(0);
        let like = filter.map(|f| format!("%{}%", f.to_lowercase()));
        let rows = sqlx::query(
            "SELECT * FROM memories WHERE npc_id = ?
               AND (? IS NULL OR lower(note) LIKE ? OR lower(subject) = lower(?))
             ORDER BY at DESC, id DESC LIMIT ? OFFSET ?",
        )
        .bind(npc.to_string())
        .bind(filter)
        .bind(like)
        .bind(filter)
        .bind(PAGE as i64 + 1)
        .bind(start)
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        let more = rows.len() > PAGE;
        let items = rows.iter().take(PAGE).map(Self::note).collect();
        Ok((items, more.then(|| (start + PAGE as i64).to_string())))
    }

    pub async fn get(&self, npc: Uuid, id: &str) -> Result<Option<Note>> {
        let Ok(id) = id.parse::<i64>() else { return Ok(None) };
        let row = sqlx::query("SELECT * FROM memories WHERE npc_id = ? AND id = ?")
            .bind(npc.to_string())
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(row.as_ref().map(Self::note))
    }

    /// Forget one note, or all of the NPC's; how many went.
    pub async fn forget(&self, npc: Uuid, id: Option<&str>) -> Result<u64> {
        let q = match id {
            None => sqlx::query("DELETE FROM memories WHERE npc_id = ?").bind(npc.to_string()),
            Some(id) => {
                let Ok(id) = id.parse::<i64>() else { return Ok(0) };
                sqlx::query("DELETE FROM memories WHERE npc_id = ? AND id = ?").bind(npc.to_string()).bind(id)
            }
        };
        Ok(q.execute(&self.pool).await.map_err(db_err)?.rows_affected())
    }

    pub async fn assignment(&self, npc: Uuid) -> Result<Option<Assignment>> {
        let row = sqlx::query("SELECT * FROM assignments WHERE npc_id = ?")
            .bind(npc.to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(row.map(|r| Assignment {
            role: r.get("role"),
            village: r.get("village"),
            slot: r.get::<Option<i64>, _>("slot").map(|s| s.clamp(0, 255) as u8),
            depot: r.get("depot"),
            depot_scene: r.get("depot_scene"),
        }))
    }

    /// Give the NPC a storekeeper slot of `village` (the lowest free one of
    /// `1..=slots`), else make it a villager there. The answer is kept.
    pub async fn assign(
        &self,
        npc: Uuid,
        village: Option<&str>,
        slots: u8,
        depot: Option<(&str, Option<&str>)>,
    ) -> Result<Assignment> {
        let _one = self.assigning.lock().await;
        if let Some(a) = self.assignment(npc).await? {
            return Ok(a);
        }
        let free = match (village, depot) {
            (Some(v), Some(_)) => {
                let taken: Vec<i64> =
                    sqlx::query_scalar("SELECT slot FROM assignments WHERE village = ? AND slot IS NOT NULL")
                        .bind(v)
                        .fetch_all(&self.pool)
                        .await
                        .map_err(db_err)?;
                (1..=slots).find(|s| !taken.contains(&i64::from(*s)))
            }
            _ => None,
        };
        let a = match (free, depot) {
            (Some(slot), Some((d, scene))) => Assignment {
                role: "storekeeper".into(),
                village: village.map(str::to_string),
                slot: Some(slot),
                depot: Some(d.to_string()),
                depot_scene: scene.map(str::to_string),
            },
            _ => Assignment {
                role: "villager".into(),
                village: village.map(str::to_string),
                slot: None,
                depot: None,
                depot_scene: None,
            },
        };
        sqlx::query(
            "INSERT INTO assignments (npc_id, role, village, slot, depot, depot_scene, assigned_at)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(npc.to_string())
        .bind(&a.role)
        .bind(&a.village)
        .bind(a.slot.map(i64::from))
        .bind(&a.depot)
        .bind(&a.depot_scene)
        .bind(now())
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(a)
    }
}

/// One saved version of a behaviour (`client::content`). `yaml: None`: deleted
/// at this version.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Version {
    pub name: String,
    pub version: i64,
    pub yaml: Option<String>,
    pub note: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
}

/// Versions kept of each behaviour; older ones go.
pub const KEPT_VERSIONS: i64 = 50;

impl Store {
    /// The latest version of every behaviour of `kind`, deleted ones included.
    pub async fn latest(&self, kind: &str) -> Result<Vec<Version>> {
        let rows = sqlx::query(
            "SELECT c.* FROM content c
             JOIN (SELECT name, MAX(version) v FROM content WHERE kind = ? GROUP BY name) m
               ON m.name = c.name AND m.v = c.version
             WHERE c.kind = ? ORDER BY c.name",
        )
        .bind(kind)
        .bind(kind)
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(version_of).collect())
    }

    /// One version, or the latest.
    pub async fn version(&self, kind: &str, name: &str, version: Option<i64>) -> Result<Option<Version>> {
        let row = sqlx::query(
            "SELECT * FROM content WHERE kind = ? AND name = ? AND (? IS NULL OR version = ?)
             ORDER BY version DESC LIMIT 1",
        )
        .bind(kind)
        .bind(name)
        .bind(version)
        .bind(version)
        .fetch_optional(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(row.as_ref().map(version_of))
    }

    /// Its versions, newest first, without their text (`yaml`: `Some("")` for a
    /// version, `None` for a deletion).
    pub async fn history(&self, kind: &str, name: &str) -> Result<Vec<Version>> {
        let rows = sqlx::query(
            "SELECT name, version, CASE WHEN yaml IS NULL THEN NULL ELSE '' END AS yaml, note, at
             FROM content WHERE kind = ? AND name = ? ORDER BY version DESC",
        )
        .bind(kind)
        .bind(name)
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().map(version_of).collect())
    }

    /// A new version (`yaml: None` deletes it); the caller checked it. Returns its number.
    pub async fn save_version(&self, kind: &str, name: &str, yaml: Option<&str>, note: Option<&str>) -> Result<i64> {
        let mut tx = self.pool.begin().await.map_err(db_err)?;
        let next: i64 =
            sqlx::query_scalar("SELECT COALESCE(MAX(version), 0) + 1 FROM content WHERE kind = ? AND name = ?")
                .bind(kind)
                .bind(name)
                .fetch_one(&mut *tx)
                .await
                .map_err(db_err)?;
        sqlx::query("INSERT INTO content (kind, name, version, yaml, note, at) VALUES (?, ?, ?, ?, ?, ?)")
            .bind(kind)
            .bind(name)
            .bind(next)
            .bind(yaml)
            .bind(note)
            .bind(now())
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        sqlx::query("DELETE FROM content WHERE kind = ? AND name = ? AND version <= ?")
            .bind(kind)
            .bind(name)
            .bind(next - KEPT_VERSIONS)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        Ok(next)
    }

    /// The NPCs this client declared for its definitions: `(npc, definition)`.
    pub async fn declared(&self) -> Result<Vec<(Uuid, String)>> {
        let rows: Vec<(String, String)> =
            sqlx::query_as("SELECT npc_id, definition FROM declared").fetch_all(&self.pool).await.map_err(db_err)?;
        Ok(rows.into_iter().filter_map(|(n, d)| Some((n.parse().ok()?, d))).collect())
    }

    pub async fn declare(&self, npc: Uuid, definition: &str) -> Result<()> {
        sqlx::query("INSERT INTO declared (npc_id, definition) VALUES (?, ?) ON CONFLICT (npc_id) DO UPDATE SET definition = excluded.definition")
            .bind(npc.to_string())
            .bind(definition)
            .execute(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    /// Everything kept of an NPC, for another client.
    pub async fn package(&self, npc: Uuid, name: &str, code: &str) -> Result<Package> {
        let rows = sqlx::query("SELECT * FROM memories WHERE npc_id = ? ORDER BY id")
            .bind(npc.to_string())
            .fetch_all(&self.pool)
            .await
            .map_err(db_err)?;
        let memories = rows.iter().map(Self::note).collect();
        Ok(Package {
            format_version: 1,
            npc,
            name: name.to_string(),
            code: code.to_string(),
            memories,
            needs: self.needs(npc).await?,
            promises: self.promises(npc).await?,
        })
    }

    /// Take in what another client kept of an NPC (its memory, needs, promises).
    pub async fn unpack(&self, p: &Package) -> Result<()> {
        for m in &p.memories {
            sqlx::query(
                "INSERT INTO memories (npc_id, at, subject, subject_name, note, importance) VALUES (?, ?, ?, ?, ?, ?)",
            )
            .bind(p.npc.to_string())
            .bind(m.at.format(&time::format_description::well_known::Rfc3339).unwrap_or_default())
            .bind(&m.subject)
            .bind(&m.subject_name)
            .bind(&m.note)
            .bind(i64::from(m.importance))
            .execute(&self.pool)
            .await
            .map_err(db_err)?;
        }
        if let Some(n) = &p.needs {
            self.save_needs(p.npc, n).await?;
        }
        self.save_promises(p.npc, &p.promises).await
    }

    /// The NPCs its owner keeps out of game for now.
    pub async fn paused(&self) -> Result<HashSet<Uuid>> {
        let rows: Vec<String> =
            sqlx::query_scalar("SELECT npc_id FROM paused").fetch_all(&self.pool).await.map_err(db_err)?;
        Ok(rows.iter().filter_map(|r| r.parse().ok()).collect())
    }

    pub async fn set_paused(&self, npc: Uuid, paused: bool) -> Result<()> {
        let q = if paused {
            "INSERT INTO paused (npc_id) VALUES (?) ON CONFLICT DO NOTHING"
        } else {
            "DELETE FROM paused WHERE npc_id = ?"
        };
        sqlx::query(q).bind(npc.to_string()).execute(&self.pool).await.map_err(db_err)?;
        Ok(())
    }

    /// Forget an NPC entirely: it is no longer this client's.
    pub async fn drop_npc(&self, npc: Uuid) -> Result<()> {
        for table in ["memories", "assignments", "needs", "promises", "declared", "paused"] {
            sqlx::query(&format!("DELETE FROM {table} WHERE npc_id = ?"))
                .bind(npc.to_string())
                .execute(&self.pool)
                .await
                .map_err(db_err)?;
        }
        Ok(())
    }

    /// An NPC's needs as last kept, by name.
    pub async fn needs(&self, npc: Uuid) -> Result<Option<std::collections::HashMap<String, f64>>> {
        let v: Option<String> = sqlx::query_scalar("SELECT needs FROM needs WHERE npc_id = ?")
            .bind(npc.to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(v.and_then(|t| serde_json::from_str(&t).ok()))
    }

    /// An NPC's promises as last kept (`mind::promise`).
    pub async fn promises(&self, npc: Uuid) -> Result<Vec<crate::mind::promise::Promise>> {
        let v: Option<String> = sqlx::query_scalar("SELECT promises FROM promises WHERE npc_id = ?")
            .bind(npc.to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(v.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default())
    }

    pub async fn save_promises(&self, npc: Uuid, promises: &[crate::mind::promise::Promise]) -> Result<()> {
        sqlx::query(
            "INSERT INTO promises (npc_id, promises) VALUES (?, ?)
             ON CONFLICT (npc_id) DO UPDATE SET promises = excluded.promises",
        )
        .bind(npc.to_string())
        .bind(serde_json::to_string(promises)?)
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    pub async fn save_needs(&self, npc: Uuid, needs: &std::collections::HashMap<String, f64>) -> Result<()> {
        sqlx::query(
            "INSERT INTO needs (npc_id, needs, at) VALUES (?, ?, ?)
             ON CONFLICT (npc_id) DO UPDATE SET needs = excluded.needs, at = excluded.at",
        )
        .bind(npc.to_string())
        .bind(serde_json::to_string(needs)?)
        .bind(now())
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }
}

fn version_of(r: &sqlx::sqlite::SqliteRow) -> Version {
    Version {
        name: r.get("name"),
        version: r.get("version"),
        yaml: r.get("yaml"),
        note: r.get("note"),
        at: parse_at(r.get::<&str, _>("at")),
    }
}

fn store_err(e: NpcError) -> LlmError {
    LlmError::Store(e.to_string())
}

#[async_trait]
impl MemoryStore for Store {
    async fn recall(
        &self,
        npc: Uuid,
        subject: Option<&str>,
        limit: usize,
    ) -> std::result::Result<Vec<Memory>, LlmError> {
        let rows = sqlx::query(
            "SELECT * FROM memories WHERE npc_id = ? AND (subject IS NULL OR subject = ?)
             ORDER BY importance DESC, at DESC LIMIT ?",
        )
        .bind(npc.to_string())
        .bind(subject)
        .bind(limit as i64)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| store_err(db_err(e)))?;
        Ok(rows
            .iter()
            .map(Self::note)
            .map(|n| Memory { at: n.at, subject_name: n.subject_name, note: n.note, importance: n.importance })
            .collect())
    }

    async fn remember(
        &self,
        npc: Uuid,
        subject: Option<(&str, Option<&str>)>,
        note: &MemoryNote,
    ) -> std::result::Result<(), LlmError> {
        let (s, name) = subject.map_or((None, None), |(s, n)| (Some(s), n));
        self.insert(npc, OffsetDateTime::now_utc(), s, name, &note.text, note.importance).await.map_err(store_err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn each_npc_has_its_own_notes_which_can_be_listed_and_forgotten() {
        let m = Store::in_memory().await.unwrap();
        let (npc, other) = (Uuid::new_v4(), Uuid::new_v4());
        for (who, text) in [("alice", "aime le thé"), ("bob", "doit 5 crédits")] {
            m.remember(npc, Some((who, Some(who))), &MemoryNote { text: text.into(), importance: 2 }).await.unwrap();
        }
        m.remember(npc, None, &MemoryNote { text: "il pleut souvent".into(), importance: 1 }).await.unwrap();
        let alice = m.recall(npc, Some("alice"), 5).await.unwrap();
        assert_eq!(alice.len(), 2, "hers and the general one, not bob's");
        assert_eq!(alice[0].note, "aime le thé", "the most important first");
        assert!(m.recall(other, Some("alice"), 5).await.unwrap().is_empty(), "nor another NPC's");
        assert_eq!(m.list(npc, Some("bob"), None).await.unwrap().0.len(), 1);
        assert_eq!(m.list(npc, Some("CRÉDITS"), None).await.unwrap().0.len(), 1, "a word, any case");
        let id = m.list(npc, None, None).await.unwrap().0[0].id.to_string();
        assert!(m.get(npc, &id).await.unwrap().is_some() && m.get(other, &id).await.unwrap().is_none());
        assert_eq!(m.forget(npc, Some(&id)).await.unwrap(), 1);
        assert_eq!(m.forget(npc, None).await.unwrap(), 2);
    }

    #[tokio::test]
    async fn notes_are_kept_within_bounds_and_pages_follow_each_other() {
        let m = Store::in_memory().await.unwrap();
        let npc = Uuid::new_v4();
        for i in 0..(KEEP_PER_NPC + 5) {
            let importance = if i == 0 { 5 } else { 1 };
            m.remember(npc, None, &MemoryNote { text: format!("note {i}"), importance }).await.unwrap();
        }
        let mut all = Vec::new();
        let mut page = None;
        loop {
            let (items, next) = m.list(npc, None, page.as_deref()).await.unwrap();
            all.extend(items);
            match next {
                Some(p) => page = Some(p),
                None => break,
            }
        }
        assert_eq!(all.len(), KEEP_PER_NPC as usize);
        assert!(all.iter().any(|n| n.note == "note 0"), "the important one stays");
        let long = "x".repeat(MAX_NOTE_CHARS + 50);
        m.remember(npc, None, &MemoryNote { text: long, importance: 5 }).await.unwrap();
        assert_eq!(m.recall(npc, None, 1).await.unwrap()[0].note.chars().count(), MAX_NOTE_CHARS);
    }

    #[tokio::test]
    async fn storekeeper_slots_are_handed_out_once_then_villagers() {
        let m = Store::in_memory().await.unwrap();
        let depot = Some(("d1", Some("cargo_depot.tscn")));
        let mut slots = Vec::new();
        for _ in 0..3 {
            slots.push(m.assign(Uuid::new_v4(), Some("M0001"), 2, depot).await.unwrap());
        }
        assert_eq!(slots[0].slot, Some(1));
        assert_eq!(slots[1].slot, Some(2));
        assert_eq!(slots[2].role, "villager", "both slots taken");
        let elsewhere = m.assign(Uuid::new_v4(), Some("M0002"), 2, depot).await.unwrap();
        assert_eq!(elsewhere.slot, Some(1), "slots are per village");
        let lost = m.assign(Uuid::new_v4(), None, 2, None).await.unwrap();
        assert_eq!(lost.role, "villager");
        let npc = Uuid::new_v4();
        let first = m.assign(npc, Some("M0003"), 5, depot).await.unwrap();
        assert_eq!(m.assign(npc, Some("M0009"), 5, None).await.unwrap(), first, "kept");
        assert_eq!(m.assignment(npc).await.unwrap(), Some(first));
    }

    #[tokio::test]
    async fn promises_are_kept_by_npc() {
        let m = Store::in_memory().await.unwrap();
        let npc = Uuid::new_v4();
        assert!(m.promises(npc).await.unwrap().is_empty());
        let p = crate::mind::promise::Promise {
            goal: "rejoindre".into(),
            to: "alice".into(),
            to_name: None,
            place: None,
            strength: 0.8,
            until: 99,
        };
        m.save_promises(npc, std::slice::from_ref(&p)).await.unwrap();
        assert_eq!(m.promises(npc).await.unwrap(), [p]);
        m.save_promises(npc, &[]).await.unwrap();
        assert!(m.promises(npc).await.unwrap().is_empty(), "kept ones go");
    }

    #[tokio::test]
    async fn needs_are_kept_by_npc() {
        let m = Store::in_memory().await.unwrap();
        let npc = Uuid::new_v4();
        assert!(m.needs(npc).await.unwrap().is_none());
        let mut n = std::collections::HashMap::from([("faim".to_string(), 80.0)]);
        m.save_needs(npc, &n).await.unwrap();
        n.insert("faim".into(), 10.0);
        m.save_needs(npc, &n).await.unwrap();
        assert_eq!(m.needs(npc).await.unwrap(), Some(n));
    }

    #[tokio::test]
    async fn old_memory_files_are_taken_in_once() {
        let dir = std::env::temp_dir().join(format!("npc-store-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let npc = Uuid::new_v4();
        let old = vec![Note {
            id: 1,
            at: OffsetDateTime::now_utc(),
            subject: Some("alice".into()),
            subject_name: None,
            note: "aime le thé".into(),
            importance: 3,
        }];
        std::fs::write(dir.join(format!("{npc}.memory.json")), serde_json::to_vec(&old).unwrap()).unwrap();
        let m = Store::open(&dir.join("client.sqlite")).await.unwrap();
        m.import_json(&dir).await.unwrap();
        m.import_json(&dir).await.unwrap();
        assert_eq!(m.list(npc, None, None).await.unwrap().0.len(), 1, "once");
        assert!(dir.join(format!("{npc}.memory.imported")).exists());
        drop(m);
        let m = Store::open(&dir.join("client.sqlite")).await.unwrap();
        assert_eq!(m.recall(npc, Some("alice"), 5).await.unwrap().len(), 1, "kept across a restart");
    }

    #[tokio::test]
    async fn an_npc_goes_from_one_client_to_another_with_its_memory() {
        let (a, b) = (Store::in_memory().await.unwrap(), Store::in_memory().await.unwrap());
        let npc = Uuid::new_v4();
        a.remember(npc, None, &MemoryNote { text: "le puits nord s'est effondré".into(), importance: 3 })
            .await
            .unwrap();
        a.save_needs(npc, &[("faim".to_string(), 40.0)].into()).await.unwrap();
        a.declare(npc, "Gardes").await.unwrap();
        a.assign(npc, Some("M0012"), 5, None).await.unwrap();
        let p = a.package(npc, "Zoé Vernier", "npcxfer_x").await.unwrap();
        assert_eq!((p.memories.len(), p.code.as_str()), (1, "npcxfer_x"));
        let p: Package = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        b.unpack(&p).await.unwrap();
        assert_eq!(b.list(npc, None, None).await.unwrap().0[0].note, "le puits nord s'est effondré");
        assert_eq!(b.needs(npc).await.unwrap().unwrap()["faim"], 40.0);
        assert!(b.assignment(npc).await.unwrap().is_none(), "its role is the new client's to give");
        a.drop_npc(npc).await.unwrap();
        assert!(a.declared().await.unwrap().is_empty() && a.list(npc, None, None).await.unwrap().0.is_empty());
    }
}
