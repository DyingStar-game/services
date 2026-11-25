//! `npc-client` (`docs/NPC_CLIENT.md`): one NPC played from its owner's machine,
//! with the owner's model. For the game server it is a client like any other;
//! moderation reaches it through the gateway's control channel.

pub mod auth;
pub mod control;
pub mod definition;
pub mod memory;
pub mod session;

use std::{path::PathBuf, sync::Arc};

use tokio::sync::watch;

use crate::{
    config::Config, error::Result, events::EventSink, gateway::slot::Moderation, llm::LlmRuntime,
};

/// Settings of the client itself, beside its definition.
pub struct ClientConfig {
    /// Horizon, Keycloak and model settings, read like the service's.
    pub base: Config,
    /// `ws(s)://…/gateway/control`. `None` only with `--dev-no-gateway`.
    pub gateway_url: Option<String>,
    pub memory_path: PathBuf,
}

/// Everything the tasks of one client share.
pub struct Client {
    pub cfg: ClientConfig,
    pub def: definition::Definition,
    pub tokens: auth::Tokens,
    pub moderation: Arc<Moderation>,
    pub memory: Arc<memory::LocalMemory>,
    pub llm: Option<Arc<LlmRuntime>>,
    /// What the session is doing, for the control channel's `state`.
    pub status: watch::Sender<Option<String>>,
}

/// Run the NPC until the gateway expels it.
pub async fn run(cfg: ClientConfig, def: definition::Definition, tokens: auth::Tokens) -> Result<()> {
    let memory = Arc::new(memory::LocalMemory::open(cfg.memory_path.clone())?);
    let llm = LlmRuntime::from_settings(
        &cfg.base.llm,
        Some(Arc::clone(&memory) as Arc<dyn crate::llm::MemoryStore>),
        EventSink::log(),
        // No player API: a player's NPC has no economy (NPC_GATEWAY §2).
        None,
    );
    let moderation = Arc::new(Moderation::default());
    // Until the gateway has answered, whether this NPC is muted is unknown.
    moderation.set_channel_lost(cfg.gateway_url.is_some());
    let client = Arc::new(Client {
        cfg,
        def,
        tokens,
        moderation,
        memory,
        llm,
        status: watch::channel(None).0,
    });
    let control = async {
        match &client.cfg.gateway_url {
            Some(url) => control::run(Arc::clone(&client), url).await,
            None => {
                tracing::warn!("no gateway: development mode only");
                std::future::pending().await
            }
        }
    };
    tokio::select! {
        r = control => r,
        r = session::run(Arc::clone(&client)) => r,
    }
}
