//! `npc-client run|check <definition.yaml> [--dev-no-gateway]`.

use std::path::PathBuf;

use anyhow::{Context, bail};
use npc::{
    client::{self, ClientConfig, auth::Tokens, definition::Definition},
    config::Config,
};
use tracing_subscriber::EnvFilter;

const USAGE: &str = "usage: npc-client run|check <definition.yaml> [--dev-no-gateway]";

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _ = dotenvy::dotenv();
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "npc=info".into()))
        .init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dev_no_gateway = args.iter().any(|a| a == "--dev-no-gateway");
    let pos: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    let [cmd, path] = pos[..] else { bail!(USAGE) };

    let path = PathBuf::from(path);
    let yaml = std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let def = Definition::parse(&yaml)?;
    match cmd.as_str() {
        "check" => println!("{}: valid", path.display()),
        "run" => {
            let base = Config::from_env();
            let gateway_url = std::env::var("NPC_GATEWAY_URL").ok().filter(|u| !u.is_empty());
            if gateway_url.is_none() && !dev_no_gateway {
                bail!("NPC_GATEWAY_URL is not set (--dev-no-gateway to play without moderation, development only)");
            }
            let tokens = Tokens::from_env(base.token_url())?;
            let memory_path = std::env::var("NPC_MEMORY_PATH")
                .map(PathBuf::from)
                .unwrap_or_else(|_| path.with_extension("memory.json"));
            let cfg = ClientConfig { base, gateway_url, memory_path };
            tokio::select! {
                r = client::run(cfg, def, tokens) => r?,
                _ = tokio::signal::ctrl_c() => {}
            }
        }
        _ => bail!(USAGE),
    }
    Ok(())
}
