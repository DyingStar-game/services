//! `npc-client` (`docs/NPC_CLIENT.md`):
//!
//! - `run [<definition.yaml>…]`: declare the NPCs the definitions (and
//!   `NPC_POPULATION`, with `NPC_ROLES`) ask for, and play them;
//! - `check <definition.yaml>…`: validate definitions;
//! - `release <npc-id>`: let one of its NPCs go for good;
//! - `export <npc-id> <file>`: hand an NPC to another client (a package with
//!   its memory and a transfer code);
//! - `import <file> [<definition-name>]`: take an NPC another client exported;
//!
//! Without a command, it runs. Started without a gateway (`NPC_GATEWAY_URL`,
//! `NPC_GATEWAY_KEY`), `run` asks for them in the studio (first run) and, if the
//! player says so, keeps them in `npc-client.env` beside it (forgotten from the
//! studio). It finds its `config/` beside its binary when started elsewhere
//! (a double click), and opens its studio in the browser (`NPC_OPEN_BROWSER=0`:
//! not).
//!
//! - `lore check <dir>`: validate the lore pages (headers, duplicate ids), and say what
//!   each level holds; `lore search <dir> "<question>" [--knowledge a,b]`: the passages a
//!   character with that knowledge would be given, without any model;
//! - `mcp [<url>]`: an MCP server on stdio, for an AI assistant that starts
//!   commands: it relays to the running client's `/mcp` (default
//!   `http://127.0.0.1:9500`, `NPC_CLIENT_API_TOKEN` if it asks for one).

use std::path::{Path, PathBuf};

use anyhow::{bail, Context};
use npc::{
    client::{self, definition::Definition, ClientConfig},
    llm::LlmSettings,
};
use tracing_subscriber::EnvFilter;
use uuid::Uuid;

const USAGE: &str = "usage: npc-client run [<definition.yaml>…] | check <definition.yaml>… \
                     | release <npc-id> | export <npc-id> <file> | import <file> [<definition-name>] | lore check <dir> | lore search <dir> <question> [--knowledge a,b] \
                     | mcp [<url>]";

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
        wt_ca: var("NPC_GATEWAY_CA").map(PathBuf::from),
        gateway_http: var("NPC_GATEWAY_HTTP").map(|u| u.trim_end_matches('/').to_string()),
        key: var("NPC_GATEWAY_KEY").context("NPC_GATEWAY_KEY is not set")?,
        memory_dir,
        store_url: var("NPC_STORE_URL"),
        // With role templates, it gives roles to the NPCs it keeps for them.
        roles: var("NPC_ROLES").map(PathBuf::from),
        schedules: var("NPC_SCHEDULES").map(PathBuf::from).unwrap_or_else(|| "config/schedules.yaml".into()),
        minds: var("NPC_MINDS").map(PathBuf::from).unwrap_or_else(|| "config/minds".into()),
        dialogues: var("NPC_DIALOGUES").map(PathBuf::from).unwrap_or_else(|| "config/dialogues".into()),
        definitions: var("NPC_DEFINITIONS").map(PathBuf::from).unwrap_or_else(|| "config/client".into()),
        models: var("NPC_MODELS").map(PathBuf::from).unwrap_or_else(|| "config/models.yaml".into()),
        population: var("NPC_POPULATION").map(|v| v.parse()).transpose().context("NPC_POPULATION")?.unwrap_or(0),
        settlers: var("NPC_SETTLERS").map(|v| v.parse()).transpose().context("NPC_SETTLERS")?.unwrap_or(4),
        // Its owner's API, on this machine unless told otherwise; `off`: none.
        api: api_config()?,
        usim: usim_config(),
    })
}

/// universesimulator, to embody its notables: set by `NPC_USIM_URL` and the secret of the client's service account.
fn usim_config() -> Option<npc::client::embodiment::UsimConfig> {
    let var = |n: &str| std::env::var(n).ok().filter(|v| !v.is_empty());
    let url = var("NPC_USIM_URL")?;
    let client_secret = var("NPC_USIM_CLIENT_SECRET")?;
    Some(npc::client::embodiment::UsimConfig {
        url,
        token_url: var("NPC_USIM_TOKEN_URL")
            .unwrap_or_else(|| "http://keycloak:8080/realms/dyingstar/protocol/openid-connect/token".into()),
        client_id: var("NPC_USIM_CLIENT_ID").unwrap_or_else(|| "svc-npc-client".into()),
        client_secret,
        social_url: var("NPC_SOCIAL_URL"),
    })
}

