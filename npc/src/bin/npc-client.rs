//! `npc-client run|check <definition.yaml>`.

use std::path::PathBuf;

use anyhow::{Context, bail};
use npc::{
    client::{self, ClientConfig, definition::Definition},
    llm::LlmSettings,
};
use tracing_subscriber::EnvFilter;

const USAGE: &str = "usage: npc-client run|check <definition.yaml>";

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _ = dotenvy::dotenv();
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "npc=info".into()))
        .init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [cmd, path] = &args[..] else { bail!(USAGE) };

    let path = PathBuf::from(path);
    let yaml = std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let def = Definition::parse(&yaml)?;
    match cmd.as_str() {
        "check" => println!("{}: valid", path.display()),
        "run" => {
            let var = |n: &str| std::env::var(n).ok().filter(|v| !v.is_empty());
            let gateway_urls: Vec<String> = var("NPC_GATEWAY_URL")
                .context("NPC_GATEWAY_URL is not set (https://… for WebTransport, ws(s)://…; comma separated)")?
                .split(',')
                .map(|u| u.trim().to_string())
                .collect();
            if gateway_urls.iter().any(|u| u.starts_with("ws://") && !u.contains("//localhost") && !u.contains("//127.")) {
                tracing::warn!("ws:// sends the gateway key in clear; use wss:// or https://");
            }
            let key = var("NPC_GATEWAY_KEY").context("NPC_GATEWAY_KEY is not set")?;
            let wt_insecure = var("NPC_GATEWAY_INSECURE").is_some_and(|v| v == "true" || v == "1");
            let memory_path = std::env::var("NPC_MEMORY_PATH")
                .map(PathBuf::from)
                .unwrap_or_else(|_| path.with_extension("memory.json"));
            let llm = LlmSettings::from_env();
            let cfg = ClientConfig { llm, gateway_urls, wt_insecure, key, memory_path };
            tokio::select! {
                r = client::run(cfg, def) => r?,
                _ = tokio::signal::ctrl_c() => {}
            }
        }
        _ => bail!(USAGE),
    }
    Ok(())
}
