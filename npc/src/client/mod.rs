//! `npc-client` (`docs/NPC_CLIENT.md`): the brain of one NPC on its owner's
//! machine, with the owner's model and memory. Everything the NPC does or
//! perceives goes through the gateway, which holds its game session.

pub mod brain;
pub mod connect;
pub mod definition;
pub mod memory;

use std::{path::PathBuf, sync::Arc, time::Duration};

use tracing::warn;

use crate::{
    error::{NpcError, Result},
    events::EventSink,
    llm::{LlmRuntime, LlmSettings},
};

const RETRY: Duration = Duration::from_secs(5);

pub struct ClientConfig {
    pub llm: LlmSettings,
    /// Tried in order: `https://` (WebTransport), `ws(s)://`.
    pub gateway_urls: Vec<String>,
    /// Accept any certificate on WebTransport (development only).
    pub wt_insecure: bool,
    pub key: String,
    pub memory_path: PathBuf,
}

/// Play the NPC until the gateway turns it away for good.
pub async fn run(cfg: ClientConfig, def: definition::Definition) -> Result<()> {
    let memory = Arc::new(memory::LocalMemory::open(cfg.memory_path.clone())?);
    let llm = LlmRuntime::from_settings(
        &cfg.llm,
        Some(Arc::clone(&memory) as Arc<dyn crate::llm::MemoryStore>),
        EventSink::log(),
        // No player API: a player's NPC has no economy (NPC_GATEWAY §2).
        None,
    );
    let brain = brain::Brain { def, memory, llm };
    loop {
        for url in &cfg.gateway_urls {
            match connect::open(url, &cfg).await {
                Ok(link) => {
                    if let brain::End::Refused(reason) = brain.run(link, &cfg.key).await {
                        return Err(NpcError::Forbidden(reason));
                    }
                    warn!(%url, "gateway lost");
                    break;
                }
                Err(e) => warn!(%url, error = %e, "gateway unreachable"),
            }
        }
        tokio::time::sleep(RETRY).await;
    }
}
