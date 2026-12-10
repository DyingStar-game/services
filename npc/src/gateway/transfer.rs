//! Handing an NPC from one client to another (`docs/NPC_GATEWAY.md`): its
//! owner exports it and gets a code; another client claims it with the code,
//! within its own limit. The gateway only moves the NPC to the new token; what
//! the NPC is (memory, character, role) travels between the clients. Codes
//! live here, in memory, a short while: a restart voids them.

use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use rand::{rngs::OsRng, RngCore};
use uuid::Uuid;

/// How long a code may be claimed.
pub const VALID: Duration = Duration::from_secs(15 * 60);

struct Pending {
    npc: Uuid,
    from: Uuid,
    until: Instant,
}

#[derive(Default)]
pub struct Transfers {
    pending: Mutex<HashMap<String, Pending>>,
}

impl Transfers {
    /// A code for `npc`, held by token `from`; a new one voids the previous.
    pub fn export(&self, npc: Uuid, from: Uuid) -> String {
        let mut raw = [0u8; 18];
        OsRng.fill_bytes(&mut raw);
        let code = format!("npcxfer_{}", URL_SAFE_NO_PAD.encode(raw));
        let mut all = self.pending.lock().unwrap();
        all.retain(|_, p| p.npc != npc && p.until > Instant::now());
        all.insert(code.clone(), Pending { npc, from, until: Instant::now() + VALID });
        code
    }

    /// The NPC a code hands over and the token it comes from; the code is spent.
    pub fn claim(&self, code: &str) -> Option<(Uuid, Uuid)> {
        let p = self.pending.lock().unwrap().remove(code)?;
        (p.until > Instant::now()).then_some((p.npc, p.from))
    }

    /// Put a code back after a claim that could not go through (limit, owner changed).
    pub fn restore(&self, code: String, npc: Uuid, from: Uuid) {
        self.pending.lock().unwrap().insert(code, Pending { npc, from, until: Instant::now() + VALID });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_is_claimed_once_and_a_new_one_voids_the_old() {
        let t = Transfers::default();
        let (npc, from) = (Uuid::new_v4(), Uuid::new_v4());
        let old = t.export(npc, from);
        let code = t.export(npc, from);
        assert!(t.claim(&old).is_none(), "voided");
        assert_eq!(t.claim(&code), Some((npc, from)));
        assert!(t.claim(&code).is_none(), "spent");
        assert!(t.claim("npcxfer_nope").is_none());
    }
}
