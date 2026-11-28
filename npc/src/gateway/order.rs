//! Moderator orders (`NPC_GATEWAY.md` §5, §6.2, §8): a closed catalogue, one
//! vocabulary shared with the LLM tools (`go_to_place`, `stop`).

use serde::{Deserialize, Serialize};

use super::Role;
use crate::horizon::messages::Vec3;

/// Longest an order may hold an NPC in place.
pub const MAX_HOLD_S: u64 = 3600;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OrderKind {
    Quiet { duration_s: Option<u64> },
    Unquiet,
    GoToPlace { place_id: String, hold_s: Option<u64> },
    GoToPosition { position: Vec3, #[serde(default)] frame: Option<String>, hold_s: Option<u64> },
    GoHome { hold_s: Option<u64> },
    Stop,
    Forget { memory_id: Option<String> },
    Kick,
    Quarantine,
    BanWorker,
    /// A game master's scenario, relayed to the NPC's client: a dialogue tree
    /// (`yaml`, added for the session, or replacing its namesake) and/or one of
    /// its dialogues opened for a player (`open`, `player`).
    Dialogue {
        #[serde(default)]
        yaml: Option<String>,
        #[serde(default)]
        open: Option<String>,
        #[serde(default)]
        player: Option<String>,
    },
}

impl OrderKind {
    /// Stable name, also the suffix of the audit event (`mod_<name>`).
    pub fn name(&self) -> &'static str {
        match self {
            Self::Quiet { .. } => "quiet",
            Self::Unquiet => "unquiet",
            Self::GoToPlace { .. } | Self::GoToPosition { .. } | Self::GoHome { .. } => "move",
            Self::Stop => "stop",
            Self::Forget { .. } => "forget",
            Self::Kick => "kick",
            Self::Quarantine => "quarantine",
            Self::BanWorker => "ban_worker",
            Self::Dialogue { .. } => "dialogue",
        }
    }

    /// Seconds to stay once arrived, for a movement order.
    pub fn hold_s(&self) -> Option<u64> {
        match self {
            Self::GoToPlace { hold_s, .. } | Self::GoToPosition { hold_s, .. } | Self::GoHome { hold_s } => *hold_s,
            _ => None,
        }
    }

    pub fn is_movement(&self) -> bool {
        matches!(self.name(), "move" | "stop")
    }

    pub fn is_sanction(&self) -> bool {
        matches!(self, Self::Kick | Self::Quarantine | Self::BanWorker)
    }

    /// Minimum role (§5): moderators may mute, move, kick and quarantine;
    /// banning a worker is admin-only.
    pub fn min_role(&self) -> Role {
        match self {
            Self::BanWorker => Role::Admin,
            _ => Role::Moderator,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Order {
    pub order_id: String,
    #[serde(flatten)]
    pub kind: OrderKind,
    pub moderator: String,
    pub reason: Option<String>,
    /// Epoch seconds after which the order is void.
    pub expires_at: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OrderError {
    Forbidden,
    /// Sanctions need a reason (§10).
    ReasonRequired,
    UnknownPlace(String),
    OutOfBounds,
    NotFinite,
}

/// What the server knows, to validate a destination.
pub trait WorldCheck {
    fn place_known(&self, place_id: &str) -> bool;
    fn in_bounds(&self, p: &Vec3, frame: Option<&str>) -> bool;
}

/// Authorise and validate an order before it reaches an NPC.
pub fn validate(order: &Order, role: Role, world: &dyn WorldCheck) -> Result<(), OrderError> {
    if order.kind.min_role() == Role::Admin && role != Role::Admin {
        return Err(OrderError::Forbidden);
    }
    let has_reason = order.reason.as_deref().is_some_and(|r| !r.trim().is_empty());
    if order.kind.is_sanction() && !has_reason {
        return Err(OrderError::ReasonRequired);
    }
    match &order.kind {
        OrderKind::GoToPlace { place_id, .. } if !world.place_known(place_id) => {
            Err(OrderError::UnknownPlace(place_id.clone()))
        }
        OrderKind::GoToPosition { position: p, frame, .. } => {
            if !(p.x.is_finite() && p.y.is_finite() && p.z.is_finite()) {
                Err(OrderError::NotFinite)
            } else if !world.in_bounds(p, frame.as_deref()) {
                Err(OrderError::OutOfBounds)
            } else {
                Ok(())
            }
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct W;
    impl WorldCheck for W {
        fn place_known(&self, id: &str) -> bool {
            id == "bar"
        }
        fn in_bounds(&self, p: &Vec3, _frame: Option<&str>) -> bool {
            p.x.abs() < 1000.0 && p.z.abs() < 1000.0
        }
    }

    fn order(kind: OrderKind, reason: Option<&str>) -> Order {
        Order {
            order_id: "o1".into(),
            kind,
            moderator: "m".into(),
            reason: reason.map(str::to_string),
            expires_at: None,
        }
    }

    #[test]
    fn destinations_are_validated() {
        let ok = order(OrderKind::GoToPlace { place_id: "bar".into(), hold_s: None }, None);
        assert_eq!(validate(&ok, Role::Moderator, &W), Ok(()));
        let bad = order(OrderKind::GoToPlace { place_id: "x".into(), hold_s: None }, None);
        assert_eq!(validate(&bad, Role::Moderator, &W), Err(OrderError::UnknownPlace("x".into())));
        let far = order(
            OrderKind::GoToPosition { position: Vec3 { x: 5e6, y: 0.0, z: 0.0 }, frame: None, hold_s: None },
            None,
        );
        assert_eq!(validate(&far, Role::Admin, &W), Err(OrderError::OutOfBounds));
        let nan = order(
            OrderKind::GoToPosition { position: Vec3 { x: f64::NAN, y: 0.0, z: 0.0 }, frame: None, hold_s: None },
            None,
        );
        assert_eq!(validate(&nan, Role::Admin, &W), Err(OrderError::NotFinite));
    }

    #[test]
    fn sanctions_need_a_reason_and_the_right_role() {
        assert_eq!(
            validate(&order(OrderKind::Kick, None), Role::Moderator, &W),
            Err(OrderError::ReasonRequired)
        );
        assert_eq!(validate(&order(OrderKind::Kick, Some("abus")), Role::Moderator, &W), Ok(()));
        assert_eq!(
            validate(&order(OrderKind::BanWorker, Some("abus")), Role::Moderator, &W),
            Err(OrderError::Forbidden)
        );
        assert_eq!(validate(&order(OrderKind::BanWorker, Some("abus")), Role::Admin, &W), Ok(()));
    }

    #[test]
    fn wire_format_is_flat_and_round_trips() {
        let o = order(OrderKind::GoToPlace { place_id: "bar".into(), hold_s: Some(30) }, Some("r"));
        let v = serde_json::to_value(&o).unwrap();
        assert_eq!(v["kind"], "go_to_place");
        assert_eq!(v["place_id"], "bar");
        assert_eq!(v["order_id"], "o1");
        assert_eq!(serde_json::from_value::<Order>(v).unwrap(), o);
    }
}
