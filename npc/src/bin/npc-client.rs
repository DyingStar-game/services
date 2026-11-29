//! `npc-client` (`docs/NPC_CLIENT.md`):
//!
//! - `run [<definition.yaml>…]`: declare the NPCs the definitions (and
//!   `NPC_POPULATION`, with `NPC_ROLES`) ask for, and play them;
//! - `check <definition.yaml>…`: validate definitions;
//! - `release <npc-id>`: let one of its NPCs go for good;
//! - `export <npc-id> <file>`: hand an NPC to another client (a package with
//!   its memory and a transfer code);
//! - `import <file> [<definition-name>]`: take an NPC another client exported;
//! - `mcp [<url>]`: an MCP server on stdio, for an AI assistant that starts
//!   commands: it relays to the running client's `/mcp` (default
//!   `http://127.0.0.1:9500`, `NPC_CLIENT_API_TOKEN` if it asks for one).

use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use npc::{
    client::{self, ClientConfig, definition::Definition},
    llm::LlmSettings,
};
use tracing_subscriber::EnvFilter;
use uuid::Uuid;

const USAGE: &str = "usage: npc-client run [<definition.yaml>…] | check <definition.yaml>… \
                     | release <npc-id> | export <npc-id> <file> | import <file> [<definition-name>] | mcp [<url>]";

fn config(paths: &[String]) -> anyhow::Result<ClientConfig> {
    let var = |n: &str| std::env::var(n).ok().filter(|v| !v.is_empty());
    let gateway_urls: Vec<String> = var("NPC_GATEWAY_URL")
        .context("NPC_GATEWAY_URL is not set (https://… for WebTransport, ws(s)://…; comma separated)")?
        .split(',')
        .map(|u| u.trim().to_string())
        .collect();
    if gateway_urls.iter().any(|u| u.starts_with("ws://") && !u.contains("//localhost") && !u.contains("//127.")) {
        tracing::warn!("ws:// sends the gateway key in clear; use wss:// or https://");
    }
    let memory_dir = var("NPC_MEMORY_DIR").map(PathBuf::from).unwrap_or_else(|| match paths.first() {
        Some(p) => Path::new(p).with_file_name("memory"),
        None => PathBuf::from("memory"),
    });
    Ok(ClientConfig {
        llm: LlmSettings::from_env(),
        gateway_urls,
        wt_insecure: var("NPC_GATEWAY_INSECURE").is_some_and(|v| v == "true" || v == "1"),
        key: var("NPC_GATEWAY_KEY").context("NPC_GATEWAY_KEY is not set")?,
        memory_dir,
        // With role templates, it gives roles to the NPCs it keeps for them.
        roles: var("NPC_ROLES").map(PathBuf::from),
        schedules: var("NPC_SCHEDULES").map(PathBuf::from).unwrap_or_else(|| "config/schedules.yaml".into()),
        minds: var("NPC_MINDS").map(PathBuf::from).unwrap_or_else(|| "config/minds".into()),
        dialogues: var("NPC_DIALOGUES").map(PathBuf::from).unwrap_or_else(|| "config/dialogues".into()),
        definitions: var("NPC_DEFINITIONS").map(PathBuf::from).unwrap_or_else(|| "config/client".into()),
        models: var("NPC_MODELS").map(PathBuf::from).unwrap_or_else(|| "config/models.yaml".into()),
        population: var("NPC_POPULATION").map(|v| v.parse()).transpose().context("NPC_POPULATION")?.unwrap_or(0),
        // Its owner's API, on this machine unless told otherwise; `off`: none.
        api: match var("NPC_CLIENT_API_BIND").as_deref() {
            Some("off") => None,
            bind => Some(client::api::ApiConfig {
                bind: bind.unwrap_or("127.0.0.1:9500").parse().context("NPC_CLIENT_API_BIND (ip:port or off)")?,
                token: var("NPC_CLIENT_API_TOKEN"),
            }),
        },
    })
}

