use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, MutexGuard},
};

use crate::websocket::messages::Item;

/// Write-back cache in front of ScyllaDB: two buffers.
///
/// - **waiting**: every item received since the last flush;
/// - **writing**: the ones the current flush is writing.
///
/// Both stay readable: an item is found here from the moment it is received until its row is
/// written, so the database read with this cache on top ([`DualCache::snapshot`]) is never late.
#[derive(Clone, Default)]
pub struct DualCache(Arc<Mutex<Buffers>>);

#[derive(Default)]
struct Buffers {
    waiting: HashMap<String, Arc<Item>>,
    writing: HashMap<String, Arc<Item>>,
    /// Deleted while being written: their row may be written after they were deleted.
    deleted: HashSet<String>,
}

/// The cache at one moment: what the rows of the database do not say yet.
#[derive(Default)]
pub struct Pending {
    pub items: HashMap<String, Arc<Item>>,
    deleted: HashSet<String>,
}

impl Pending {
    /// Whether the row of `uuid` is out of date: a newer item waits, or it was deleted.
    pub fn overrides(&self, uuid: &str) -> bool {
        self.items.contains_key(uuid) || self.deleted.contains(uuid)
    }

    pub fn is_deleted(&self, uuid: &str) -> bool {
        self.deleted.contains(uuid)
    }
}

impl DualCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Never held across an await, and nothing in here panics half-way.
    fn buffers(&self) -> MutexGuard<'_, Buffers> {
        self.0.lock().unwrap()
    }

    /// Insert or overwrite an item, written by the next flush.
    pub fn insert(&self, item: Item) {
        let mut buffers = self.buffers();
        buffers.deleted.remove(&item.uuid);
        buffers.waiting.insert(item.uuid.clone(), Arc::new(item));
    }

    /// Remove an item by uuid from both buffers.
    /// Needed when a DELETE arrives so the item is not re-written on the next flush.
    pub fn remove(&self, uuid: &str) {
        let mut buffers = self.buffers();
        buffers.waiting.remove(uuid);
        if buffers.writing.remove(uuid).is_some() {
            buffers.deleted.insert(uuid.to_string());
        }
    }

    /// Look up an item by uuid: the latest received.
    pub fn get(&self, uuid: &str) -> Option<Item> {
        let buffers = self.buffers();
        buffers.waiting.get(uuid).or_else(|| buffers.writing.get(uuid)).map(|item| Item::clone(item))
    }

    /// Everything the database does not have yet. Taken BEFORE reading it: a flush ending during
    /// the read would otherwise leave an item in neither.
    pub fn snapshot(&self) -> Pending {
        let buffers = self.buffers();
        let mut items = buffers.writing.clone();
        items.extend(buffers.waiting.iter().map(|(uuid, item)| (uuid.clone(), Arc::clone(item))));
        Pending { items, deleted: buffers.deleted.clone() }
    }

    /// Number of items waiting for the next flush.
    pub fn pending_count(&self) -> usize {
        self.buffers().waiting.len()
    }

    /// Starts a flush: the items to write, which stay readable until [`DualCache::end_flush`].
    pub fn start_flush(&self) -> Vec<Arc<Item>> {
        let mut buffers = self.buffers();
        buffers.writing = std::mem::take(&mut buffers.waiting);
        buffers.writing.values().cloned().collect()
    }

    /// The items deleted since the flush started. To delete again once every write is done: a
    /// write that came after the delete brought the row back.
    pub fn deleted_while_writing(&self) -> Vec<String> {
        self.buffers().deleted.iter().cloned().collect()
    }

    /// Ends a flush. What could not be written waits for the next one, unless it was deleted or
    /// received again meanwhile.
    pub fn end_flush(&self, failed: Vec<Arc<Item>>) {
        let mut buffers = self.buffers();
        for item in failed {
            if buffers.writing.contains_key(&item.uuid) && !buffers.waiting.contains_key(&item.uuid) {
                buffers.waiting.insert(item.uuid.clone(), item);
            }
        }
        buffers.writing.clear();
        buffers.deleted.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(uuid: &str, scenename: &str) -> Item {
        Item {
            uuid: uuid.into(),
            object_type: "crate_container".into(),
            object_data: vec![],
            parent_id: None,
            scenename: Some(scenename.into()),
            position: None,
            rotation: None,
        }
    }

    fn scene(cache: &DualCache, uuid: &str) -> Option<String> {
        cache.get(uuid).and_then(|item| item.scenename)
    }

    #[test]
    fn an_item_stays_readable_while_it_is_written() {
        let cache = DualCache::new();
        cache.insert(item("a", "old"));
        let writing = cache.start_flush();
        assert_eq!(writing.len(), 1);
        assert_eq!(scene(&cache, "a").as_deref(), Some("old"), "not in the database yet");
        assert!(cache.snapshot().overrides("a"));

        cache.insert(item("a", "new"));
        assert_eq!(scene(&cache, "a").as_deref(), Some("new"));
        assert_eq!(cache.snapshot().items["a"].scenename.as_deref(), Some("new"), "the latest of the two");
        cache.end_flush(vec![]);
        assert_eq!(scene(&cache, "a").as_deref(), Some("new"), "for the next flush");
        assert_eq!(cache.pending_count(), 1);

        cache.start_flush();
        cache.end_flush(vec![]);
        assert!(cache.get("a").is_none(), "the database has it");
        assert!(!cache.snapshot().overrides("a"));
    }

    #[test]
    fn an_item_deleted_while_it_is_written_is_deleted_again() {
        let cache = DualCache::new();
        cache.insert(item("a", "s"));
        cache.insert(item("b", "s"));
        cache.start_flush();
        cache.remove("a");
        cache.remove("unknown");
        assert!(cache.get("a").is_none());
        assert!(cache.snapshot().is_deleted("a") && cache.snapshot().overrides("a"), "its row may be back");
        assert_eq!(cache.deleted_while_writing(), vec!["a".to_string()]);
        cache.end_flush(vec![]);
        assert!(cache.deleted_while_writing().is_empty());

        // Deleted before it was ever written: nothing to delete again.
        cache.insert(item("c", "s"));
        cache.remove("c");
        assert_eq!(cache.start_flush().len(), 0);
        assert!(cache.deleted_while_writing().is_empty());
    }

    #[test]
    fn an_item_created_again_after_its_delete_is_kept() {
        let cache = DualCache::new();
        cache.insert(item("a", "first"));
        cache.start_flush();
        cache.remove("a");
        cache.insert(item("a", "second"));
        assert!(!cache.snapshot().is_deleted("a"));
        assert!(cache.deleted_while_writing().is_empty());
        cache.end_flush(vec![]);
        assert_eq!(scene(&cache, "a").as_deref(), Some("second"));
    }

    #[test]
    fn what_could_not_be_written_waits_for_the_next_flush() {
        let cache = DualCache::new();
        for uuid in ["kept", "deleted", "newer"] {
            cache.insert(item(uuid, "old"));
        }
        let failed = cache.start_flush();
        cache.remove("deleted");
        cache.insert(item("newer", "new"));
        cache.end_flush(failed);
        assert_eq!(scene(&cache, "kept").as_deref(), Some("old"));
        assert!(cache.get("deleted").is_none());
        assert_eq!(scene(&cache, "newer").as_deref(), Some("new"));
        assert_eq!(cache.pending_count(), 2);
    }
}
