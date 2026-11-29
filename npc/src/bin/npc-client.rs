//! `npc-client run [<definition.yaml>…]` | `npc-client check <definition.yaml>…`.
//!
//! Without a definition, `run` plays the NPCs it gives a role to itself
//! (`NPC_ROLES`, `NPC_SCHEDULES`): the house client, in the cluster.

use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use npc::{
    client::{self, ClientConfig, definition::Definition},
    llm::LlmSettings,
};
use tracing_subscriber::EnvFilter;

const USAGE: &str = "usage: npc-client run [<definition.yaml>…] | npc-client check <definition.yaml>…";

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _ = dotenvy::dotenv();
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "npc=info".into()))
        .init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((cmd, paths)) = args.split_first().filter(|(c, p)| *c == "run" || !p.is_empty()) else { bail!(USAGE) };

    let mut defs = Vec::new();
    for path in paths {
        let yaml = std::fs::read_to_string(path).with_context(|| format!("reading {path}"))?;
        defs.push(Definition::parse(&yaml).with_context(|| path.clone())?);
    }
    if defs.iter().filter(|d| d.npc.is_none()).count() > 1 {
        bail!("several definitions without `npc`: only one can be for all NPCs");
    }
    match cmd.as_str() {
        "check" => paths.iter().for_each(|p| println!("{p}: valid")),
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
            let memory_dir = var("NPC_MEMORY_DIR").map(PathBuf::from).unwrap_or_else(|| match paths.first() {
                Some(p) => Path::new(p).with_file_name("memory"),
                None => PathBuf::from("memory"),
            });
            // The house client gives roles to the NPCs it has no definition for.
            let roles = var("NPC_ROLES").map(PathBuf::from);
            let schedules = var("NPC_SCHEDULES").map(PathBuf::from).unwrap_or_else(|| "config/schedules.yaml".into());
            let minds = var("NPC_MINDS").map(PathBuf::from).unwrap_or_else(|| "config/minds".into());
            let dialogues = var("NPC_DIALOGUES").map(PathBuf::from).unwrap_or_else(|| "config/dialogues".into());
            let models = var("NPC_MODELS").map(PathBuf::from).unwrap_or_else(|| "config/models.yaml".into());
            let cfg = ClientConfig {
                llm: LlmSettings::from_env(),
                gateway_urls,
                wt_insecure,
                key,
                memory_dir,
                roles,
                schedules,
                minds,
                dialogues,
                models,
            };
            tokio::select! {
                r = client::run(cfg, defs) => r?,
                _ = tokio::signal::ctrl_c() => {}
            }
        }
        _ => bail!(USAGE),
    }
    Ok(())
}
