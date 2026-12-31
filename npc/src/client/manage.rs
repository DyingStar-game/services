//! The client's management channel to the gateway (`docs/NPC_GATEWAY.md`):
//! its token's NPCs, and its requests on them. A client declares the NPCs it
//! plays, lets them go, and hands them to other clients.

use std::time::Duration;

use tokio::time;
use uuid::Uuid;

use super::ClientConfig;
use crate::{
    error::{NpcError, Result},
    gateway::{
        control::{ClientMessage, RosterNpc, ServerMessage, PROTOCOL_VERSION, ROSTER_PAGES},
        link::Link,
    },
    npc::provision::Declaration,
};

const TIMEOUT: Duration = Duration::from_secs(10);
/// Creating an account takes the gateway a while.
const DECLARE_TIMEOUT: Duration = Duration::from_secs(30);

pub struct Manager {
    link: Link<ServerMessage, ClientMessage>,
    next: u64,
    /// The token's NPCs when the channel opened.
    pub npcs: Vec<RosterNpc>,
    /// How many it may hold.
    pub max: u32,
}

fn lost() -> NpcError {
    NpcError::WebSocket("no answer from the gateway".into())
}

impl Manager {
    pub async fn open(cfg: &ClientConfig) -> Result<Self> {
        let mut link = super::open(cfg).await?;
        let hello = ClientMessage::Hello {
            version: env!("CARGO_PKG_VERSION").into(),
            protocol: PROTOCOL_VERSION,
            capabilities: vec![ROSTER_PAGES.into()],
            key: cfg.key.clone(),
            npc: None,
        };
        link.tx.send(hello).await.map_err(|_| lost())?;
        // All of it or nothing: an NPC missing from the list is one the client forgets.
        let mut held = Vec::new();
        loop {
            match time::timeout(TIMEOUT, link.rx.recv()).await {
                Ok(Some(ServerMessage::Roster { npcs, max_npcs, more })) => {
                    held.extend(npcs);
                    if !more {
                        return Ok(Self { link, next: 0, npcs: held, max: max_npcs });
                    }
                }
                Ok(Some(ServerMessage::Refused { reason })) => return Err(NpcError::Forbidden(reason)),
                _ => return Err(lost()),
            }
        }
    }

    async fn ask(
        &mut self,
        wait: Duration,
        make: impl FnOnce(u64) -> ClientMessage,
    ) -> Result<(Option<RosterNpc>, Option<String>)> {
        self.next += 1;
        let id = self.next;
        self.link.tx.send(make(id)).await.map_err(|_| lost())?;
        loop {
            match time::timeout(wait, self.link.rx.recv()).await {
                Ok(Some(ServerMessage::Answer { request_id, npc, code, error, refusal })) if request_id == id => {
                    return match error {
                        None => Ok((npc, code)),
                        Some(e) => Err(match refusal.as_deref() {
                            Some("bad_request") => NpcError::BadRequest(e),
                            Some("not_found") => NpcError::NotFound(e),
                            Some("conflict") => NpcError::Conflict(e),
                            Some("forbidden") => NpcError::Forbidden(e),
                            _ => NpcError::upstream("gateway", 503, e),
                        }),
                    };
                }
                Ok(Some(ServerMessage::Answer { .. })) => continue,
                Ok(Some(ServerMessage::Refused { reason })) => return Err(NpcError::Forbidden(reason)),
                _ => return Err(lost()),
            }
        }
    }

    /// A new NPC for this client's token.
    pub async fn declare(&mut self, declaration: Declaration) -> Result<RosterNpc> {
        let (npc, _) =
            self.ask(DECLARE_TIMEOUT, |request_id| ClientMessage::Declare { request_id, declaration }).await?;
        npc.ok_or_else(lost)
    }

    /// Whether an NPC could be declared under `name` in game (`Prénom Nom`): `Ok`
    /// free, `Conflict` taken, `BadRequest` not a first and a last name.
    pub async fn name_free(&mut self, name: &str) -> Result<()> {
        let (Some(first_name), Some(last_name)) = split_name(name) else {
            return Err(NpcError::BadRequest("a first and a last name".into()));
        };
        self.ask(TIMEOUT, |request_id| ClientMessage::NameFree { request_id, first_name, last_name }).await.map(|_| ())
    }

    /// A name free in the whole game, to propose (`Prénom Nom`).
    pub async fn suggest_name(&mut self) -> Result<String> {
        let (_, name) = self.ask(TIMEOUT, |request_id| ClientMessage::SuggestName { request_id }).await?;
        name.ok_or_else(lost)
    }

    /// Rename one of its NPCs in game (`Prénom Nom`).
    pub async fn rename(&mut self, npc: Uuid, name: &str) -> Result<RosterNpc> {
        let (Some(first_name), Some(last_name)) = split_name(name) else {
            return Err(NpcError::BadRequest("a first and a last name".into()));
        };
        let (npc, _) = self
            .ask(DECLARE_TIMEOUT, |request_id| ClientMessage::Rename { request_id, npc, first_name, last_name })
            .await?;
        npc.ok_or_else(lost)
    }

