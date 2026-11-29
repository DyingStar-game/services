//! NPC Gateway — moderation portal (`docs/NPC_GATEWAY.md`).
//!
//! - [`mute`]    — the `quiet` flag (§6.1): who muted, until when, why.
//! - [`order`]   — moderator orders and their validation (§5, §6.2, §8).
//! - [`slot`]    — what one NPC runtime shares with the gateway.
//! - [`exec`]    — moving an NPC on order, above every other behaviour (§7).
//! - [`control`] — wire messages between the gateway and `npc-client`.
//! - [`act`]     — what a client may make its NPC do.
//! - [`skill`]   — vehicle skills, carried out by the gateway.
//! - [`gate`]    — whether an act is allowed now, asked on both sides.
//! - [`view`]    — what its NPC perceives.
//! - [`link`]    — the transports: WebSocket, WebTransport.
//! - [`body`]    — the game session of a remote NPC, held here.
//! - [`remote`]  — client connections and their registry.
//! - [`audit`]   — nominative audit events `mod_*` (§10).
//!
//! A client never holds a game token nor talks to Horizon: the service does,
//! so silence, orders and expulsion cannot be ignored by a modified client.

pub mod act;
pub mod audit;
pub mod body;
pub mod control;
pub mod exec;
pub mod gate;
pub mod link;
pub mod mute;
pub mod order;
pub mod remote;
pub mod services;
pub mod transfer;
pub mod skill;
pub mod slot;
pub mod view;

/// Roles allowed to intervene (Keycloak roles already used by `/api/admin`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Moderator,
    Admin,
}

pub fn now_s() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
