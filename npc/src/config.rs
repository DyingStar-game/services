use std::env;

/// Service configuration loaded from environment variables.
#[derive(Clone)]
pub struct Config {
    /// WebSocket URL of the Horizon server.
    pub horizon_url: String,
    /// How the NPCs reach Horizon: WebSocket + JSON (`horizon_url`), or
    /// WebTransport + bitcode (`horizon_wt_url`).
    pub horizon_transport: HorizonTransport,
    /// WebTransport URL of the Horizon server (`https://host:port`).
    pub horizon_wt_url: String,
    /// Compression of Horizon's WebTransport listener (`[server.webtransport]
    /// compression`): both sides must agree, it decides the frames' header byte.
    pub horizon_compression: horizon_protocol::Codec,
    /// Accept any certificate on WebTransport (self-signed, local dev only).
    pub horizon_wt_insecure: bool,
    /// Bind address for the admin REST API (e.g. `0.0.0.0:9400`).
    pub admin_bind: String,
    /// PostgreSQL URL of the NPC database (identities, gateway tokens, moderation, events).
    pub database_url: String,
    /// Initial reconnect backoff (ms) for the Horizon WS client.
    pub reconnect_backoff_initial_ms: u64,
    /// Maximum reconnect backoff (ms).
    pub reconnect_backoff_max_ms: u64,

    /// Keycloak base URL reachable from the service (e.g. `http://keycloak:8080`),
    /// for the token endpoint and the Admin REST API.
    pub keycloak_url: String,
    /// Realm of the NPC accounts.
    pub keycloak_realm: String,
    /// Confidential client NPCs log in with (password grant).
    pub npc_login_client_id: String,
    pub npc_login_client_secret: String,
    /// Service account of this service (`svc-npc`): manages the NPC users and
    /// reads universesimulator.
    pub service_client_id: String,
    pub service_client_secret: String,
    /// Base64 of the 32-byte AES key sealing NPC passwords in the database.
    pub npc_password_key: String,

    /// Issuer and JWKS of the tokens accepted on the admin API.
    pub oidc_issuer: String,
    pub oidc_jwks_url: String,
    /// Expected `aud` of admin tokens; unset = not checked.
    pub oidc_audience: Option<String>,
    /// Dev only: accept `X-Player-Id` / `X-Player-Roles` instead of a token.
    pub auth_dev_bypass: bool,
    /// `production` refuses the dev bypass.
    pub app_env: String,

    /// Base URLs (without `/api`) of the game's services the clients' NPCs call
    /// through the gateway, with their own account (`gateway::services`).
    /// Empty = that service is not reachable from the gateway.
    pub social_url: String,
    pub economie_url: String,
    pub inventory_url: String,
    pub market_url: String,
    pub mission_url: String,
    pub weather_url: String,
    pub universesimulator_url: String,

    /// Days of NPC events kept in the database.
    pub events_retention_days: u32,
    /// Base URL of the resourcesDynamic REST API (source of per-planet rotation
    /// periods), e.g. `http://host:3001`.
    pub resources_dynamic_http: String,
    /// Default planet (its `internal_name` or `name`) for NPCs whose
    /// own `planet` is unset. Resolves the rotation period.
    pub planet_internal_name: String,
    /// Rotation period (hours) used when resourcesDynamic is unreachable or the
    /// planet is unknown.
    pub rotation_h_fallback: f64,
    /// Longitude (degrees, `atan2(z, x)` in the planet's frame) whose sun the NPCs' clock keeps: the villages'.
    pub colony_longitude_deg: f64,
    /// How often (seconds) to refresh the planet catalogue from resourcesDynamic.
    pub clock_refresh_secs: u64,

    /// Number of planetary days in the shift rota (the spreadsheet has 5).
    pub rota_days: u32,
    /// Aligns which rota day "day 0" lands on.
    pub rota_epoch_offset_days: i64,
    /// Test hook: pin planetary time to this exact Unix second.
    pub clock_override_unix: Option<f64>,
    /// Test hook: speed up planetary time (`1.0` = real time).
    pub clock_time_scale: f64,

    /// UDP address of the gateway's WebTransport listener; unset = WebSocket only.
    pub gateway_wt_bind: Option<std::net::SocketAddr>,
    /// PEM certificate and key of that listener; a self-signed one is made up
    /// outside production.
    pub gateway_wt_cert: Option<String>,
    pub gateway_wt_key: Option<String>,
    /// Key of the token of the client the project runs in the cluster, set at
    /// start (`GATEWAY_CLUSTER_KEY`); a token like any other otherwise.
    pub gateway_cluster_key: Option<String>,
}

