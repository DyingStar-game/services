use std::{env, fmt};

/// Application configuration loaded from environment variables.
///
/// `Debug` is written by hand: `main` logs the whole configuration at startup, and the ScyllaDB
/// password must never reach the logs.
#[derive(Clone)]
pub struct Config {
    /// Port the WebSocket server listens on.
    pub ws_port: u16,
    /// Port the REST API server listens on.
    pub rest_port: u16,
    /// Comma-separated list of ScyllaDB node addresses.
    pub scylla_nodes: Vec<String>,
    /// ScyllaDB keyspace name.
    pub scylla_keyspace: String,
    /// How often (in seconds) to flush the cache to ScyllaDB.
    pub cache_flush_interval_secs: u64,
    /// Number of items per WebSocket chunk message.
    pub chunk_size: usize,
    /// ScyllaDB username (optional, for PasswordAuthenticator).
    pub scylla_username: Option<String>,
    /// ScyllaDB password (optional, for PasswordAuthenticator).
    pub scylla_password: Option<String>,
}

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("ws_port", &self.ws_port)
            .field("rest_port", &self.rest_port)
            .field("scylla_nodes", &self.scylla_nodes)
            .field("scylla_keyspace", &self.scylla_keyspace)
            .field("cache_flush_interval_secs", &self.cache_flush_interval_secs)
            .field("chunk_size", &self.chunk_size)
            .field("scylla_username", &self.scylla_username)
            .field("scylla_password", &self.scylla_password.as_ref().map(|_| "***"))
            .finish()
    }
}

impl Config {
    /// Load configuration from environment variables.
    /// Missing variables fall back to defaults.
    pub fn from_env() -> Self {
        let ws_port = env::var("WS_PORT")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(9100);

        let rest_port = env::var("REST_PORT")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(3001);

        let scylla_nodes = env::var("SCYLLA_NODES")
            .unwrap_or_else(|_| "127.0.0.1:9042".to_string())
            .split(',')
            .map(|s| s.trim().to_string())
            .collect();

        let scylla_keyspace = env::var("SCYLLA_KEYSPACE")
            .unwrap_or_else(|_| "dyingstar".to_string());

        let cache_flush_interval_secs = env::var("CACHE_FLUSH_INTERVAL_SECS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(60);

        let chunk_size = env::var("CHUNK_SIZE")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1000);

        let scylla_username = env::var("SCYLLA_USERNAME").ok();
        let scylla_password = env::var("SCYLLA_PASSWORD").ok();

        Self {
            ws_port,
            rest_port,
            scylla_nodes,
            scylla_keyspace,
            cache_flush_interval_secs,
            chunk_size,
            scylla_username,
            scylla_password,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(password: Option<&str>) -> Config {
        Config {
            ws_port: 9100,
            rest_port: 3001,
            scylla_nodes: vec!["scylladb:9042".to_string()],
            scylla_keyspace: "dyingstar".to_string(),
            cache_flush_interval_secs: 60,
            chunk_size: 1000,
            scylla_username: Some("cassandra".to_string()),
            scylla_password: password.map(str::to_string),
        }
    }

    #[test]
    fn debug_masks_the_password() {
        let printed = format!("{:?}", config(Some("s3cr3t-value")));
        assert!(!printed.contains("s3cr3t-value"), "{printed}");
        assert!(printed.contains(r#"scylla_password: Some("***")"#), "{printed}");
        assert!(printed.contains(r#"scylla_username: Some("cassandra")"#), "{printed}");
    }

    #[test]
    fn debug_shows_a_missing_password() {
        let printed = format!("{:?}", config(None));
        assert!(printed.contains("scylla_password: None"), "{printed}");
    }
}
