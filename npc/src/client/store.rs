//! What a client keeps of its NPCs, in one SQLite file on its own machine: their
//! notes (`NPC_CLIENT.md` §4.5) and the roles it gave them. Nothing of it goes
//! through the gateway; the game's moderation reads the notes only through the
//! control channel's queries.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use sqlx::{
    any::{AnyPoolOptions, AnyRow},
    AnyPool, Row,
};
use time::OffsetDateTime;
use tokio::sync::Mutex;
use tracing::{info, warn};
use uuid::Uuid;

use super::{
    citizen::{citizen_id, Lent},
    journal::{self, Entry},
};
use crate::{
    error::{NpcError, Result},
    llm::{
        memory::{Memory, MemoryNote, MemoryStore, KEEP_PER_NPC, MAX_NOTE_CHARS},
        LlmError,
    },
};

pub const PAGE: usize = 50;
/// A player in the notes of an NPC they never gave their name to (« la personne qui te parle », `llm::memory::MET`).
const STRANGER: &str = "elle";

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
CREATE TABLE IF NOT EXISTS conversations (
    npc_id     TEXT    NOT NULL,
    player     TEXT    NOT NULL,
    day        INTEGER NOT NULL,
    version    TEXT    NOT NULL,
    turns      INTEGER NOT NULL,
    fallbacks  INTEGER NOT NULL,
    first_at   INTEGER NOT NULL,
    last_at    INTEGER NOT NULL,
    PRIMARY KEY (npc_id, player, day, version)
);
CREATE TABLE IF NOT EXISTS names (
    npc_id  TEXT NOT NULL,
    player  TEXT NOT NULL,
    PRIMARY KEY (npc_id, player)
);
CREATE TABLE IF NOT EXISTS citizens (
    citizen  TEXT PRIMARY KEY,
    lent     TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS affinity (
    npc_id  TEXT PRIMARY KEY,
    scores  TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS content (
    kind     TEXT    NOT NULL,
    name     TEXT    NOT NULL,
    version  INTEGER NOT NULL,
    yaml     TEXT,
    note     TEXT,
    at       TEXT    NOT NULL,
    author   TEXT,
    PRIMARY KEY (kind, name, version)
);
CREATE TABLE IF NOT EXISTS proposals (
    kind     TEXT    NOT NULL,
    name     TEXT    NOT NULL,
    author   TEXT    NOT NULL,
    base     INTEGER NOT NULL,
    yaml     TEXT    NOT NULL,
    note     TEXT,
    comment  TEXT,
    at       TEXT    NOT NULL,
    PRIMARY KEY (kind, name, author)
);
CREATE TABLE IF NOT EXISTS paused (
    npc_id  TEXT PRIMARY KEY
);
CREATE TABLE IF NOT EXISTS declared (
    npc_id      TEXT PRIMARY KEY,
    definition  TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS tasks (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    npc_id        TEXT    NOT NULL,
    kind          TEXT    NOT NULL,
    params        TEXT    NOT NULL,
    force_online  INTEGER NOT NULL,
    status        TEXT    NOT NULL,
    error         TEXT,
    created_by    TEXT,
    created_at    TEXT    NOT NULL,
    started_at    TEXT,
    finished_at   TEXT
);
CREATE INDEX IF NOT EXISTS tasks_npc ON tasks (npc_id, status, id);
CREATE TABLE IF NOT EXISTS overrides (
    npc_id      TEXT PRIMARY KEY,
    fields      TEXT NOT NULL,
    updated_by  TEXT,
    updated_at  TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS llm_settings (
    id   INTEGER PRIMARY KEY CHECK (id = 1),
    doc  TEXT    NOT NULL,
    at   TEXT    NOT NULL
);
CREATE TABLE IF NOT EXISTS unheard (
    npc_id    TEXT NOT NULL,
    key       TEXT NOT NULL,
    text      TEXT NOT NULL,
    times     INTEGER NOT NULL,
    last_at   TEXT NOT NULL,
    PRIMARY KEY (npc_id, key)
);
CREATE TABLE IF NOT EXISTS stories (
    npc_id  TEXT NOT NULL,
    player  TEXT NOT NULL,
    fact    TEXT NOT NULL,
    value   DOUBLE PRECISION NOT NULL,
    PRIMARY KEY (npc_id, player, fact)
);
CREATE INDEX IF NOT EXISTS stories_player ON stories (player, fact);
CREATE TABLE IF NOT EXISTS world_facts (
    id      TEXT PRIMARY KEY,
    text    TEXT NOT NULL,
    about   TEXT NOT NULL,
    author  TEXT,
    at      TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS journal (
    village  TEXT    NOT NULL,
    kind     TEXT    NOT NULL,
    id       TEXT    NOT NULL,
    from_s   INTEGER NOT NULL,
    to_s     INTEGER NOT NULL,
    name     TEXT    NOT NULL,
    PRIMARY KEY (village, kind, id)
);
CREATE TABLE IF NOT EXISTS workplaces (
    village         TEXT PRIMARY KEY,
    warehouse_id    TEXT NOT NULL,
    warehouse_code  TEXT,
    scenename       TEXT,
    updated_by      TEXT,
    updated_at      TEXT NOT NULL
);
";

/// The same tables on Postgres: its integers are 64 bits (as SQLite's), its
/// serials count the rows.
fn pg_schema() -> String {
    SCHEMA.replace("INTEGER PRIMARY KEY AUTOINCREMENT", "BIGSERIAL PRIMARY KEY").replace("INTEGER", "BIGINT")
}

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
    pool: AnyPool,
    /// One assignment at a time: the free slot found is the slot taken.
    assigning: Mutex<()>,
}

fn now() -> String {
    OffsetDateTime::now_utc().format(&time::format_description::well_known::Rfc3339).unwrap_or_default()
}

fn unix_now() -> i64 {
    crate::clock::unix_s() as i64
}

/// How long the measures of conversations are kept (days): then they are dropped.
pub const MEASURES_DAYS: i64 = 90;

/// What a character's conversations show (R32), from the turns spoken to players: counts only, no text.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Measures {
    /// Players who spoke with it, a day counting once each.
    pub conversations: u64,
    pub players: u64,
    /// Players who came back on another day.
    pub returning: u64,
    pub turns: u64,
    /// Turns the model could not answer (error, slow, busy, budget).
    pub fallbacks: u64,
    /// Mean length of a conversation, in seconds.
    pub average_seconds: u64,
    pub days: i64,
    /// By prompt version and model (`2026-12-13.1/qwen/qwen3-4b`).
    pub by_version: Vec<VersionMeasures>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionMeasures {
    pub version: String,
    pub conversations: u64,
    pub turns: u64,
    pub fallbacks: u64,
}

fn parse_at(s: &str) -> OffsetDateTime {
    OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339).unwrap_or(OffsetDateTime::UNIX_EPOCH)
}

pub(super) fn db_err(e: sqlx::Error) -> NpcError {
    NpcError::Config(format!("client store: {e}"))
}

impl Store {
    pub(super) fn pool(&self) -> &AnyPool {
        &self.pool
    }

    /// Open (or create) the store at `path`: one SQLite file, the client of a
    /// player's computer.
    pub async fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)?;
        }
        Self::connect(&format!("sqlite://{}?mode=rwc", path.display()), 4).await
    }

    /// Open the store at `url`: `postgres://…` (a database of its own, the client of
    /// the cluster: its pod keeps nothing), or `sqlite://…`.
    pub async fn open_url(url: &str) -> Result<Self> {
        Self::connect(url, 8).await
    }

    async fn connect(url: &str, connections: u32) -> Result<Self> {
        sqlx::any::install_default_drivers();
        let postgres = url.starts_with("postgres://") || url.starts_with("postgresql://");
        let pool = AnyPoolOptions::new().max_connections(connections).connect(url).await.map_err(db_err)?;
        if postgres {
            sqlx::raw_sql(&pg_schema()).execute(&pool).await.map_err(db_err)?;
        } else {
            sqlx::raw_sql("PRAGMA journal_mode = WAL;").execute(&pool).await.map_err(db_err)?;
            sqlx::raw_sql(SCHEMA).execute(&pool).await.map_err(db_err)?;
        }
        // A store of before the versions had an author (2026-12-27).
        if sqlx::query("SELECT author FROM content WHERE 1 = 0").execute(&pool).await.is_err() {
            sqlx::raw_sql("ALTER TABLE content ADD COLUMN author TEXT").execute(&pool).await.map_err(db_err)?;
        }
        let store = Self { pool, assigning: Mutex::new(()) };
        store.tasks_interrupted().await?;
        store.purge_conversations(unix_now()).await?;
        Ok(store)
    }

    /// An in-memory store (tests). With `NPC_TEST_DATABASE_URL`, a fresh Postgres
    /// database instead: the same tests then prove the cluster's store.
    pub async fn in_memory() -> Result<Self> {
        sqlx::any::install_default_drivers();
        if let Ok(base) = std::env::var("NPC_TEST_STORE_ON_POSTGRES") {
            let admin = AnyPoolOptions::new().max_connections(1).connect(&base).await.map_err(db_err)?;
            let name = format!("npc_store_test_{}", Uuid::new_v4().simple());
            sqlx::raw_sql(&format!("CREATE DATABASE {name}")).execute(&admin).await.map_err(db_err)?;
            let (server, _) = base.rsplit_once('/').unwrap_or((&base, ""));
            return Self::connect(&format!("{server}/{name}"), 4).await;
        }
        // One connection: each `:memory:` connection is a database of its own.
        let pool = AnyPoolOptions::new().max_connections(1).connect("sqlite::memory:").await.map_err(db_err)?;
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
            "INSERT INTO memories (npc_id, at, subject, subject_name, note, importance) VALUES ($1, $2, $3, $4, $5, $6)",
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
                 SELECT id FROM memories WHERE npc_id = $1
                 ORDER BY importance DESC, at DESC, id DESC LIMIT 1000000000 OFFSET $2)",
        )
        .bind(npc.to_string())
        .bind(KEEP_PER_NPC)
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    fn note(r: &AnyRow) -> Note {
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
            "SELECT * FROM memories WHERE npc_id = $1
               AND (CAST($2 AS TEXT) IS NULL OR lower(note) LIKE $3 OR lower(subject) = lower($4))
             ORDER BY at DESC, id DESC LIMIT $5 OFFSET $6",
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
        let row = sqlx::query("SELECT * FROM memories WHERE npc_id = $1 AND id = $2")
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
            None => sqlx::query("DELETE FROM memories WHERE npc_id = $1").bind(npc.to_string()),
            Some(id) => {
                let Ok(id) = id.parse::<i64>() else { return Ok(0) };
                sqlx::query("DELETE FROM memories WHERE npc_id = $1 AND id = $2").bind(npc.to_string()).bind(id)
            }
        };
        Ok(q.execute(&self.pool).await.map_err(db_err)?.rows_affected())
    }

    /// Everything every NPC of this client keeps about one player (their notes and the summaries
    /// of them): the right to be forgotten. How many notes went.
    pub async fn forget_player(&self, player: &str) -> Result<u64> {
        let r = sqlx::query("DELETE FROM memories WHERE subject = $1").bind(player).execute(&self.pool).await;
        let mut n = r.map_err(db_err)?.rows_affected();
        // Ce que chaque PNJ ressent pour lui s'efface aussi.
        let gone = sqlx::query("DELETE FROM conversations WHERE player = $1").bind(player).execute(&self.pool).await;
        n += gone.map_err(db_err)?.rows_affected();
        let gone = sqlx::query("DELETE FROM stories WHERE player = $1").bind(player).execute(&self.pool).await;
        n += gone.map_err(db_err)?.rows_affected();
        let gone = sqlx::query("DELETE FROM names WHERE player = $1").bind(player).execute(&self.pool).await;
        n += gone.map_err(db_err)?.rows_affected();
        let rows: Vec<(String, String)> =
            sqlx::query_as("SELECT npc_id, scores FROM affinity").fetch_all(&self.pool).await.map_err(db_err)?;
        for (npc, scores) in rows {
            let Ok(mut m) = serde_json::from_str::<std::collections::HashMap<String, serde_json::Value>>(&scores)
            else {
                continue;
            };
            if m.remove(player).is_some() {
                sqlx::query("UPDATE affinity SET scores = $2 WHERE npc_id = $1")
                    .bind(&npc)
                    .bind(serde_json::to_string(&m)?)
                    .execute(&self.pool)
                    .await
                    .map_err(db_err)?;
                n += 1;
            }
        }
        Ok(n)
    }

    pub async fn assignment(&self, npc: Uuid) -> Result<Option<Assignment>> {
        let row = sqlx::query("SELECT * FROM assignments WHERE npc_id = $1")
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
                    sqlx::query_scalar("SELECT slot FROM assignments WHERE village = $1 AND slot IS NOT NULL")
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
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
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
    /// Who saved it, when the client knows who is signed in.
    pub author: Option<String>,
}