fn definitions(paths: &[String]) -> anyhow::Result<Vec<Definition>> {
    let mut defs: Vec<Definition> = Vec::new();
    for path in paths {
        let yaml = std::fs::read_to_string(path).with_context(|| format!("reading {path}"))?;
        let file = std::path::Path::new(path).file_stem().and_then(|s| s.to_str()).unwrap_or_default();
        let d = Definition::parse_as(&yaml, file).with_context(|| path.clone())?;
        // Its declared NPCs are kept under its key; its name in game is one NPC's name.
        if defs.iter().any(|o| o.key() == d.key()) {
            bail!("{path}: another definition has the key {}", d.key());
        }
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

/// Where the player's settings are kept: beside its `config/`.
const SETTINGS: &str = client::api::SETTINGS_FILE;

/// Its files (`config/`) are beside it: started from elsewhere (a double
/// click), it works from there.
fn find_home() {
    if std::path::Path::new("config").is_dir() {
        return;
    }
    let beside = std::env::current_exe().ok().and_then(|e| e.parent().map(std::path::Path::to_path_buf));
    if let Some(dir) = beside.filter(|d| d.join("config").is_dir()) {
        let _ = std::env::set_current_dir(dir);
    }
}

/// The API's address, as `run` will use it.
fn api_config() -> anyhow::Result<Option<client::api::ApiConfig>> {
    let var = |n: &str| std::env::var(n).ok().filter(|v| !v.is_empty());
    Ok(match var("NPC_CLIENT_API_BIND").as_deref() {
        Some("off") => None,
        bind => Some(client::api::ApiConfig {
            bind: bind.unwrap_or("127.0.0.1:9500").parse().context("NPC_CLIENT_API_BIND (ip:port or off)")?,
            token: var("NPC_CLIENT_API_TOKEN"),
            // Staff sign in with the game's Keycloak (the cluster client's studio).
            oidc: var("NPC_CLIENT_OIDC_ISSUER").map(|issuer| client::api::OidcConfig {
                jwks_url: var("NPC_CLIENT_OIDC_JWKS_URL")
                    .unwrap_or_else(|| format!("{}/protocol/openid-connect/certs", issuer.trim_end_matches('/'))),
                client_id: var("NPC_CLIENT_OIDC_CLIENT_ID").unwrap_or_else(|| "npc-studio".into()),
                audience: var("NPC_CLIENT_OIDC_AUDIENCE"),
                issuer,
            }),
            // The admin panel, which the studio links an NPC's moderation to.
            admin_url: var("NPC_CLIENT_ADMIN_URL"),
        }),
    })
}

/// Open the studio in the player's browser, once it answers.
fn open_studio(api: &client::api::ApiConfig) {
    if std::env::var("NPC_OPEN_BROWSER").is_ok_and(|v| v == "0" || v == "false") || !api.bind.ip().is_loopback() {
        return;
    }
    let url = format!("http://localhost:{}", api.bind.port());
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(800)).await;
        if webbrowser::open(&url).is_err() {
            tracing::info!(%url, "open the studio in a browser");
        } else {
            tracing::info!(%url, "studio opened in the browser");
        }
    });
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    find_home();
    let _ = dotenvy::dotenv();
    let _ = dotenvy::from_filename(SETTINGS);
    {
        use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, Layer};
        // Each NPC's recent lines, for its owner and the admin panel (`/api/npcs/{id}/logs`).
        let lines = std::env::var("NPC_LOG_BUFFER_LINES").ok().and_then(|v| v.parse().ok()).unwrap_or(500);
        let filter = || EnvFilter::try_from_default_env().unwrap_or_else(|_| "npc=info".into());
        tracing_subscriber::registry()
            .with(tracing_subscriber::fmt::layer().with_filter(filter()))
            .with(npc::logs::install(lines).with_filter(filter()))
            .init();
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Without a command (a double click, `./npc-client`): it runs.
    let (cmd, rest) = args.split_first().map_or(("run", &[][..]), |(c, r)| (c.as_str(), r));
    match cmd {
        "check" if !rest.is_empty() => {
            definitions(rest)?;
            rest.iter().for_each(|p| println!("{p}: valid"));
        }
        "run" => {
            let defs = definitions(rest)?;
            let api = api_config()?;
            let missing =
                ["NPC_GATEWAY_URL", "NPC_GATEWAY_KEY"].iter().any(|n| std::env::var(n).map_or(true, |v| v.is_empty()));
            if let (true, Some(a)) = (missing, &api) {
                // First run: the studio asks for the gateway and the key.
                a.check()?;
                open_studio(a);
                let r = client::api::setup(a.clone(), SETTINGS.into()).await?;
                // Kept or not, this run uses what was given.
                std::env::set_var("NPC_GATEWAY_URL", &r.gateway_url);
                std::env::set_var("NPC_GATEWAY_KEY", &r.key);
                if r.insecure {
                    std::env::set_var("NPC_GATEWAY_INSECURE", "1");
                }
            }
            let cfg = config(rest)?;
            if let Some(a) = &cfg.api {
                if !missing {
                    open_studio(a);
                }
            }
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
        "lore" => lore(rest)?,
        "mcp" => mcp_bridge(rest.first().map_or("http://127.0.0.1:9500", String::as_str)).await?,
        _ => bail!(USAGE),
    }
    Ok(())
}

/// `lore check` and `lore search`: for the authors, no model, no gateway.
fn lore(args: &[String]) -> anyhow::Result<()> {
    use npc::llm::lore::{load_dir, Bm25Lore, Level, LoreStore};
    let dir = Path::new(args.get(1).context(USAGE)?);
    let all = load_dir(dir).map_err(|e| anyhow::anyhow!("{e}"))?;
    match args.first().map(String::as_str) {
        Some("check") => {
            let n = |l: Level| all.iter().filter(|p| p.level == l).count();
            println!(
                "{}: valid, {} passages (public {}, local {}, rumeur {}, secret {}: never given to a client)",
                dir.display(),
                all.len(),
                n(Level::Public),
                n(Level::Local),
                n(Level::Rumeur),
                n(Level::Secret)
            );
        }
        Some("search") => {
            let question = args.get(2).context(USAGE)?;
            let scope: Vec<String> = match args.iter().position(|a| a == "--knowledge") {
                Some(i) => args
                    .get(i + 1)
                    .context(USAGE)?
                    .split(',')
                    .map(|t| t.trim().to_string())
                    .filter(|t| !t.is_empty())
                    .collect(),
                None => Vec::new(),
            };
            let found = Bm25Lore::new(all).search(question, &scope, 8);
            if found.is_empty() {
                println!("nothing: a character with this knowledge would answer that it does not know");
            }
            for p in found {
                println!("[{}] ({:?}) {}", p.id, p.level, p.line());
            }
        }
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
            Err(e) => id.map(|id| {
                error(&id, &format!("the NPC client does not answer at {url} ({e}): is `npc-client run` started?"))
            }),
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
