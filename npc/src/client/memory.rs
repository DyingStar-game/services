//! Local memory of the NPC (`NPC_CLIENT.md` §4.5): a JSON file on its owner's
//! machine, read by the game's moderation through the control channel only.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    error::Result,
    llm::{
        LlmError,
        memory::{KEEP_PER_NPC, MAX_NOTE_CHARS, Memory, MemoryNote, MemoryStore},
    },
};

pub const PAGE: usize = 50;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Note {
    pub id: u64,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    pub subject: Option<String>,
    pub subject_name: Option<String>,
    pub note: String,
    pub importance: u8,
}

pub struct LocalMemory {
    path: PathBuf,
    notes: Mutex<Vec<Note>>,
}

impl LocalMemory {
    /// A missing file is an empty memory; an unreadable one is an error, so it
    /// is never silently overwritten.
    pub fn open(path: PathBuf) -> Result<Self> {
        let notes = match std::fs::read(&path) {
            Ok(b) => serde_json::from_slice(&b)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e.into()),
        };
        Ok(Self { path, notes: Mutex::new(notes) })
    }

    /// Apply a change and save it; on failure nothing changes.
    fn change<T>(&self, f: impl FnOnce(&mut Vec<Note>) -> T) -> Result<T> {
        let mut notes = self.notes.lock().unwrap();
        let mut next = notes.clone();
        let r = f(&mut next);
        let tmp = self.path.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&next)?)?;
        std::fs::rename(&tmp, &self.path)?;
        *notes = next;
        Ok(r)
    }

    /// One page of notes, newest first, and the next page if any.
    pub fn list(&self, filter: Option<&str>, page: Option<&str>) -> (Vec<Note>, Option<String>) {
        let start: usize = page.and_then(|p| p.parse().ok()).unwrap_or(0);
        let filter = filter.map(str::to_lowercase);
        let notes = self.notes.lock().unwrap();
        let hits: Vec<&Note> = notes
            .iter()
            .rev()
            .filter(|n| {
                filter.as_ref().is_none_or(|f| {
                    n.note.to_lowercase().contains(f)
                        || n.subject.as_ref().is_some_and(|s| s.to_lowercase() == *f)
                })
            })
            .collect();
        let items = hits.iter().skip(start).take(PAGE).map(|n| (*n).clone()).collect();
        let next = (hits.len() > start.saturating_add(PAGE)).then(|| (start + PAGE).to_string());
        (items, next)
    }

    pub fn get(&self, id: &str) -> Option<Note> {
        let id: u64 = id.parse().ok()?;
        self.notes.lock().unwrap().iter().find(|n| n.id == id).cloned()
    }

    /// Forget one note, or everything; how many went.
    pub fn forget(&self, id: Option<&str>) -> Result<usize> {
        self.change(|notes| {
            let before = notes.len();
            match id {
                None => notes.clear(),
                Some(id) => notes.retain(|n| n.id.to_string() != id),
            }
            before - notes.len()
        })
    }
}

impl LocalMemory {
    fn recall(&self, subject: Option<&str>, limit: usize) -> std::result::Result<Vec<Memory>, LlmError> {
        let mut hits: Vec<Note> = self
            .notes
            .lock()
            .unwrap()
            .iter()
            .filter(|n| n.subject.is_none() || n.subject.as_deref() == subject)
            .cloned()
            .collect();
        hits.sort_by_key(|n| std::cmp::Reverse((n.importance, n.at)));
        Ok(hits
            .into_iter()
            .take(limit)
            .map(|n| Memory { at: n.at, subject_name: n.subject_name, note: n.note, importance: n.importance })
            .collect())
    }

    fn remember(
        &self,
        subject: Option<(&str, Option<&str>)>,
        note: &MemoryNote,
    ) -> std::result::Result<(), LlmError> {
        self.change(|notes| {
            let id = notes.iter().map(|n| n.id).max().unwrap_or(0) + 1;
            notes.push(Note {
                id,
                at: OffsetDateTime::now_utc(),
                subject: subject.map(|s| s.0.to_string()),
                subject_name: subject.and_then(|s| s.1).map(str::to_string),
                note: note.text.chars().take(MAX_NOTE_CHARS).collect(),
                importance: note.importance,
            });
            // The least important, then oldest, go first.
            while notes.len() > KEEP_PER_NPC as usize {
                let Some(i) = (0..notes.len()).min_by_key(|i| (notes[*i].importance, notes[*i].at)) else { break };
                notes.remove(i);
            }
        })
        .map_err(store_err)
    }
}

/// The memories of the NPCs one client plays, a file each.
pub struct MemoryDir {
    dir: PathBuf,
    open: Mutex<HashMap<Uuid, Arc<LocalMemory>>>,
}

impl MemoryDir {
    pub fn new(dir: PathBuf) -> Result<Self> {
        std::fs::create_dir_all(&dir)?;
        Ok(Self { dir, open: Mutex::default() })
    }

    pub fn of(&self, npc: Uuid) -> Result<Arc<LocalMemory>> {
        let mut open = self.open.lock().unwrap();
        if let Some(m) = open.get(&npc) {
            return Ok(Arc::clone(m));
        }
        let m = Arc::new(LocalMemory::open(self.dir.join(format!("{npc}.memory.json")))?);
        open.insert(npc, Arc::clone(&m));
        Ok(m)
    }
}

fn store_err(e: crate::error::NpcError) -> LlmError {
    LlmError::Store(e.to_string())
}

#[async_trait]
impl MemoryStore for MemoryDir {
    async fn recall(&self, npc: Uuid, subject: Option<&str>, limit: usize) -> std::result::Result<Vec<Memory>, LlmError> {
        self.of(npc).map_err(store_err)?.recall(subject, limit)
    }

    async fn remember(
        &self,
        npc: Uuid,
        subject: Option<(&str, Option<&str>)>,
        note: &MemoryNote,
    ) -> std::result::Result<(), LlmError> {
        self.of(npc).map_err(store_err)?.remember(subject, note)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn each_npc_has_its_own_notes_which_survive_a_restart_and_can_be_forgotten() {
        let dir = std::env::temp_dir().join(format!("npc-mem-{}", Uuid::new_v4()));
        let m = MemoryDir::new(dir.clone()).unwrap();
        let (npc, other) = (Uuid::new_v4(), Uuid::new_v4());
        for (who, text) in [("alice", "aime le thé"), ("bob", "doit 5 crédits")] {
            m.remember(npc, Some((who, None)), &MemoryNote { text: text.into(), importance: 2 }).await.unwrap();
        }
        let m = MemoryDir::new(dir.clone()).unwrap();
        assert_eq!(m.recall(npc, Some("alice"), 5).await.unwrap().len(), 1, "bob's note is not alice's");
        assert!(m.recall(other, Some("alice"), 5).await.unwrap().is_empty(), "nor another NPC's");
        let mine = m.of(npc).unwrap();
        assert_eq!(mine.list(Some("bob"), None).0.len(), 1);
        let id = mine.list(None, None).0[0].id.to_string();
        assert!(mine.get(&id).is_some());
        assert_eq!(mine.forget(Some(&id)).unwrap(), 1);
        assert_eq!(mine.forget(None).unwrap(), 1);
        let file = dir.join(format!("{npc}.memory.json"));
        assert!(LocalMemory::open(file.clone()).unwrap().list(None, None).0.is_empty());
        std::fs::write(&file, "{broken").unwrap();
        assert!(LocalMemory::open(file).is_err());
    }
}
