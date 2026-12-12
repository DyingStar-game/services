use std::{sync::Arc, time::Duration};

use anyhow::Context;
use tokio::net::TcpListener;
use tracing::{info, warn};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

use npc::{
    admin,
    auth::Auth,
    clock::ClockParams,
    config::Config,
    crypto::PasswordBox,
    db,
    events::{self, EventSink},
    keycloak::{KcAdmin, ServiceToken, TokenManager},
    npc::{
        manager::{NpcManager, Services},
        names::NameGenerator,
    },
    resources_dynamic::PlanetCatalogHandle,
    scene_layouts,
    state::AppState,
    world_data,
};

const CERTIFICATE_CHECK: Duration = Duration::from_secs(600);

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _ = dotenvy::dotenv();
    let config = Arc::new(Config::from_env());

    tracing_subscriber::registry()
        .with(EnvFilter::try_from_default_env().unwrap_or_else(|_| "npc=info,tower_http=info".parse().unwrap()))
        .with(tracing_subscriber::fmt::layer())
        .init();

    info!(?config, "Starting NPC service");
    let pool = db::connection::init(&config.database_url).await?;
    if let Some(key) = &config.gateway_cluster_key {
        let t = db::gateway_tokens::ensure_provisioned(&pool, key).await?;
        info!(token = %t.id, "the cluster client's token is set");
    }

    // Planetary clock parameters (process-wide anchor for the time-scale hook).
    let clock_params = Arc::new(ClockParams::new(
        config.rota_days,
        config.rota_epoch_offset_days,
        config.clock_override_unix,
        config.clock_time_scale,
    ));

    // Planet catalogue from resourcesDynamic (per-planet rotation period), with
    // a periodic refresh. Non-fatal if the service is unreachable.
    let planets = PlanetCatalogHandle::bootstrap(&config.resources_dynamic_http).await;
    planets.spawn_refresh(config.resources_dynamic_http.clone(), Duration::from_secs(config.clock_refresh_secs.max(1)));

    // Static world data the gateway checks acts against (buildings, roads,
    // scene layouts exported from Godot). Loaded now so a missing or broken
    // file shows in the startup logs.
    let _ = world_data::WorldData::shared();
    let _ = scene_layouts::SceneLayouts::shared();

    let passwords = PasswordBox::from_base64(&config.npc_password_key)
        .context("NPC_PASSWORD_KEY (base64 of 32 bytes: `openssl rand -base64 32`)")?;
    let names = NameGenerator::new();

    let http = reqwest::Client::builder().timeout(Duration::from_secs(15)).build()?;
    let service_token = Arc::new(ServiceToken::new(
        http.clone(),
        config.token_url(),
        config.service_client_id.clone(),
        config.service_client_secret.clone(),
    ));
    if !service_token.configured() {
        warn!("SERVICE_CLIENT_SECRET is not set: NPC accounts cannot be created or repaired");
    }
    let kc =
        Arc::new(KcAdmin::new(http.clone(), &config.keycloak_url, &config.keycloak_realm, Arc::clone(&service_token)));
    match npc::gateway::speech_filter::SpeechFilter::reload(&pool).await {
        Ok(n) => info!(entries = n, "speech blocklist loaded"),
        Err(e) => warn!(error = %e, "cannot load the speech blocklist"),
    }
    npc::gateway::speech_filter::SpeechFilter::spawn_refresh(pool.clone());
    let events = EventSink::spawn(pool.clone());
    events::spawn_retention(pool.clone(), config.events_retention_days);

    let tokens = Arc::new(TokenManager::new(
        http.clone(),
        config.token_url(),
        config.npc_login_client_id.clone(),
        config.npc_login_client_secret.clone(),
        pool.clone(),
        passwords.clone(),
        Arc::clone(&kc),
        events.clone(),
    ));

    let svc =
        Arc::new(Services { config: Arc::clone(&config), pool: pool.clone(), clock_params, planets, tokens, events });
    let manager = NpcManager::new(svc, kc, names, passwords);

    let relay = npc::gateway::services::Relay::new(
        http.clone(),
        [
            ("social", &config.social_url),
            ("economie", &config.economie_url),
            ("inventory", &config.inventory_url),
            ("market", &config.market_url),
            ("mission", &config.mission_url),
            ("weather", &config.weather_url),
            ("universesimulator", &config.universesimulator_url),
        ]
        .into_iter()
        .map(|(s, u)| (s.to_string(), u.clone()))
        .collect(),
        Arc::clone(&manager.svc.tokens),
    );
    let st = AppState {
        mgr: Arc::clone(&manager),
        auth: Arc::new(Auth::new(&config, http)),
        remotes: Default::default(),
        relay: Arc::new(relay),
        transfers: Default::default(),
    };
    if let Some(bind) = config.gateway_wt_bind {
        let endpoint = webtransport_endpoint(&config, bind).await?;
        info!(%bind, "gateway listening on WebTransport");
        let endpoint = Arc::new(endpoint);
        tokio::spawn(reload_certificate(Arc::clone(&config), bind, Arc::clone(&endpoint), CERTIFICATE_CHECK));
        tokio::spawn(npc::gateway::remote::listen_webtransport(st.clone(), endpoint));
    }
    let app = admin::router::build_router(st);
    let listener = TcpListener::bind(&config.admin_bind)
        .await
        .with_context(|| format!("binding admin API to {}", config.admin_bind))?;
    info!("Admin API listening on http://{}", config.admin_bind);

    // The gateway's bodies end with their channels: every game session closes.
    axum::serve(listener, app).with_graceful_shutdown(shutdown_signal()).await?;
    Ok(())
}