    /// Let one of its NPCs go for good.
    pub async fn release(&mut self, npc: Uuid) -> Result<()> {
        self.ask(DECLARE_TIMEOUT, |request_id| ClientMessage::Release { request_id, npc }).await.map(|_| ())
    }

    /// A code another client claims the NPC with.
    pub async fn export(&mut self, npc: Uuid) -> Result<String> {
        let (_, code) = self.ask(TIMEOUT, |request_id| ClientMessage::Export { request_id, npc }).await?;
        code.ok_or_else(lost)
    }

    /// Take an NPC another client exported.
    pub async fn claim(&mut self, code: &str) -> Result<RosterNpc> {
        let code = code.to_string();
        let (npc, _) = self.ask(TIMEOUT, |request_id| ClientMessage::Claim { request_id, code }).await?;
        npc.ok_or_else(lost)
    }
}

/// `"Zoé Vernier"` → (`Zoé`, `Vernier`); one word only → no names (generated).
pub fn split_name(name: &str) -> (Option<String>, Option<String>) {
    let name = name.trim();
    match name.split_once(' ') {
        Some((f, l)) if !f.trim().is_empty() && !l.trim().is_empty() => (Some(f.trim().into()), Some(l.trim().into())),
        _ => (None, None),
    }
}

/// The next name of a numbered definition (`Parleur A`… `Z`, `AA`…) that is not `taken`. Letters: the gateway takes no
/// digit in a name.
pub fn numbered_name(first: &str, taken: impl Fn(&str) -> bool) -> (String, String) {
    let letters = |mut n: usize| {
        let mut s = Vec::new();
        loop {
            s.insert(0, b'A' + (n % 26) as u8);
            n /= 26;
            if n == 0 {
                return String::from_utf8(s).expect("ascii");
            }
            n -= 1;
        }
    };
    let last = (0..).map(letters).find(|l| !taken(&format!("{first} {l}"))).expect("endless");
    (first.to_string(), last)
}

#[cfg(test)]
mod tests {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;

    use super::*;
    use crate::gateway::control::{roster_pages, GameClock};

    /// A gateway that answers one `Hello` with `pages`, then hangs up.
    async fn answering(pages: Vec<ServerMessage>) -> Result<Manager> {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/gateway/control", l.local_addr().unwrap());
        tokio::spawn(async move {
            let mut ws = tokio_tungstenite::accept_async(l.accept().await.unwrap().0).await.unwrap();
            let hello = ws.next().await.unwrap().unwrap().into_text().unwrap();
            let ClientMessage::Hello { capabilities, .. } = serde_json::from_str(&hello).unwrap() else { panic!() };
            assert!(capabilities.iter().any(|c| c == ROSTER_PAGES));
            for p in pages {
                ws.send(Message::Text(serde_json::to_string(&p).unwrap())).await.unwrap();
            }
            let _ = ws.close(None).await;
        });
        Manager::open(&ClientConfig::reaching(vec![url], "k".into(), false)).await
    }

    #[tokio::test]
    async fn a_roster_in_several_messages_is_read_whole_or_not_at_all() {
        let clock = GameClock { day: 0, hour: 1.0, rotation_h: 24.0, rota_days: 7, rate: 1.0 };
        let npcs: Vec<RosterNpc> = (0..2500)
            .map(|i| RosterNpc { id: Uuid::new_v4(), name: format!("Prénom Nom-{i}"), clock, may_play: true })
            .collect();
        let mut pages = roster_pages(npcs.clone(), 500);
        assert!(pages.len() > 1);
        let m = answering(pages.clone()).await.unwrap();
        assert_eq!((m.npcs, m.max), (npcs, 500));
        pages.pop();
        assert!(answering(pages).await.is_err(), "cut short: no partial list");
    }

    #[test]
    fn numbered_names_take_the_first_free_letter() {
        let next = |taken: &[&str]| numbered_name("Parleur", |n| taken.contains(&n)).1;
        assert_eq!(next(&[]), "A");
        assert_eq!(next(&["Parleur A", "Parleur C"]), "B");
        let all: Vec<String> = (b'A'..=b'Z').map(|c| format!("Parleur {}", c as char)).collect();
        assert_eq!(next(&all.iter().map(String::as_str).collect::<Vec<_>>()), "AA");
    }

    #[test]
    fn a_name_splits_at_its_first_space() {
        assert_eq!(split_name(" Zoé  Vernier "), (Some("Zoé".into()), Some("Vernier".into())));
        assert_eq!(split_name("Jean de la Fontaine"), (Some("Jean".into()), Some("de la Fontaine".into())));
        assert_eq!(split_name("Zoé"), (None, None));
    }
}
