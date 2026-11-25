//! NPC Gateway — moderation portal (`docs/NPC_GATEWAY.md`).
//!
//! - [`mute`]    — the `quiet` flag (§6.1): who muted, until when, why.
//! - [`order`]   — moderator orders and their validation (§5, §6.2, §8).
//! - [`slot`]    — what one NPC runtime shares with the gateway.
//! - [`exec`]    — moving an NPC on order, above every other behaviour (§7).
//! - [`control`] — wire messages of the control channel (§8).
//! - [`remote`]  — server side of that channel, registry of remote NPCs.
//! - [`audit`]   — nominative audit events `mod_*` (§10).
//!
//! `slot`, `exec`, `order`, `mute` and `control` are shared with `npc-client`.

pub mod audit;
pub mod control;
pub mod exec;
pub mod mute;
pub mod order;
pub mod remote;
pub mod slot;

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
