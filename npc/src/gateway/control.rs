//! Wire messages between the gateway and a client (`NPC_GATEWAY.md` §8), JSON.
//! The same types serve the gateway (server) and `npc-client`, so the
//! protocol has a single definition.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    act::Act,
    link::Lossy,
    order::Order,
    skill::Skill,
    view::{Delta, Motion},
};

/// Bumped on any incompatible change.
pub const PROTOCOL_VERSION: u32 = 7;
/// The oldest protocol the gateway still speaks: a change that only adds (a message, an
/// optional field) leaves it where it is, so the players' clients are not cut off at once;
/// raise it only when an old client could no longer be served.
pub const MIN_PROTOCOL_VERSION: u32 = 7;

/// Largest frame either side accepts. A view is cut into deltas well under it
/// (`view::DELTA_BUDGET`).
pub const MAX_FRAME: usize = 256 * 1024;

/// Capability a client announces on its management channel when it reads a
/// `Roster` sent in several messages (`more`).
pub const ROSTER_PAGES: &str = "roster_pages";

/// Longest free text accepted in `report` / `state` (bounded, §8).
pub const MAX_TEXT: usize = 2000;

/// No `Debug`: `Hello` carries the key.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMessage {
    /// First message: a gateway token's key, and which of its NPCs this channel
    /// plays. Without one, the answer is the token's `Roster`, and the channel
    /// then serves `Declare`, `Release`, `Export` and `Claim` until the client
    /// closes it.
    Hello {
        version: String,
        protocol: u32,
        capabilities: Vec<String>,
        key: String,
        npc: Option<Uuid>,
    },
    State {
        action: Option<String>,
        muted: bool,
        last_say: Option<String>,
        model_latency_ms: Option<u64>,
        /// Where the NPC is in its day (`at_work`, `going_home`…).
        #[serde(default)]
        status: Option<String>,
    },
    Act {
        act_id: u64,
        act: Act,
    },
    /// Answered by `ActResult` once over.
    Skill {
        act_id: u64,
        skill: Skill,
    },
    Cancel {
        act_id: u64,
    },
    Ack {
        order_id: String,
        result: AckResult,
    },
    Report {
        event: String,
        detail: Option<String>,
    },
    QueryResult {
        query_id: String,
        data: serde_json::Value,
        next_page: Option<String>,
    },
    /// One of the game's services, as the NPC (`gateway::services`); answered
    /// by `CallResult`, several may be under way.
    Call {
        call_id: u64,
        call: super::services::ServiceCall,
    },
    /// A new NPC for this token, within its limit (`npc::provision`).
    Declare {
        request_id: u64,
        declaration: crate::npc::provision::Declaration,
    },
    /// Whether a new NPC could be declared under this name (no NPC of the game
    /// has it): answered by `Answer`, `conflict` if taken, `bad_request` if not
    /// a first and a last name. Nothing is kept.
    NameFree {
        request_id: u64,
        first_name: String,
        last_name: String,
    },
    /// A name free in the whole game, drawn like a generated NPC's: answered by
    /// `Answer`, the name in `code`. Nothing is kept.
    SuggestName {
        request_id: u64,
    },
    /// Rename one of its NPCs in game (its history kept, its moderation following
    /// it; once a day): answered by `Answer` with the NPC as now named.
    Rename {
        request_id: u64,
        npc: Uuid,
        first_name: String,
        last_name: String,
    },
    /// Let one of its NPCs go for good (its account is deleted).
    Release {
        request_id: u64,
        npc: Uuid,
    },
    /// Hand one of its NPCs to another client: a code, valid a while, that
    /// the other client claims. Its data travel between the clients.
    Export {
        request_id: u64,
        npc: Uuid,
    },
    /// Take an NPC another client exported.
    Claim {
        request_id: u64,
        code: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
    /// Final: coming back will not help.
    Refused {
        reason: String,
    },
    /// The NPCs this token holds, and how many at most. In several messages when
    /// one would pass [`MAX_FRAME`]: `more` says another follows.
    Roster {
        npcs: Vec<RosterNpc>,
        max_npcs: u32,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        more: bool,
    },
    /// To `Declare`, `Release`, `Export`, `Claim`: the NPC concerned, the
    /// transfer code, or why not (`refusal`: `bad_request`, `not_found`,
    /// `conflict`, `forbidden`, `unavailable`).
    Answer {
        request_id: u64,
        npc: Option<RosterNpc>,
        code: Option<String>,
        error: Option<String>,
        #[serde(default)]
        refusal: Option<String>,
    },
    /// What time it is where the NPC lives. What to do of it is its client's.
    Clock(GameClock),
    /// In game as this player. Sent again whenever the session restarts: what
    /// was seen before is void.
    /// `vehicles`: vehicle skills are granted.
    Welcome {
        player_id: String,
        vehicles: bool,
        /// The newest client the gateway's owner announces (`NPC_CLIENT_LATEST`), so the
        /// client can tell its player an update exists. Absent: nothing announced.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        latest_client: Option<String>,
    },
    /// The game session is gone; the gateway is bringing it back.
    OutOfGame,
    /// `held`: a moderator drives the NPC, acts are refused. Repeated as a
    /// heartbeat.
    Status {
        silenced: bool,
        held: bool,
    },
    View(Delta),
    Motion(Motion),
    /// `status`: the service's HTTP status; `error`: refused or unreachable.
    CallResult {
        call_id: u64,
        status: u16,
        body: Option<serde_json::Value>,
        error: Option<String>,
    },
    /// Another NPC, near, comes to talk to this one (`Act::Invite`).
    Invited {
        from: String,
    },
    /// `outcome`: what a skill came to; absent when it failed.
    ActResult {
        act_id: u64,
        refused: Option<String>,
        outcome: Option<serde_json::Value>,
    },
    Order(Order),
    Query {
        query_id: String,
        #[serde(flatten)]
        kind: QueryKind,
        page: Option<String>,
        moderator: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RosterNpc {
    pub id: Uuid,
    pub name: String,
    pub clock: GameClock,
    /// It may be in game now (global switch on, not barred by moderation).
    #[serde(default = "yes")]
    pub may_play: bool,
}

fn yes() -> bool {
    true
}

/// Planetary time, and how to carry it on.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GameClock {
    /// Day of the rota, from 0.
    pub day: u32,
    pub hour: f64,
    /// Hours in a day.
    pub rotation_h: f64,
    pub rota_days: u32,
    /// Planetary seconds per real second.
    pub rate: f64,
}

impl GameClock {
    pub fn read(c: &crate::clock::PlanetClock) -> Self {
        let t = c.now();
        Self { day: t.day, hour: t.hour_f, rotation_h: c.rotation_h(), rota_days: c.rota_days(), rate: c.rate() }
    }
}

/// `npcs` in as many `Roster` messages as [`MAX_FRAME`] asks for: one, nearly always.
pub fn roster_pages(npcs: Vec<RosterNpc>, max_npcs: u32) -> Vec<ServerMessage> {
    // What a message holds besides its NPCs.
    const ENVELOPE: usize = 1024;
    let mut pages = vec![Vec::new()];
    let mut size = ENVELOPE;
    for npc in npcs {
        let n = serde_json::to_string(&npc).map_or(0, |s| s.len() + 1);
        if size + n > MAX_FRAME {
            pages.push(Vec::new());
            size = ENVELOPE;
        }
        size += n;
        pages.last_mut().expect("never empty").push(npc);
    }
    let last = pages.len() - 1;
    pages.into_iter().enumerate().map(|(i, npcs)| ServerMessage::Roster { npcs, max_npcs, more: i < last }).collect()
}

impl Lossy for ClientMessage {
    fn lossy(&self) -> bool {
        false
    }
}

impl Lossy for ServerMessage {
    fn lossy(&self) -> bool {
        matches!(self, Self::Motion(_))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum QueryKind {
    #[serde(rename = "memory.list")]
    MemoryList { filter: Option<String> },
    #[serde(rename = "memory.get")]
    MemoryGet { memory_id: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AckResult {
    /// Under way: a final result follows.
    Accepted,
    Done,
    Failed,
    Refused,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HelloError {
    /// Client speaks another protocol major: refused outright (§3 of NPC_CLIENT).
    IncompatibleProtocol { client: u32, server: u32 },
}

/// Gate on the first message of a connection.
pub fn check_hello(msg: &ClientMessage) -> Result<(), HelloError> {
    match msg {
        ClientMessage::Hello { protocol, .. } if (MIN_PROTOCOL_VERSION..=PROTOCOL_VERSION).contains(protocol) => Ok(()),
        ClientMessage::Hello { protocol, .. } => {
            Err(HelloError::IncompatibleProtocol { client: *protocol, server: PROTOCOL_VERSION })
        }
        // Anything but `hello` first is a protocol violation.
        _ => Err(HelloError::IncompatibleProtocol { client: 0, server: PROTOCOL_VERSION }),
    }
}

/// Truncate free text to [`MAX_TEXT`] characters (never panics on UTF-8).
pub fn bound_text(s: &str) -> String {
    s.chars().take(MAX_TEXT).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gateway::order::OrderKind;

    #[test]
    fn welcome_may_announce_a_newer_client_and_an_old_gateway_says_nothing() {
        let old = serde_json::json!({ "type": "welcome", "player_id": "p", "vehicles": true });
        assert!(matches!(
            serde_json::from_value::<ServerMessage>(old).unwrap(),
            ServerMessage::Welcome { latest_client: None, .. }
        ));
        let plain = ServerMessage::Welcome { player_id: "p".into(), vehicles: true, latest_client: None };
        assert!(
            serde_json::to_value(&plain).unwrap().get("latest_client").is_none(),
            "nothing sent when nothing announced"
        );
        let news =
            ServerMessage::Welcome { player_id: "p".into(), vehicles: true, latest_client: Some("1.2.0".into()) };
        assert_eq!(serde_json::to_value(&news).unwrap()["latest_client"], "1.2.0");
    }

    #[test]
    fn a_roster_too_large_for_one_frame_is_cut_and_a_small_one_is_as_before() {
        let clock = GameClock { day: 3, hour: 12.123_456_789, rotation_h: 27.5, rota_days: 7, rate: 1.0 };
        let npc = |i: usize| RosterNpc { id: Uuid::new_v4(), name: format!("Prénom Nom-{i}"), clock, may_play: true };
        let npcs: Vec<RosterNpc> = (0..2500).map(npc).collect();
        let whole = ServerMessage::Roster { npcs: npcs.clone(), max_npcs: 500, more: false };
        assert!(serde_json::to_string(&whole).unwrap().len() > MAX_FRAME, "the case at hand");

        let pages = roster_pages(npcs.clone(), 500);
        let mut got = Vec::new();
        for (i, p) in pages.iter().enumerate() {
            assert!(serde_json::to_string(p).unwrap().len() <= MAX_FRAME);
            let ServerMessage::Roster { npcs, max_npcs: 500, more } = p else { panic!() };
            assert_eq!(*more, i + 1 < pages.len());
            got.extend(npcs.clone());
        }
        assert_eq!(got, npcs, "all of them, in order");

        // One message, and nothing in it an older client does not know.
        for few in [Vec::new(), npcs[..500].to_vec()] {
            let one = roster_pages(few, 500);
            assert_eq!(one.len(), 1);
            assert!(serde_json::to_value(&one[0]).unwrap().get("more").is_none());
        }
        let old = serde_json::json!({ "type": "roster", "npcs": [], "max_npcs": 3 });
        assert!(matches!(serde_json::from_value(old).unwrap(), ServerMessage::Roster { more: false, .. }));
    }

    #[test]
    fn hello_round_trips_and_is_gated_on_protocol() {
        let h = ClientMessage::Hello {
            version: "0.1".into(),
            protocol: PROTOCOL_VERSION,
            capabilities: vec!["llm".into()],
            key: "k".into(),
            npc: None,
        };
        let v = serde_json::to_value(&h).unwrap();
        assert_eq!(v["type"], "hello");
        assert!(serde_json::from_value::<ClientMessage>(v).unwrap() == h);
        assert!(check_hello(&h).is_ok());
        let old = ClientMessage::Hello {
            version: "0".into(),
            protocol: 0,
            capabilities: vec![],
            key: String::new(),
            npc: None,
        };
        assert!(check_hello(&old).is_err());
        let ahead = ClientMessage::Hello {
            version: "9".into(),
            protocol: PROTOCOL_VERSION + 1,
            capabilities: vec![],
            key: String::new(),
            npc: None,
        };
        assert!(check_hello(&ahead).is_err(), "a client from the future is not served");
        assert!(check_hello(&ClientMessage::Report { event: "x".into(), detail: None }).is_err());
    }

    #[test]
    fn a_name_is_asked_of_the_gateway_on_the_management_channel() {
        let m = ClientMessage::NameFree { request_id: 7, first_name: "Hugo".into(), last_name: "Marest".into() };
        let v = serde_json::to_value(&m).unwrap();
        assert_eq!(
            v,
            serde_json::json!({ "type": "name_free", "request_id": 7, "first_name": "Hugo", "last_name": "Marest" })
        );
        assert!(serde_json::from_value::<ClientMessage>(v).unwrap() == m);
    }

    #[test]
    fn a_name_is_proposed_by_the_gateway_on_the_management_channel() {
        let m = ClientMessage::SuggestName { request_id: 3 };
        let v = serde_json::to_value(&m).unwrap();
        assert_eq!(v, serde_json::json!({ "type": "suggest_name", "request_id": 3 }));
        assert!(serde_json::from_value::<ClientMessage>(v).unwrap() == m);
    }

    #[test]
    fn order_and_query_have_the_documented_shape() {
        let m = ServerMessage::Order(Order {
            order_id: "o9".into(),
            kind: OrderKind::Stop,
            moderator: "m".into(),
            reason: None,
            expires_at: Some(10),
        });
        let v = serde_json::to_value(&m).unwrap();
        assert_eq!((v["type"].as_str(), v["kind"].as_str()), (Some("order"), Some("stop")));
        assert_eq!(serde_json::from_value::<ServerMessage>(v).unwrap(), m);

        let q = ServerMessage::Query {
            query_id: "q1".into(),
            kind: QueryKind::MemoryGet { memory_id: "42".into() },
            page: None,
            moderator: "m".into(),
        };
        let v = serde_json::to_value(&q).unwrap();
        assert_eq!(v["kind"], "memory.get");
        assert_eq!(serde_json::from_value::<ServerMessage>(v).unwrap(), q);
    }

    #[test]
    fn free_text_is_bounded() {
        let long = "é".repeat(MAX_TEXT + 50);
        assert_eq!(bound_text(&long).chars().count(), MAX_TEXT);
    }
}
