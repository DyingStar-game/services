//! What one NPC's runtime shares with the gateway. Lives outside the Horizon
//! session, so a silence survives a reconnect.

use std::sync::{
    Mutex, RwLock,
    atomic::{AtomicBool, Ordering},
};

use tokio::sync::oneshot;

use super::{
    Role,
    mute::{Mute, MuteError, MuteState},
    now_s,
    order::OrderKind,
};

/// How a movement order ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MoveOutcome {
    Done,
    Failed(String),
    Refused(String),
}

/// A movement order waiting for its runtime. Dropping `done` unanswered means
/// the order was superseded or the session was lost.
pub struct Command {
    pub kind: OrderKind,
    pub done: oneshot::Sender<MoveOutcome>,
}

#[derive(Default)]
pub struct Moderation {
    mute: RwLock<MuteState>,
    command: Mutex<Option<Command>>,
    /// `npc-client` only: the control channel has been down past the grace delay.
    channel_lost: AtomicBool,
}

impl Moderation {
    pub fn with_mute(mute: Option<Mute>) -> Self {
        Self { mute: RwLock::new(MuteState::restored(mute)), ..Default::default() }
    }

    /// May this NPC not speak right now?
    pub fn is_silenced(&self) -> bool {
        self.channel_lost.load(Ordering::Relaxed) || self.mute.read().unwrap().is_muted(now_s())
    }

    pub fn channel_lost(&self) -> bool {
        self.channel_lost.load(Ordering::Relaxed)
    }

    pub fn set_channel_lost(&self, lost: bool) {
        self.channel_lost.store(lost, Ordering::Relaxed);
    }

    pub fn quiet(
        &self,
        role: Role,
        by: &str,
        reason: Option<&str>,
        duration_s: Option<u64>,
    ) -> Result<Mute, MuteError> {
        self.mute.write().unwrap().quiet(now_s(), role, by, reason, duration_s, super::mute::MODERATOR_MAX_MUTE_S)
    }

    pub fn set_mute(&self, mute: Option<Mute>) {
        *self.mute.write().unwrap() = MuteState::restored(mute);
    }

    pub fn active_mute(&self) -> Option<Mute> {
        self.mute.read().unwrap().active(now_s()).cloned()
    }

    /// Queue a movement order; the last one wins.
    pub fn command(&self, kind: OrderKind) -> oneshot::Receiver<MoveOutcome> {
        let (done, rx) = oneshot::channel();
        *self.command.lock().unwrap() = Some(Command { kind, done });
        rx
    }

    pub fn take_command(&self) -> Option<Command> {
        self.command.lock().unwrap().take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_last_command_wins_and_the_first_is_told() {
        let m = Moderation::default();
        let first = m.command(OrderKind::Stop);
        let second = m.command(OrderKind::GoHome { hold_s: None });
        assert!(first.await.is_err(), "superseded");
        let c = m.take_command().unwrap();
        assert_eq!(c.kind, OrderKind::GoHome { hold_s: None });
        c.done.send(MoveOutcome::Done).unwrap();
        assert_eq!(second.await, Ok(MoveOutcome::Done));
        assert!(m.take_command().is_none());
    }

    #[test]
    fn losing_the_control_channel_silences_without_touching_the_mute() {
        let m = Moderation::default();
        assert!(!m.is_silenced());
        m.set_channel_lost(true);
        assert!(m.is_silenced() && m.active_mute().is_none());
        m.set_channel_lost(false);
        assert!(!m.is_silenced());
    }
}