async fn webtransport_endpoint(
    config: &Config,
    bind: std::net::SocketAddr,
) -> anyhow::Result<wtransport::Endpoint<wtransport::endpoint::endpoint_side::Server>> {
    let identity = match (&config.gateway_wt_cert, &config.gateway_wt_key) {
        (Some(c), Some(k)) => wtransport::Identity::load_pemfiles(c, k).await.context("gateway certificate")?,
        _ if config.is_production() => {
            anyhow::bail!("GATEWAY_WT_BIND needs GATEWAY_WT_CERT and GATEWAY_WT_KEY in production")
        }
        _ => {
            warn!("gateway WebTransport on a self-signed certificate (development)");
            wtransport::Identity::self_signed(["localhost"]).context("self-signed certificate")?
        }
    };
    Ok(wtransport::Endpoint::server(webtransport_config(bind, identity))?)
}

fn webtransport_config(bind: std::net::SocketAddr, identity: wtransport::Identity) -> wtransport::ServerConfig {
    wtransport::ServerConfig::builder().with_bind_address(bind).with_identity(identity).build()
}

/// cert-manager renews the mounted certificate under a running service: new
/// connections get the new one, those open keep theirs.
async fn reload_certificate(
    config: Arc<Config>,
    bind: std::net::SocketAddr,
    endpoint: Arc<wtransport::Endpoint<wtransport::endpoint::endpoint_side::Server>>,
    every: Duration,
) {
    let (Some(cert), Some(key)) = (&config.gateway_wt_cert, &config.gateway_wt_key) else { return };
    let mut loaded = tokio::fs::read(cert).await.ok();
    loop {
        tokio::time::sleep(every).await;
        let now = tokio::fs::read(cert).await.ok();
        if now.is_none() || now == loaded {
            continue;
        }
        let reloaded = match wtransport::Identity::load_pemfiles(cert, key).await {
            Ok(id) => endpoint.reload_config(webtransport_config(bind, id), false).map_err(|e| e.to_string()),
            Err(e) => Err(e.to_string()),
        };
        match reloaded {
            Ok(()) => {
                loaded = now;
                info!("gateway certificate reloaded");
            }
            // Tried again at the next check.
            Err(e) => warn!(error = %e, "cannot reload the gateway certificate"),
        }
    }
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {}
        _ = term => {}
    }
    info!("shutting down");
}

#[cfg(test)]
mod tests {
    use wtransport::{ClientConfig, Endpoint, Identity};

    use super::*;

    async fn store(id: &Identity, cert: &str, key: &str) {
        id.private_key().store_secret_pemfile(key).await.unwrap();
        id.certificate_chain().store_pemfile(cert).await.unwrap();
    }

    async fn presents(id: &Identity, port: u16) -> bool {
        let hash = id.certificate_chain().as_slice()[0].hash();
        let cfg = ClientConfig::builder().with_bind_default().with_server_certificate_hashes([hash]).build();
        let client = Endpoint::client(cfg).unwrap();
        client.connect(format!("https://127.0.0.1:{port}")).await.is_ok()
    }

    #[tokio::test]
    async fn a_renewed_certificate_is_served_without_a_restart() {
        let dir = std::env::temp_dir().join(format!("npc-cert-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = |n: &str| dir.join(n).to_str().unwrap().to_string();
        let (cert, key) = (path("tls.crt"), path("tls.key"));
        let old = Identity::self_signed(["127.0.0.1"]).unwrap();
        let new = Identity::self_signed(["127.0.0.1"]).unwrap();
        store(&old, &cert, &key).await;

        let mut config = Config::from_env();
        (config.gateway_wt_cert, config.gateway_wt_key) = (Some(cert.clone()), Some(key.clone()));
        let config = Arc::new(config);
        let bind = "127.0.0.1:0".parse().unwrap();
        let endpoint = Arc::new(webtransport_endpoint(&config, bind).await.unwrap());
        let port = endpoint.local_addr().unwrap().port();
        let e = Arc::clone(&endpoint);
        tokio::spawn(async move {
            loop {
                let incoming = e.accept().await;
                tokio::spawn(async move {
                    if let Ok(r) = incoming.await {
                        if let Ok(c) = r.accept().await {
                            c.closed().await;
                        }
                    }
                });
            }
        });
        assert!(presents(&old, port).await && !presents(&new, port).await);
        tokio::spawn(reload_certificate(config, bind, endpoint, Duration::from_millis(50)));
        tokio::time::sleep(Duration::from_millis(100)).await;
        store(&new, &cert, &key).await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(presents(&new, port).await && !presents(&old, port).await);
    }
}
