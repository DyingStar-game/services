//! Nominative audit of interventions (`NPC_GATEWAY.md` §10): every order maps
//! to a `mod_*` event kind and a payload saying who did what, why, and how it
//! ended. Pure construction; persistence goes through the existing event sink.

use serde_json::{json, Value};

use super::order::Order;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Under way: the end is recorded too.
    Accepted,
    Done,
    Failed,
    Refused,
    /// The remote client did not acknowledge in time (§8).
    NonCooperative,
}

impl Outcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Refused => "refused",
            Self::NonCooperative => "non_cooperative",
        }
    }
}

/// `(event kind, payload)` for the audit trail of `order`.
pub fn record(order: &Order, outcome: Outcome) -> (String, Value) {
    let kind = format!("mod_{}", order.kind.name());
    let mut what = serde_json::to_value(&order.kind).unwrap_or(Value::Null);
    // A scenario's text is the game master's, not the gateway's to keep: its size only.
    if let Some(y) = what.get("yaml").and_then(Value::as_str).map(str::len) {
        what["yaml"] = json!({ "bytes": y });
    }
    let payload = json!({
        "order_id": order.order_id,
        "moderator": order.moderator,
        "reason": order.reason,
        "order": what,
        "outcome": outcome.as_str(),
    });
    (kind, payload)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gateway::order::OrderKind;

    #[test]
    fn audit_names_who_what_why_and_outcome() {
        let o = Order {
            order_id: "o1".into(),
            kind: OrderKind::GoHome { hold_s: Some(5) },
            moderator: "kc-123".into(),
            reason: Some("gêne".into()),
            expires_at: None,
        };
        let (kind, p) = record(&o, Outcome::NonCooperative);
        assert_eq!(kind, "mod_move");
        assert_eq!(p["moderator"], "kc-123");
        assert_eq!(p["reason"], "gêne");
        assert_eq!(p["outcome"], "non_cooperative");
        assert_eq!(p["order"]["kind"], "go_home");
    }

    #[test]
    fn a_scenario_is_audited_without_its_text() {
        let o = Order {
            order_id: "o2".into(),
            kind: OrderKind::Dialogue {
                yaml: Some("secret plot".into()),
                open: Some("x".into()),
                player: Some("p".into()),
            },
            moderator: "gm".into(),
            reason: None,
            expires_at: None,
        };
        let (kind, p) = record(&o, Outcome::Done);
        assert_eq!(kind, "mod_dialogue");
        assert_eq!(p["order"]["yaml"], json!({ "bytes": 11 }));
        assert_eq!(p["order"]["open"], "x");
        assert!(!p.to_string().contains("secret"));
    }
}
