use std::sync::Arc;

use crate::{auth::Auth, npc::manager::NpcManager};

/// Shared state of the admin API.
#[derive(Clone)]
pub struct AppState {
    pub mgr: Arc<NpcManager>,
    pub auth: Arc<Auth>,
    pub remotes: Arc<crate::gateway::remote::RemoteRegistry>,
    /// The game's services, for the clients' NPCs.
    pub relay: Arc<crate::gateway::services::Relay>,
    /// NPCs on their way from one client to another.
    pub transfers: Arc<crate::gateway::transfer::Transfers>,
}
