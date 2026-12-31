//! The queue in front of the model server: at most `n` requests in flight, and when several wait,
//! a player's phrase goes before an NPC's chatter, which goes before the housekeeping
//! (`DyingStar-LLM-recommandations.md` R17). Same rank: first come, first served.

use std::{collections::BinaryHeap, sync::Mutex};

use tokio::sync::oneshot;

/// A player is waiting for the answer.
pub const HIGH: u8 = 2;
/// A character speaks on its own (a greeting, an invitation).
pub const NORMAL: u8 = 1;
/// Nobody waits: summaries of memories.
pub const LOW: u8 = 0;

struct Waiter {
    priority: u8,
    seq: u64,
    wake: oneshot::Sender<()>,
}

impl PartialEq for Waiter {
    fn eq(&self, o: &Self) -> bool {
        (self.priority, self.seq) == (o.priority, o.seq)
    }
}
impl Eq for Waiter {}
impl PartialOrd for Waiter {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Waiter {
    /// The greatest comes out first: the highest priority, then the oldest.
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        self.priority.cmp(&o.priority).then(o.seq.cmp(&self.seq))
    }
}

struct State {
    free: usize,
    next: u64,
    waiting: BinaryHeap<Waiter>,
}

pub struct Gate(Mutex<State>);

/// A place in flight; the next waiter is woken when it goes.
pub struct Slot<'a>(&'a Gate);

/// The wait for a place. A place handed over to a waiter that gives up before it wakes goes to the next one.
struct Turn<'a> {
    gate: &'a Gate,
    wake: oneshot::Receiver<()>,
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.wake.close();
        // Nothing to receive once `acquire` has taken the place.
        if self.wake.try_recv().is_ok() {
            self.gate.release();
        }
    }
}

impl Gate {
    pub fn new(slots: usize) -> Self {
        Self(Mutex::new(State { free: slots.max(1), next: 0, waiting: BinaryHeap::new() }))
    }

    /// A place, now or when one is free. Dropping the future (a timeout) gives up the wait.
    pub async fn acquire(&self, priority: u8) -> Slot<'_> {
        let rx = {
            let mut s = self.0.lock().unwrap();
            if s.free > 0 && s.waiting.is_empty() {
                s.free -= 1;
                return Slot(self);
            }
            let (tx, rx) = oneshot::channel();
            let seq = s.next;
            s.next += 1;
            s.waiting.push(Waiter { priority, seq, wake: tx });
            rx
        };
        // The place is handed over by `release` (it does not count it as free).
        let mut turn = Turn { gate: self, wake: rx };
        let _ = (&mut turn.wake).await;
        Slot(self)
    }

    fn release(&self) {
        let mut s = self.0.lock().unwrap();
        // Hand the place to the best waiter still there; one that gave up is skipped.
        while let Some(w) = s.waiting.pop() {
            if w.wake.send(()).is_ok() {
                return;
            }
        }
        s.free += 1;
    }
}

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.0.release();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[tokio::test]
    async fn a_players_phrase_goes_before_chatter_and_housekeeping() {
        let gate = Arc::new(Gate::new(1));
        let first = gate.acquire(NORMAL).await;
        let order = Arc::new(Mutex::new(Vec::new()));
        let mut tasks = Vec::new();
        for (name, prio) in [("summary", LOW), ("chatter", NORMAL), ("player", HIGH), ("player2", HIGH)] {
            let (g, o) = (gate.clone(), order.clone());
            tasks.push(tokio::spawn(async move {
                let _slot = g.acquire(prio).await;
                o.lock().unwrap().push(name);
            }));
            // They queue in this order.
            tokio::task::yield_now().await;
            tokio::task::yield_now().await;
        }
        drop(first);
        for t in tasks {
            t.await.unwrap();
        }
        assert_eq!(*order.lock().unwrap(), ["player", "player2", "chatter", "summary"]);
    }

    #[tokio::test]
    async fn a_waiter_that_gave_up_does_not_keep_the_place() {
        let gate = Arc::new(Gate::new(1));
        let first = gate.acquire(HIGH).await;
        let g = gate.clone();
        let gave_up = tokio::time::timeout(std::time::Duration::from_millis(20), async move {
            g.acquire(HIGH).await.0 as *const _ as usize
        })
        .await;
        assert!(gave_up.is_err());
        drop(first);
        // The place is free again, not lost to the one that left.
        tokio::time::timeout(std::time::Duration::from_millis(200), gate.acquire(LOW)).await.expect("a free place");
    }

    /// The place was handed to a waiter that gave up before it woke: kept, it silenced every NPC until a restart.
    #[tokio::test]
    async fn a_place_handed_to_one_that_gives_up_is_not_lost() {
        let gate = Gate::new(1);
        let first = gate.acquire(HIGH).await;
        let mut waiter = Box::pin(gate.acquire(HIGH));
        assert!(futures_util::poll!(waiter.as_mut()).is_pending());
        drop(first);
        drop(waiter);
        tokio::time::timeout(std::time::Duration::from_millis(200), gate.acquire(LOW)).await.expect("a free place");
    }

    #[tokio::test]
    async fn the_places_are_as_many_as_asked() {
        let gate = Gate::new(2);
        let (a, _b) = (gate.acquire(LOW).await, gate.acquire(LOW).await);
        assert!(tokio::time::timeout(std::time::Duration::from_millis(20), gate.acquire(HIGH)).await.is_err());
        drop(a);
        assert!(tokio::time::timeout(std::time::Duration::from_millis(200), gate.acquire(LOW)).await.is_ok());
    }
}