/// See [`Config::horizon_transport`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HorizonTransport {
    WebSocketJson,
    WebTransportBitcode,
}

impl HorizonTransport {
    fn from_env_value(value: &str) -> Option<Self> {
        match value {
            "ws" | "websocket" => Some(Self::WebSocketJson),
            "wt" | "webtransport" => Some(Self::WebTransportBitcode),
            _ => None,
        }
    }
}

fn codec_from_env_value(value: &str) -> Option<horizon_protocol::Codec> {
    match value {
        "none" => Some(horizon_protocol::Codec::None),
        "zstd" => Some(horizon_protocol::Codec::Zstd),
        "lz4" => Some(horizon_protocol::Codec::Lz4),
        _ => None,
    }
}

impl Config {
    pub fn from_env() -> Self {
        let horizon_url =
            env::var("HORIZON_URL").unwrap_or_else(|_| "ws://server.dyingstar-game.space:7040".to_string());

        let horizon_transport = env::var("HORIZON_TRANSPORT")
            .ok()
            .and_then(|v| HorizonTransport::from_env_value(&v))
            .unwrap_or(HorizonTransport::WebSocketJson);
        let horizon_wt_url =
            env::var("HORIZON_WT_URL").unwrap_or_else(|_| "https://server.dyingstar-game.space:30001".to_string());
        let horizon_compression = env::var("HORIZON_COMPRESSION")
            .ok()
            .and_then(|v| codec_from_env_value(&v))
            .unwrap_or(horizon_protocol::Codec::Zstd);
        let horizon_wt_insecure = env::var("HORIZON_WT_INSECURE").is_ok_and(|v| v == "true" || v == "1");

        let admin_bind = env::var("ADMIN_BIND").unwrap_or_else(|_| "0.0.0.0:9400".to_string());

        let database_url =
            env::var("DATABASE_URL").unwrap_or_else(|_| "postgres://npc:npc@localhost:5432/npc".to_string());

        let reconnect_backoff_initial_ms =
            env::var("RECONNECT_BACKOFF_INITIAL_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(1_000);

        let reconnect_backoff_max_ms =
            env::var("RECONNECT_BACKOFF_MAX_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(30_000);

        let keycloak_url = env::var("KEYCLOAK_URL")
            .unwrap_or_else(|_| "http://keycloak:8080".to_string())
            .trim_end_matches('/')
            .to_string();
        let keycloak_realm = env::var("KEYCLOAK_REALM").unwrap_or_else(|_| "dyingstar".to_string());
        let npc_login_client_id = env::var("NPC_LOGIN_CLIENT_ID").unwrap_or_else(|_| "npc-login".to_string());
        let npc_login_client_secret = env::var("NPC_LOGIN_CLIENT_SECRET").unwrap_or_default();
        let service_client_id = env::var("SERVICE_CLIENT_ID").unwrap_or_else(|_| "svc-npc".to_string());
        let service_client_secret = env::var("SERVICE_CLIENT_SECRET").unwrap_or_default();
        let npc_password_key = env::var("NPC_PASSWORD_KEY").unwrap_or_default();

        // An empty variable (a Helm value left blank) counts as unset.
        let non_empty = |name: &str| env::var(name).ok().filter(|v| !v.trim().is_empty());
        let oidc_issuer = non_empty("OIDC_ISSUER").unwrap_or_else(|| format!("{keycloak_url}/realms/{keycloak_realm}"));
        let oidc_jwks_url = non_empty("OIDC_JWKS_URL")
            .unwrap_or_else(|| format!("{keycloak_url}/realms/{keycloak_realm}/protocol/openid-connect/certs"));
        let oidc_audience = env::var("OIDC_AUDIENCE").ok().filter(|s| !s.is_empty());
        let auth_dev_bypass = env::var("AUTH_DEV_BYPASS").is_ok_and(|v| v == "true" || v == "1");
        let app_env = env::var("APP_ENV").unwrap_or_else(|_| "development".to_string());

        let social_url = env::var("SOCIAL_URL").unwrap_or_default().trim_end_matches('/').to_string();
        let economie_url = env::var("ECONOMIE_URL").unwrap_or_default().trim_end_matches('/').to_string();
        let url = |n: &str| env::var(n).unwrap_or_default().trim_end_matches('/').to_string();
        let (inventory_url, market_url, mission_url) = (url("INVENTORY_URL"), url("MARKET_URL"), url("MISSION_URL"));
        let weather_url = url("WEATHER_URL");
        let universesimulator_url = url("UNIVERSESIMULATOR_URL");

        let events_retention_days =
            env::var("NPC_EVENTS_RETENTION_DAYS").ok().and_then(|v| v.parse().ok()).unwrap_or(7);
        let resources_dynamic_http =
            env::var("RESOURCES_DYNAMIC_HTTP").unwrap_or_else(|_| "http://localhost:3001".to_string());

        let planet_internal_name = env::var("PLANET_INTERNAL_NAME").unwrap_or_else(|_| "tarsis_4".to_string());

        let rotation_h_fallback = env::var("ROTATION_H_FALLBACK").ok().and_then(|v| v.parse().ok()).unwrap_or(25.0);

        let colony_longitude_deg = env::var("COLONY_LONGITUDE_DEG").ok().and_then(|v| v.parse().ok()).unwrap_or(40.4);

        let clock_refresh_secs = env::var("CLOCK_REFRESH_SECS").ok().and_then(|v| v.parse().ok()).unwrap_or(3_600);

        let rota_days = env::var("ROTA_DAYS").ok().and_then(|v| v.parse().ok()).unwrap_or(5);

        let rota_epoch_offset_days = env::var("ROTA_EPOCH_OFFSET_DAYS").ok().and_then(|v| v.parse().ok()).unwrap_or(0);

        let clock_override_unix = env::var("CLOCK_OVERRIDE_UNIX").ok().and_then(|v| v.parse().ok());

        let clock_time_scale = env::var("CLOCK_TIME_SCALE").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0);

        Self {
            horizon_url,
            horizon_transport,
            horizon_wt_url,
            horizon_compression,
            horizon_wt_insecure,
            admin_bind,
            database_url,
            reconnect_backoff_initial_ms,
            reconnect_backoff_max_ms,
            keycloak_url,
            keycloak_realm,
            npc_login_client_id,
            npc_login_client_secret,
            service_client_id,
            service_client_secret,
            npc_password_key,
            oidc_issuer,
            oidc_jwks_url,
            oidc_audience,
            auth_dev_bypass,
            app_env,
            social_url,
            economie_url,
            inventory_url,
            market_url,
            mission_url,
            weather_url,
            universesimulator_url,
            events_retention_days,
            resources_dynamic_http,
            planet_internal_name,
            rotation_h_fallback,
            colony_longitude_deg,
            clock_refresh_secs,
            rota_days,
            rota_epoch_offset_days,
            clock_override_unix,
            clock_time_scale,
            gateway_wt_bind: non_empty("GATEWAY_WT_BIND").map(|v| v.parse().expect("GATEWAY_WT_BIND must be ip:port")),
            gateway_wt_cert: non_empty("GATEWAY_WT_CERT"),
            gateway_wt_key: non_empty("GATEWAY_WT_KEY"),
            gateway_cluster_key: non_empty("GATEWAY_CLUSTER_KEY"),
        }
    }
}

impl Config {
    pub fn is_production(&self) -> bool {
        self.app_env == "production"
    }

