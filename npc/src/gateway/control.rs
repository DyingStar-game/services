//! Control-channel wire messages (`NPC_GATEWAY.md` §8), JSON over WebSocket.
//! The same types serve the gateway (server) and `npc-client`, so the
//! protocol has a single definition.

use serde::{Deserialize, Serialize};

use super::order::Order;

/// Bumped on any incompatible change; the gateway refuses other majors.
pub const PROTOCOL_VERSION: u32 = 1;

/// Largest frame either side accepts.
pub const MAX_FRAME: usize = 64 * 1024;

/// Longest free text accepted in `report` / `state` (bounded, §8).
pub const MAX_TEXT: usize = 2000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMessage {
    Hello { version: String, protocol: u32, capabilities: Vec<String> },
    State {
        action: Option<String>,
        muted: bool,
        last_say: Option<String>,
        model_latency_ms: Option<u64>,
    },
    Ack { order_id: String, result: AckResult },
    Report { event: String, detail: Option<String> },
    QueryResult { query_id: String, data: serde_json::Value, next_page: Option<String> },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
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
        ClientMessage::Hello { protocol, .. } if *protocol == PROTOCOL_VERSION => Ok(()),
        ClientMessage::Hello { protocol, .. } => Err(HelloError::IncompatibleProtocol {
            client: *protocol,
            server: PROTOCOL_VERSION,
        }),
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
    fn hello_round_trips_and_is_gated_on_protocol() {
        let h = ClientMessage::Hello { version: "0.1".into(), protocol: 1, capabilities: vec!["llm".into()] };
        let v = serde_json::to_value(&h).unwrap();
        assert_eq!(v["type"], "hello");
        assert_eq!(serde_json::from_value::<ClientMessage>(v).unwrap(), h);
        assert!(check_hello(&h).is_ok());
        let old = ClientMessage::Hello { version: "0".into(), protocol: 0, capabilities: vec![] };
        assert!(check_hello(&old).is_err());
        assert!(check_hello(&ClientMessage::Report { event: "x".into(), detail: None }).is_err());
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