/// Who saves a version, and what they had read: see [`Store::save_version_by`].
#[derive(Debug, Clone, Default)]
pub struct By {
    pub author: Option<String>,
    /// The version they changed (0: none was kept). Another one is in use by now: refused. `None`: not checked.
    pub base: Option<i64>,
}

/// A behaviour a narrator wrote, not in use until a lead publishes it (`api::proposals`).
#[derive(Debug, Clone, PartialEq)]
pub struct Proposal {
    pub kind: String,
    pub name: String,
    pub author: String,
    /// The version it was written from (0: none).
    pub base: i64,
    pub yaml: String,
    pub note: Option<String>,
    /// What a lead asks to change.
    pub comment: Option<String>,
    pub at: OffsetDateTime,
}

/// Versions kept of each behaviour; older ones go.
pub const KEPT_VERSIONS: i64 = 50;

impl Store {
    /// The latest version of every behaviour of `kind`, deleted ones included.
    pub async fn latest(&self, kind: &str) -> Result<Vec<Version>> {
        let rows = sqlx::query(
            "SELECT c.* FROM content c
             JOIN (SELECT name, MAX(version) v FROM content WHERE kind = $1 GROUP BY name) m
               ON m.name = c.name AND m.v = c.version
             WHERE c.kind = $2 ORDER BY c.name",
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
            "SELECT * FROM content WHERE kind = $1 AND name = $2 AND (CAST($3 AS BIGINT) IS NULL OR version = $4)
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
            "SELECT name, version, CASE WHEN yaml IS NULL THEN NULL ELSE '' END AS yaml, note, at, author
             FROM content WHERE kind = $1 AND name = $2 ORDER BY version DESC",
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
        self.save_version_by(kind, name, yaml, note, &By::default()).await
    }

    /// The same, by someone: refused when another version came in since the one they changed.
    pub async fn save_version_by(
        &self,
        kind: &str,
        name: &str,
        yaml: Option<&str>,
        note: Option<&str>,
        by: &By,
    ) -> Result<i64> {
        let mut tx = self.pool.begin().await.map_err(db_err)?;
        if let Some(base) = by.base {
            let used: Option<i64> = sqlx::query_scalar(
                "SELECT version FROM content WHERE kind = $1 AND name = $2 AND yaml IS NOT NULL
                 AND version = (SELECT MAX(version) FROM content WHERE kind = $3 AND name = $4)",
            )
            .bind(kind)
            .bind(name)
            .bind(kind)
            .bind(name)
            .fetch_optional(&mut *tx)
            .await
            .map_err(db_err)?;
            let used = used.unwrap_or(0);
            if used != base {
                return Err(NpcError::Conflict(format!("changed meanwhile: version {used} is in use, not {base}")));
            }
        }
        let next: i64 =
            sqlx::query_scalar("SELECT COALESCE(MAX(version), 0) + 1 FROM content WHERE kind = $1 AND name = $2")
                .bind(kind)
                .bind(name)
                .fetch_one(&mut *tx)
                .await
                .map_err(db_err)?;
        sqlx::query(
            "INSERT INTO content (kind, name, version, yaml, note, at, author) VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(kind)
        .bind(name)
        .bind(next)
        .bind(yaml)
        .bind(note)
        .bind(now())
        .bind(&by.author)
        .execute(&mut *tx)
        .await
        .map_err(db_err)?;
        sqlx::query("DELETE FROM content WHERE kind = $1 AND name = $2 AND version <= $3")
            .bind(kind)
            .bind(name)
            .bind(next - KEPT_VERSIONS)
            .execute(&mut *tx)
            .await
            .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
        Ok(next)
    }

    /// The proposals, or one author's, the oldest first.
    pub async fn proposals(&self, author: Option<&str>) -> Result<Vec<Proposal>> {
        let rows =
            sqlx::query("SELECT * FROM proposals WHERE CAST($1 AS TEXT) IS NULL OR author = $2 ORDER BY at, name")
                .bind(author)
                .bind(author)
                .fetch_all(&self.pool)
                .await
                .map_err(db_err)?;
        let of = |r: &AnyRow| Proposal {
            kind: r.get("kind"),
            name: r.get("name"),
            author: r.get("author"),
            base: r.get("base"),
            yaml: r.get("yaml"),
            note: r.get("note"),
            comment: r.get("comment"),
            at: parse_at(r.get::<&str, _>("at")),
        };
        Ok(rows.iter().map(of).collect())
    }

    /// Keep a proposal in place of the author's last one for it; what a lead asked is taken as done.
    pub async fn propose(
        &self,
        kind: &str,
        name: &str,
        author: &str,
        base: i64,
        yaml: &str,
        note: Option<&str>,
    ) -> Result<()> {
        sqlx::query(
            "INSERT INTO proposals (kind, name, author, base, yaml, note, comment, at) VALUES ($1, $2, $3, $4, $5, $6, NULL, $7)
             ON CONFLICT (kind, name, author) DO UPDATE SET base = excluded.base, yaml = excluded.yaml,
             note = COALESCE(excluded.note, proposals.note), comment = NULL, at = excluded.at",
        )
        .bind(kind)
        .bind(name)
        .bind(author)
        .bind(base)
        .bind(yaml)
        .bind(note)
        .bind(now())
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    pub async fn comment_proposal(&self, kind: &str, name: &str, author: &str, comment: &str) -> Result<()> {
        sqlx::query("UPDATE proposals SET comment = $1 WHERE kind = $2 AND name = $3 AND author = $4")
            .bind(comment)
            .bind(kind)
            .bind(name)
            .bind(author)
            .execute(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    /// It is published or given up. One written again since `read` stays: nobody has seen it.
    pub async fn drop_proposal(&self, kind: &str, name: &str, author: &str, read: OffsetDateTime) -> Result<()> {
        let latest = self.proposals(Some(author)).await?.into_iter().find(|p| p.kind == kind && p.name == name);
        if latest.is_none_or(|p| p.at != read) {
            return Ok(());
        }
        sqlx::query("DELETE FROM proposals WHERE kind = $1 AND name = $2 AND author = $3")
            .bind(kind)
            .bind(name)
            .bind(author)
            .execute(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    /// The NPCs this client declared for its definitions: `(npc, definition)`.
    pub async fn declared(&self) -> Result<Vec<(Uuid, String)>> {
        let rows: Vec<(String, String)> =
            sqlx::query_as("SELECT npc_id, definition FROM declared").fetch_all(&self.pool).await.map_err(db_err)?;
        Ok(rows.into_iter().filter_map(|(n, d)| Some((n.parse().ok()?, d))).collect())
    }

    pub async fn declare(&self, npc: Uuid, definition: &str) -> Result<()> {
        sqlx::query("INSERT INTO declared (npc_id, definition) VALUES ($1, $2) ON CONFLICT (npc_id) DO UPDATE SET definition = excluded.definition")
            .bind(npc.to_string())
            .bind(definition)
            .execute(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    /// Everything kept of an NPC, for another client.
    pub async fn package(&self, npc: Uuid, name: &str, code: &str) -> Result<Package> {
        let rows = sqlx::query("SELECT * FROM memories WHERE npc_id = $1 ORDER BY id")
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
                "INSERT INTO memories (npc_id, at, subject, subject_name, note, importance) VALUES ($1, $2, $3, $4, $5, $6)",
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
            "INSERT INTO paused (npc_id) VALUES ($1) ON CONFLICT DO NOTHING"
        } else {
            "DELETE FROM paused WHERE npc_id = $1"
        };
        sqlx::query(q).bind(npc.to_string()).execute(&self.pool).await.map_err(db_err)?;
        Ok(())
    }

    /// Forget an NPC entirely: it is no longer this client's.
    pub async fn drop_npc(&self, npc: Uuid) -> Result<()> {
        for table in [
            "memories",
            "names",
            "stories",
            "assignments",
            "needs",
            "promises",
            "declared",
            "paused",
            "tasks",
            "overrides",
            "unheard",
        ] {
            sqlx::query(&format!("DELETE FROM {table} WHERE npc_id = $1"))
                .bind(npc.to_string())
                .execute(&self.pool)
                .await
                .map_err(db_err)?;
        }
        Ok(())
    }

    /// An NPC's needs as last kept, by name.
    pub async fn needs(&self, npc: Uuid) -> Result<Option<std::collections::HashMap<String, f64>>> {
        let v: Option<String> = sqlx::query_scalar("SELECT needs FROM needs WHERE npc_id = $1")
            .bind(npc.to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(v.and_then(|t| serde_json::from_str(&t).ok()))
    }

    /// An NPC's promises as last kept (`mind::promise`).
    pub async fn promises(&self, npc: Uuid) -> Result<Vec<crate::mind::promise::Promise>> {
        let v: Option<String> = sqlx::query_scalar("SELECT promises FROM promises WHERE npc_id = $1")
            .bind(npc.to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(v.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default())
    }

    pub async fn save_promises(&self, npc: Uuid, promises: &[crate::mind::promise::Promise]) -> Result<()> {
        sqlx::query(
            "INSERT INTO promises (npc_id, promises) VALUES ($1, $2)
             ON CONFLICT (npc_id) DO UPDATE SET promises = excluded.promises",
        )
        .bind(npc.to_string())
        .bind(serde_json::to_string(promises)?)
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    /// What an NPC feels for each player, by player id (`mind::affinity`).
    pub async fn affinity(&self, npc: Uuid) -> Result<std::collections::HashMap<String, crate::mind::affinity::Entry>> {
        let v: Option<String> = sqlx::query_scalar("SELECT scores FROM affinity WHERE npc_id = $1")
            .bind(npc.to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(v.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default())
    }

    pub async fn save_affinity(
        &self,
        npc: Uuid,
        scores: &std::collections::HashMap<String, crate::mind::affinity::Entry>,
    ) -> Result<()> {
        sqlx::query(
            "INSERT INTO affinity (npc_id, scores) VALUES ($1, $2)
             ON CONFLICT (npc_id) DO UPDATE SET scores = excluded.scores",
        )
        .bind(npc.to_string())
        .bind(serde_json::to_string(scores)?)
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    /// Counts one turn spoken to `player` (`at`: unix seconds).
    pub async fn count_turn(&self, npc: Uuid, player: &str, version: &str, fallback: bool, at: i64) -> Result<()> {
        sqlx::query(
            "INSERT INTO conversations (npc_id, player, day, version, turns, fallbacks, first_at, last_at)
             VALUES ($1, $2, $3, $4, 1, $5, $6, $6)
             ON CONFLICT (npc_id, player, day, version) DO UPDATE
             SET turns = conversations.turns + 1,
                 fallbacks = conversations.fallbacks + $5,
                 last_at = $6",
        )
        .bind(npc.to_string())
        .bind(player)
        .bind(at.div_euclid(86_400))
        .bind(version)
        .bind(i64::from(fallback))
        .bind(at)
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    /// The players whose name `npc` was given; those its notes name, too (kept before names were).
    pub async fn acquainted(&self, npc: Uuid) -> Result<HashSet<String>> {
        let rows: Vec<String> = sqlx::query_scalar(
            "SELECT player FROM names WHERE npc_id = $1
             UNION SELECT subject FROM memories WHERE npc_id = $1 AND subject IS NOT NULL AND subject_name IS NOT NULL",
        )
        .bind(npc.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(rows.into_iter().collect())
    }

    pub async fn meet(&self, npc: Uuid, player: &str) -> Result<()> {
        sqlx::query("INSERT INTO names (npc_id, player) VALUES ($1, $2) ON CONFLICT DO NOTHING")
            .bind(npc.to_string())
            .bind(player)
            .execute(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    /// What `npc` lived with a player (`dialogue::story`), and the secrets any other told them.
    pub async fn story(&self, npc: Uuid, player: &str) -> Result<crate::dialogue::Facts> {
        let rows: Vec<(String, f64)> = sqlx::query_as(
            "SELECT fact, MAX(value) FROM stories WHERE player = $1 AND (npc_id = $2 OR fact LIKE 'knows.%')
             GROUP BY fact",
        )
        .bind(player)
        .bind(npc.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(rows.into_iter().collect())
    }

    /// A story only goes on: a lower value is not kept.
    pub async fn keep_story(&self, npc: Uuid, player: &str, fact: &str, value: f64) -> Result<()> {
        sqlx::query(
            "INSERT INTO stories (npc_id, player, fact, value) VALUES ($1, $2, $3, $4)
             ON CONFLICT (npc_id, player, fact) DO UPDATE SET value = excluded.value
             WHERE excluded.value > stories.value",
        )
        .bind(npc.to_string())
        .bind(player)
        .bind(fact)
        .bind(value)
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    /// How many players were told each secret, by its name.
    pub async fn told_to(&self) -> Result<std::collections::HashMap<String, i64>> {
        let rows: Vec<(String, i64)> = sqlx::query_as(
            "SELECT fact, COUNT(DISTINCT player) FROM stories WHERE fact LIKE 'knows.%' AND value > 0 GROUP BY fact",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        let id = |f: String| f.strip_prefix(crate::dialogue::story::KNOWS).map(str::to_string);
        Ok(rows.into_iter().filter_map(|(f, n)| Some((id(f)?, n))).collect())
    }

    /// What a lead made known to all, the oldest first.
    pub async fn world_facts(&self) -> Result<Vec<crate::dialogue::story::WorldFact>> {
        let rows: Vec<(String, String, String)> =
            sqlx::query_as("SELECT id, text, about FROM world_facts ORDER BY at, id")
                .fetch_all(&self.pool)
                .await
                .map_err(db_err)?;
        let of = |(id, text, about): (String, String, String)| crate::dialogue::story::WorldFact {
            id,
            text,
            about: serde_json::from_str(&about).unwrap_or_default(),
        };
        Ok(rows.into_iter().map(of).collect())
    }

    pub async fn keep_world_fact(&self, f: &crate::dialogue::story::WorldFact, author: Option<&str>) -> Result<()> {
        sqlx::query(
            "INSERT INTO world_facts (id, text, about, author, at) VALUES ($1, $2, $3, $4, $5)
             ON CONFLICT (id) DO UPDATE SET text = excluded.text, about = excluded.about, author = excluded.author",
        )
        .bind(&f.id)
        .bind(&f.text)
        .bind(serde_json::to_string(&f.about)?)
        .bind(author)
        .bind(now())
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    /// Whether there was one.
    pub async fn drop_world_fact(&self, id: &str) -> Result<bool> {
        let q = sqlx::query("DELETE FROM world_facts WHERE id = $1").bind(id);
        Ok(q.execute(&self.pool).await.map_err(db_err)?.rows_affected() > 0)
    }

    /// The journal of the villages (`client::journal`), but what is too old to matter: an office is always kept.
    pub async fn journal(&self, since: i64) -> Result<Vec<Entry>> {
        sqlx::query("DELETE FROM journal WHERE to_s < $1 AND kind <> 'office'")
            .bind(since)
            .execute(&self.pool)
            .await
            .map_err(db_err)?;
        let rows: Vec<(String, String, String, i64, i64, String)> =
            sqlx::query_as("SELECT village, kind, id, from_s, to_s, name FROM journal ORDER BY from_s")
                .fetch_all(&self.pool)
                .await
                .map_err(db_err)?;
        let of = |(village, kind, id, at, to, name): (String, String, String, i64, i64, String)| {
            Some(Entry { village, kind: journal::Kind::from_name(&kind)?, id, at, to, name })
        };
        Ok(rows.into_iter().filter_map(of).collect())
    }

    pub async fn keep_entry(&self, e: &Entry) -> Result<()> {
        sqlx::query(
            "INSERT INTO journal (village, kind, id, from_s, to_s, name) VALUES ($1, $2, $3, $4, $5, $6)
             ON CONFLICT (village, kind, id) DO UPDATE SET from_s = excluded.from_s, to_s = excluded.to_s,
             name = excluded.name",
        )
        .bind(&e.village)
        .bind(e.kind.name())
        .bind(&e.id)
        .bind(e.at)
        .bind(e.to)
        .bind(&e.name)
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    /// A citizen of the crowd was lent a body: who they are, to know them again.
    pub async fn meet_citizen(&self, lent: &Lent) -> Result<()> {
        sqlx::query(
            "INSERT INTO citizens (citizen, lent) VALUES ($1, $2)
             ON CONFLICT (citizen) DO UPDATE SET lent = excluded.lent",
        )
        .bind(citizen_id(lent).to_string())
        .bind(lent.to_value().to_string())
        .execute(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(())
    }

    /// The citizens spoken to within the measures kept, with the lines they answered and when the last one was (unix
    /// seconds), the most spoken to first.
    pub async fn citizens(&self) -> Result<Vec<(Lent, i64, i64)>> {
        let rows: Vec<(String, i64, i64)> = sqlx::query_as(
            "SELECT c.lent, CAST(SUM(t.turns - t.fallbacks) AS BIGINT), MAX(t.last_at) FROM citizens c
             JOIN conversations t ON t.npc_id = c.citizen
             GROUP BY c.citizen, c.lent ORDER BY 2 DESC, c.citizen",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(rows
            .into_iter()
            .filter_map(|(l, turns, last)| Some((Lent::from_value(&serde_json::from_str(&l).ok()?)?, turns, last)))
            .collect())
    }

    /// Who among the citizens counts for the players: spoken to by at least `players` of them, on at least `days` days,
    /// within the measures kept. The most players first.
    pub async fn prominent(&self, players: i64, days: i64) -> Result<Vec<Uuid>> {
        let rows: Vec<String> = sqlx::query_scalar(
            "SELECT c.citizen FROM citizens c JOIN conversations t ON t.npc_id = c.citizen
             WHERE t.turns > t.fallbacks GROUP BY c.citizen
             HAVING COUNT(DISTINCT t.player) >= $1 AND COUNT(DISTINCT t.day) >= $2
             ORDER BY COUNT(DISTINCT t.player) DESC, COUNT(DISTINCT t.day) DESC, c.citizen",
        )
        .bind(players)
        .bind(days)
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        Ok(rows.iter().filter_map(|id| id.parse().ok()).collect())
    }

    /// What an NPC's conversations show.
    pub async fn measures(&self, npc: Uuid) -> Result<Measures> {
        let rows: Vec<(String, i64, String, i64, i64, i64, i64)> = sqlx::query_as(
            "SELECT player, day, version, turns, fallbacks, first_at, last_at FROM conversations WHERE npc_id = $1",
        )
        .bind(npc.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        let mut m = Measures { days: MEASURES_DAYS, ..Default::default() };
        let mut days_of: std::collections::HashMap<&str, std::collections::HashSet<i64>> = Default::default();
        let mut by: std::collections::BTreeMap<&str, VersionMeasures> = Default::default();
        let mut seconds = 0i64;
        for (player, day, version, turns, fallbacks, first, last) in &rows {
            m.conversations += 1;
            m.turns += *turns as u64;
            m.fallbacks += *fallbacks as u64;
            seconds += (last - first).max(0);
            days_of.entry(player.as_str()).or_default().insert(*day);
            let v = by
                .entry(version.as_str())
                .or_insert_with(|| VersionMeasures { version: version.clone(), ..Default::default() });
            v.conversations += 1;
            v.turns += *turns as u64;
            v.fallbacks += *fallbacks as u64;
        }
        m.players = days_of.len() as u64;
        m.returning = days_of.values().filter(|d| d.len() > 1).count() as u64;
        m.average_seconds = (seconds as u64).checked_div(m.conversations).unwrap_or(0);
        m.by_version = by.into_values().collect();
        Ok(m)
    }

    /// Drops the measures older than [`MEASURES_DAYS`] (`now`: unix seconds).
    pub async fn purge_conversations(&self, now: i64) -> Result<u64> {
        let r = sqlx::query("DELETE FROM conversations WHERE day < $1")
            .bind(now.div_euclid(86_400) - MEASURES_DAYS)
            .execute(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(r.rows_affected())
    }

    pub async fn save_needs(&self, npc: Uuid, needs: &std::collections::HashMap<String, f64>) -> Result<()> {
        sqlx::query(
            "INSERT INTO needs (npc_id, needs, at) VALUES ($1, $2, $3)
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

fn version_of(r: &AnyRow) -> Version {
    Version {
        name: r.get("name"),
        version: r.get("version"),
        yaml: r.get("yaml"),
        note: r.get("note"),
        at: parse_at(r.get::<&str, _>("at")),
        author: r.get("author"),
    }
}

fn store_err(e: NpcError) -> LlmError {
    LlmError::Store(e.to_string())
}

#[async_trait]
impl MemoryStore for Store {
    async fn note_turn(&self, npc: Uuid, player: &str, version: &str, fallback: bool) {
        if let Err(e) = self.count_turn(npc, player, version, fallback, unix_now()).await {
            tracing::debug!(error = %e, "turn not counted");
        }
    }

    async fn recall(
        &self,
        npc: Uuid,
        subject: Option<&str>,
        limit: usize,
    ) -> std::result::Result<Vec<Memory>, LlmError> {
        let rows = sqlx::query(
            "SELECT * FROM memories WHERE npc_id = $1 AND (subject IS NULL OR subject = $2)
             ORDER BY importance DESC, at DESC LIMIT $3",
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
            .map(|n| Memory {
                at: n.at,
                // Somebody's word all the same, when their name is not known.
                subject_name: n.subject_name.or_else(|| n.subject.map(|_| STRANGER.into())),
                note: n.note,
                importance: n.importance,
            })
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

    async fn old_notes(
        &self,
        npc: Uuid,
        subject: &str,
        above: usize,
        keep: usize,
    ) -> std::result::Result<Vec<(i64, String)>, LlmError> {
        let rows =
            sqlx::query("SELECT id, note FROM memories WHERE npc_id = $1 AND subject = $2 ORDER BY at ASC, id ASC")
                .bind(npc.to_string())
                .bind(subject)
                .fetch_all(&self.pool)
                .await
                .map_err(|e| store_err(db_err(e)))?;
        if rows.len() <= above {
            return Ok(Vec::new());
        }
        let old = rows.len().saturating_sub(keep);
        Ok(rows.iter().take(old).map(|r| (r.get::<i64, _>("id"), r.get::<String, _>("note"))).collect())
    }

    async fn replace_notes(&self, npc: Uuid, ids: &[i64], note: &str) -> std::result::Result<(), LlmError> {
        if ids.is_empty() {
            return Ok(());
        }
        let mut tx = self.pool.begin().await.map_err(|e| store_err(db_err(e)))?;
        // The summary takes the place of the newest of them: the subject, its name, its date.
        let list = ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
        let rows = sqlx::query(&format!(
            "SELECT at, subject, subject_name, importance FROM memories WHERE npc_id = $1 AND id IN ({list})
             ORDER BY at DESC, id DESC"
        ))
        .bind(npc.to_string())
        .fetch_all(&mut *tx)
        .await
        .map_err(|e| store_err(db_err(e)))?;
        let Some(newest) = rows.first() else { return Ok(()) };
        let importance = rows.iter().map(|r| r.get::<i64, _>("importance")).max().unwrap_or(1);
        sqlx::query("INSERT INTO memories (npc_id, at, subject, subject_name, note, importance) VALUES ($1, $2, $3, $4, $5, $6)")
            .bind(npc.to_string())
            .bind(newest.get::<String, _>("at"))
            .bind(newest.get::<Option<String>, _>("subject"))
            .bind(newest.get::<Option<String>, _>("subject_name"))
            .bind(note.chars().take(MAX_NOTE_CHARS).collect::<String>())
            .bind(importance)
            .execute(&mut *tx)
            .await
            .map_err(|e| store_err(db_err(e)))?;
        sqlx::query(&format!("DELETE FROM memories WHERE npc_id = $1 AND id IN ({list})"))
            .bind(npc.to_string())
            .execute(&mut *tx)
            .await
            .map_err(|e| store_err(db_err(e)))?;
        tx.commit().await.map_err(|e| store_err(db_err(e)))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_version_tells_its_author_and_never_replaces_one_its_author_had_not_read() {
        let s = Store::in_memory().await.unwrap();
        let by = |who: &str, base: i64| By { author: Some(who.into()), base: Some(base) };
        assert_eq!(s.save_version_by("definition", "lea", Some("a"), None, &by("nadia", 0)).await.unwrap(), 1);
        assert_eq!(s.save_version_by("definition", "lea", Some("b"), None, &by("idris", 1)).await.unwrap(), 2);
        let late = s.save_version_by("definition", "lea", Some("c"), None, &by("nadia", 1)).await;
        assert!(matches!(late, Err(NpcError::Conflict(m)) if m.starts_with("changed meanwhile: version 2")));
        let who: Vec<_> = s.history("definition", "lea").await.unwrap().into_iter().map(|v| v.author).collect();
        assert_eq!(who, vec![Some("idris".to_string()), Some("nadia".to_string())]);
        // Deleted: nothing is in use, a new one starts from none. Not checked when no base is given.
        s.save_version("definition", "lea", None, None).await.unwrap();
        assert!(s.save_version_by("definition", "lea", Some("d"), None, &by("nadia", 0)).await.is_ok());
        assert!(s.save_version("definition", "lea", Some("e"), None).await.is_ok());
    }

    #[tokio::test]
    async fn a_store_of_before_authors_opens_and_keeps_its_versions() {
        let dir = std::env::temp_dir().join(format!("npc-store-{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let url = format!("sqlite://{}?mode=rwc", dir.join("old.db").display());
        sqlx::any::install_default_drivers();
        let old = AnyPoolOptions::new().max_connections(1).connect(&url).await.unwrap();
        sqlx::raw_sql(
            "CREATE TABLE content (kind TEXT NOT NULL, name TEXT NOT NULL, version INTEGER NOT NULL, yaml TEXT,
             note TEXT, at TEXT NOT NULL, PRIMARY KEY (kind, name, version));
             INSERT INTO content VALUES ('mind', 'm', 1, 'x', NULL, '2026-12-01T00:00:00Z')",
        )
        .execute(&old)
        .await
        .unwrap();
        old.close().await;
        for _ in 0..2 {
            let s = Store::open_url(&url).await.unwrap();
            let v = s.version("mind", "m", None).await.unwrap().unwrap();
            assert_eq!((v.version, v.author), (1, None));
            s.pool.close().await;
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn everything_about_a_player_can_be_forgotten_across_npcs() {
        let m = Store::in_memory().await.unwrap();
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        for npc in [a, b] {
            for who in ["alice", "bob"] {
                let note = MemoryNote { text: format!("{who} est passé"), importance: 2 };
                m.remember(npc, Some((who, Some(who))), &note).await.unwrap();
            }
        }
        m.remember(a, None, &MemoryNote { text: "il pleut".into(), importance: 1 }).await.unwrap();
        assert_eq!(m.forget_player("alice").await.unwrap(), 2);
        assert_eq!(m.forget_player("alice").await.unwrap(), 0);
        assert!(m.recall(a, Some("alice"), 10).await.unwrap().iter().all(|n| !n.note.contains("alice")));
        assert_eq!(m.recall(b, Some("bob"), 10).await.unwrap().len(), 1, "others are kept");
        assert_eq!(m.recall(a, Some("bob"), 10).await.unwrap().len(), 2, "bob's and the weather");
    }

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
    async fn old_notes_about_someone_are_replaced_by_one() {
        let m = Store::in_memory().await.unwrap();
        let npc = Uuid::new_v4();
        for i in 0..6 {
            m.insert(
                npc,
                OffsetDateTime::UNIX_EPOCH + time::Duration::hours(i),
                Some("p"),
                Some("Léa"),
                &format!("note {i}"),
                if i == 1 { 4 } else { 2 },
            )
            .await
            .unwrap();
        }
        m.insert(npc, OffsetDateTime::now_utc(), Some("other"), None, "someone else", 2).await.unwrap();
        assert!(m.old_notes(npc, "p", 6, 2).await.unwrap().is_empty(), "not above the threshold");
        let old = m.old_notes(npc, "p", 5, 2).await.unwrap();
        assert_eq!(old.iter().map(|(_, n)| n.as_str()).collect::<Vec<_>>(), ["note 0", "note 1", "note 2", "note 3"]);
        m.replace_notes(npc, &old.iter().map(|(i, _)| *i).collect::<Vec<_>>(), "Léa : un résumé").await.unwrap();
        let (all, _) = m.list(npc, None, None).await.unwrap();
        let mut notes: Vec<_> = all.iter().map(|n| n.note.as_str()).collect();
        notes.sort_unstable();
        assert_eq!(notes, ["Léa : un résumé", "note 4", "note 5", "someone else"]);
        let sum = all.iter().find(|n| n.note == "Léa : un résumé").unwrap();
        assert_eq!((sum.importance, sum.subject.as_deref(), sum.subject_name.as_deref()), (4, Some("p"), Some("Léa")));
        assert_eq!(m.old_notes(npc, "p", 5, 2).await.unwrap().len(), 0, "three left: nothing to sum up");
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
    async fn conversations_are_counted_by_version_returning_players_seen_and_old_ones_dropped() {
        let m = Store::in_memory().await.unwrap();
        let npc = Uuid::new_v4();
        let day = 86_400;
        let t0 = 100 * day + 3_600;
        for (who, at, fallback) in
            [("alice", t0, false), ("alice", t0 + 120, true), ("alice", t0 + day, false), ("bob", t0, false)]
        {
            m.count_turn(npc, who, "v1/m", fallback, at).await.unwrap();
        }
        m.count_turn(npc, "bob", "v2/m", false, t0 + 10).await.unwrap();
        let s = m.measures(npc).await.unwrap();
        assert_eq!((s.conversations, s.players, s.returning, s.turns, s.fallbacks), (4, 2, 1, 5, 1));
        assert_eq!(s.average_seconds, 120 / 4, "alice's first day lasted 120 s, the three others none");
        let v1 = s.by_version.iter().find(|v| v.version == "v1/m").unwrap();
        assert_eq!((v1.conversations, v1.turns, v1.fallbacks), (3, 4, 1));
        assert_eq!(m.measures(Uuid::new_v4()).await.unwrap().conversations, 0, "another NPC's are apart");
        // Past 90 days they go; the right to be forgotten takes a player's at once.
        assert_eq!(m.purge_conversations(t0 + 91 * day).await.unwrap(), 3, "day 100's three go, alice's day 101 stays");
        m.count_turn(npc, "carol", "v1/m", false, t0).await.unwrap();
        m.forget_player("carol").await.unwrap();
        assert_eq!(m.measures(npc).await.unwrap().conversations, 1, "only alice's day 101 is left");
        m.forget_player("alice").await.unwrap();
        assert_eq!(m.measures(npc).await.unwrap().conversations, 0);
    }

    #[tokio::test]
    async fn an_npc_knows_who_gave_it_their_name_and_forgets_them_on_demand() {
        let s = Store::in_memory().await.unwrap();
        let (npc, other) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let note = MemoryNote { text: "cherche un camion".into(), importance: 3 };
        s.meet(npc, "p").await.unwrap();
        s.meet(npc, "p").await.unwrap();
        s.remember(npc, Some(("q", Some("Alice"))), &note).await.unwrap();
        s.remember(npc, Some(("stranger", None)), &note).await.unwrap();
        assert_eq!(s.acquainted(npc).await.unwrap(), ["p".to_string(), "q".to_string()].into());
        assert!(s.acquainted(other).await.unwrap().is_empty());
        let kept = s.recall(npc, Some("stranger"), 5).await.unwrap();
        assert_eq!(kept[0].subject_name.as_deref(), Some(STRANGER), "their word, not a fact");
        s.forget_player("p").await.unwrap();
        assert_eq!(s.acquainted(npc).await.unwrap(), ["q".to_string()].into());
    }

    #[tokio::test]
    async fn citizens_are_known_by_how_much_they_were_spoken_to() {
        let s = Store::in_memory().await.unwrap();
        let of = |citizen| Lent {
            citizen,
            village: "v".into(),
            seed: 1,
            female: false,
            workplace: None,
            status: None,
            day: None,
            head: None,
            notables: Vec::new(),
            ties: Vec::new(),
            around: Default::default(),
        };
        for c in [1, 2, 3] {
            s.meet_citizen(&of(c)).await.unwrap();
            s.meet_citizen(&of(c)).await.unwrap();
        }
        for (c, times) in [(1, 2), (2, 5)] {
            for t in 0..times {
                s.count_turn(citizen_id(&of(c)), "p", "v1", t == 0, 86_400 * (1000 + t)).await.unwrap();
            }
        }
        let known = vec![(of(2), 4, 86_400 * 1004), (of(1), 1, 86_400 * 1001)];
        assert_eq!(s.citizens().await.unwrap(), known, "met without a word: nobody");
        s.purge_conversations(86_400 * 5000).await.unwrap();
        assert!(s.citizens().await.unwrap().is_empty(), "long ago: forgotten");
    }

    #[tokio::test]
    async fn who_counts_is_spoken_to_by_several_players_over_several_days() {
        let s = Store::in_memory().await.unwrap();
        let of = |citizen| Lent {
            citizen,
            village: "v".into(),
            seed: 1,
            female: false,
            workplace: None,
            status: None,
            day: None,
            head: None,
            notables: Vec::new(),
            ties: Vec::new(),
            around: Default::default(),
        };
        // 1: three players, three days. 2: one player, every day. 3: three players, one day.
        for (c, player, day) in [(1, "a", 1), (1, "b", 2), (1, "c", 3), (2, "a", 1), (2, "a", 2), (2, "a", 3)]
            .into_iter()
            .chain([(3, "a", 1), (3, "b", 1), (3, "c", 1)])
        {
            s.meet_citizen(&of(c)).await.unwrap();
            s.count_turn(citizen_id(&of(c)), player, "v1", false, 86_400 * (1000 + day)).await.unwrap();
        }
        assert_eq!(s.prominent(3, 3).await.unwrap(), vec![citizen_id(&of(1))]);
        assert_eq!(s.prominent(1, 3).await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn a_story_goes_on_a_secret_is_known_everywhere_and_goes_with_the_player() {
        let m = Store::in_memory().await.unwrap();
        let (lea, max) = (Uuid::new_v4(), Uuid::new_v4());
        for (npc, player, fact, v) in [
            (lea, "alice", "stage", 2.0),
            (lea, "alice", "stage", 1.0),
            (lea, "alice", "knows.puits_7", 1.0),
            (max, "alice", "knows.puits_7", 1.0),
            (max, "bob", "days", 3.0),
        ] {
            m.keep_story(npc, player, fact, v).await.unwrap();
        }
        let of = |npc, player| m.story(npc, player);
        assert_eq!(of(lea, "alice").await.unwrap()["stage"], 2.0, "never back");
        let third = of(Uuid::new_v4(), "alice").await.unwrap();
        assert_eq!(third, [("knows.puits_7".to_string(), 1.0)].into(), "the secret, not the story");
        assert_eq!(m.told_to().await.unwrap(), [("puits_7".to_string(), 1)].into());
        m.forget_player("alice").await.unwrap();
        assert!(of(lea, "alice").await.unwrap().is_empty() && !of(max, "bob").await.unwrap().is_empty());
        m.drop_npc(max).await.unwrap();
        assert!(of(max, "bob").await.unwrap().is_empty());
        let mut f = crate::dialogue::story::WorldFact { id: "x".into(), text: "A".into(), about: vec!["puits".into()] };
        m.keep_world_fact(&f, Some("line")).await.unwrap();
        f.text = "B".into();
        m.keep_world_fact(&f, None).await.unwrap();
        assert_eq!(m.world_facts().await.unwrap(), vec![f]);
        let (old, second) = (Entry::storm("v", 100), Entry::office("v", "Second", "Mei Sato", 100));
        for e in [&old, &second, &Entry::office("v", "Second", "Mei Berg", 200)] {
            m.keep_entry(e).await.unwrap();
        }
        assert_eq!(m.journal(50).await.unwrap().len(), 2);
        assert_eq!(m.journal(150).await.unwrap(), [Entry::office("v", "Second", "Mei Berg", 200)]);
        assert!(m.drop_world_fact("x").await.unwrap() && !m.drop_world_fact("x").await.unwrap());
    }

    #[tokio::test]
    async fn affinity_is_kept_by_npc_and_forgotten_with_the_player() {
        let m = Store::in_memory().await.unwrap();
        let npc = Uuid::new_v4();
        assert!(m.affinity(npc).await.unwrap().is_empty());
        let e = |score| crate::mind::affinity::Entry { score, ..Default::default() };
        let scores = std::collections::HashMap::from([("alice".to_string(), e(30)), ("bob".to_string(), e(-10))]);
        m.save_affinity(npc, &scores).await.unwrap();
        assert_eq!(m.affinity(npc).await.unwrap(), scores);
        m.forget_player("alice").await.unwrap();
        let left = m.affinity(npc).await.unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left["bob"].score, -10);
    }

    #[tokio::test]
    async fn promises_are_kept_by_npc() {
        let m = Store::in_memory().await.unwrap();
        let npc = Uuid::new_v4();
        assert!(m.promises(npc).await.unwrap().is_empty());
        let p = crate::mind::promise::Promise {
            goal: "join".into(),
            to: "alice".into(),
            to_name: None,
            place: None,
            strength: 0.8,
            until: 99,
            not_before: 0,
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
        let mut n = std::collections::HashMap::from([("hunger".to_string(), 80.0)]);
        m.save_needs(npc, &n).await.unwrap();
        n.insert("hunger".into(), 10.0);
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
        a.save_needs(npc, &[("hunger".to_string(), 40.0)].into()).await.unwrap();
        a.declare(npc, "Gardes").await.unwrap();
        a.assign(npc, Some("M0012"), 5, None).await.unwrap();
        let p = a.package(npc, "Zoé Vernier", "npcxfer_x").await.unwrap();
        assert_eq!((p.memories.len(), p.code.as_str()), (1, "npcxfer_x"));
        let p: Package = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        b.unpack(&p).await.unwrap();
        assert_eq!(b.list(npc, None, None).await.unwrap().0[0].note, "le puits nord s'est effondré");
        assert_eq!(b.needs(npc).await.unwrap().unwrap()["hunger"], 40.0);
        assert!(b.assignment(npc).await.unwrap().is_none(), "its role is the new client's to give");
        a.drop_npc(npc).await.unwrap();
        assert!(a.declared().await.unwrap().is_empty() && a.list(npc, None, None).await.unwrap().0.is_empty());
    }
}

mod operator;
pub use operator::{Task, Workplace};