    /// Keycloak token endpoint of the realm.
    pub fn token_url(&self) -> String {
        format!("{}/realms/{}/protocol/openid-connect/token", self.keycloak_url, self.keycloak_realm)
    }
}

/// Secrets are never logged: the startup log prints the config through this.
impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let db_target = self.database_url.rsplit('@').next().unwrap_or_default();
        f.debug_struct("Config")
            .field("horizon_url", &self.horizon_url)
            .field("horizon_transport", &self.horizon_transport)
            .field("horizon_wt_url", &self.horizon_wt_url)
            .field("horizon_compression", &self.horizon_compression)
            .field("horizon_wt_insecure", &self.horizon_wt_insecure)
            .field("admin_bind", &self.admin_bind)
            .field("database", &db_target)
            .field("keycloak_url", &self.keycloak_url)
            .field("keycloak_realm", &self.keycloak_realm)
            .field("npc_login_client_id", &self.npc_login_client_id)
            .field("service_client_id", &self.service_client_id)
            .field("oidc_issuer", &self.oidc_issuer)
            .field("auth_dev_bypass", &self.auth_dev_bypass)
            .field("social_url", &self.social_url)
            .field("economie_url", &self.economie_url)
            .field("resources_dynamic_http", &self.resources_dynamic_http)
            .field("planet_internal_name", &self.planet_internal_name)
            .finish_non_exhaustive()
    }
}