fn definitions(paths: &[String]) -> anyhow::Result<Vec<Definition>> {
    let mut defs: Vec<Definition> = Vec::new();
    for path in paths {
        let yaml = std::fs::read_to_string(path).with_context(|| format!("reading {path}"))?;
        let d = Definition::parse(&yaml).with_context(|| path.clone())?;
        // Its declared NPCs are kept under its name.
        if d.npc.is_none() && defs.iter().any(|o| o.npc.is_none() && o.name == d.name) {
            bail!("{path}: another definition is named {}", d.name);
        }
        defs.push(d);
    }
    Ok(defs)
}

fn npc_id(s: Option<&String>) -> anyhow::Result<Uuid> {
    s.context(USAGE)?.parse().context("an NPC id (uuid)")
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _ = dotenvy::dotenv();
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "npc=info".into()))
        .init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((cmd, rest)) = args.split_first() else { bail!(USAGE) };
    match cmd.as_str() {
        "check" if !rest.is_empty() => {
            definitions(rest)?;
            rest.iter().for_each(|p| println!("{p}: valid"));
        }
        "run" => {
            let defs = definitions(rest)?;
            let cfg = config(rest)?;
            tokio::select! {
                r = client::run(cfg, defs) => r?,
                _ = tokio::signal::ctrl_c() => {}
            }
        }
        "release" => {
            let npc = npc_id(rest.first())?;
            client::release(&config(&[])?, npc).await?;
            println!("{npc}: released");
        }
        "export" => {
            let npc = npc_id(rest.first())?;
            let file = rest.get(1).context(USAGE)?;
            let code_until = client::export(&config(&[])?, npc, Path::new(file)).await?;
            println!("{npc}: exported to {file}; the other client imports it within {code_until} minutes");
        }
        "import" => {
            let file = rest.first().context(USAGE)?;
            let npc = client::import(&config(&[])?, Path::new(file), rest.get(1).map(String::as_str)).await?;
            println!("{} ({}): now this client's", npc.name, npc.id);
        }
        "mcp" => mcp_bridge(rest.first().map_or("http://127.0.0.1:9500", String::as_str)).await?,
        _ => bail!(USAGE),
    }
    Ok(())
}

/// stdio ↔ the running client's `/mcp`: one JSON-RPC message per line.
/// Nothing but protocol goes to stdout.
async fn mcp_bridge(base: &str) -> anyhow::Result<()> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let url = format!("{}/mcp", base.trim_end_matches('/'));
    let token = std::env::var("NPC_CLIENT_API_TOKEN").ok().filter(|t| !t.is_empty());
    let http = reqwest::Client::new();
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let mut out = tokio::io::stdout();
    while let Some(line) = lines.next_line().await? {
        if line.trim().is_empty() {
            continue;
        }
        let id = serde_json::from_str::<serde_json::Value>(&line).ok().and_then(|v| v.get("id").cloned());
        let mut req = http
            .post(&url)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json, text/event-stream")
            .body(line);
        if let Some(t) = &token {
            req = req.bearer_auth(t);
        }
        let answer = match req.send().await {
            Ok(r) if r.status() == reqwest::StatusCode::ACCEPTED => None,
            Ok(r) if r.status().is_success() => Some(r.text().await?.replace('\n', " ")),
            Ok(r) => id.map(|id| error(&id, &format!("the NPC client answered {}", r.status()))),
            Err(e) => id.map(|id| error(&id, &format!("the NPC client does not answer at {url} ({e}): is `npc-client run` started?"))),
        };
        if let Some(a) = answer {
            out.write_all(a.as_bytes()).await?;
            out.write_all(b"\n").await?;
            out.flush().await?;
        }
    }
    Ok(())
}

fn error(id: &serde_json::Value, message: &str) -> String {
    serde_json::json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32000, "message": message } }).to_string()
}
