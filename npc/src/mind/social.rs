//! Two NPCs of one client talking together (`docs/NPC_CERVEAU.md`): the one who
//! goes to meet the other leaves it an invitation; the other's mind senses it
//! (`invited`) and may stop to answer (`meet: invitant`). Nothing leaves the
//! client: an NPC another client plays never sees the invitation.

use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

/// An invitation not taken up within this lapses.
pub const LAPSE: Duration = Duration::from_secs(60);
/// Whom an invitation designates, in a step (`meet: inviter`).
pub const INVITER: &str = "inviter";
/// In the NPC's state: whom its model is to open a conversation with
/// (`llm_turn`), removed once it has.
pub const OPEN_KEY: &str = "chat:open";
/// In place of who it is for: the model could not, a written line is said.
pub const OPEN_FAILED: serde_json::Value = serde_json::Value::Bool(false);

#[derive(Debug, Clone, PartialEq)]
pub struct Invite {
    pub from: String,
    pub at: Instant,
    /// Taken up: the invited NPC is on its way, or talking.
    pub accepted: bool,
}

/// Who invited whom, among the NPCs of one client.
#[derive(Debug, Default)]
pub struct Social {
    /// By the invited NPC's id.
    invites: Mutex<HashMap<String, Invite>>,
}

impl Social {
    pub fn invite(&self, from: &str, to: &str) {
        if from != to {
            self.invites
                .lock()
                .unwrap()
                .insert(to.to_string(), Invite { from: from.to_string(), at: Instant::now(), accepted: false });
        }
    }

    /// The invitation for `me`, waiting or taken up, if any.
    pub fn invitation(&self, me: &str) -> Option<Invite> {
        let mut all = self.invites.lock().unwrap();
        all.retain(|_, i| i.at.elapsed() < LAPSE);
        all.get(me).cloned()
    }

    /// `me` takes it up: whom to join. It holds until the talk is over.
    pub fn accept(&self, me: &str) -> Option<String> {
        self.invitation(me)?;
        let mut all = self.invites.lock().unwrap();
        let i = all.get_mut(me)?;
        i.accepted = true;
        i.at = Instant::now();
        Some(i.from.clone())
    }

    /// The talk is over: `me` is free.
    pub fn finish(&self, me: &str) {
        self.invites.lock().unwrap().remove(me);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_invitation_waits_for_its_npc_once() {
        let s = Social::default();
        s.invite("a", "a");
        assert!(s.invitation("a").is_none(), "not oneself");
        s.invite("a", "b");
        assert_eq!(s.invitation("b").unwrap().from, "a");
        assert!(s.invitation("c").is_none());
        assert_eq!(s.accept("b").as_deref(), Some("a"));
        assert!(s.invitation("b").is_some_and(|i| i.accepted), "held while they talk");
        s.finish("b");
        assert!(s.invitation("b").is_none() && s.accept("b").is_none(), "over");
    }
}
