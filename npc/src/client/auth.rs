//! The NPC account's game token. Where a player's NPC account comes from is
//! still open (`NPC_CLIENT.md` §9): for now a ready-made token, or a password
//! grant against a development realm.

use std::time::{Duration, Instant};

use serde::Deserialize;
use tokio::sync::Mutex;

use crate::error::{NpcError, Result};

pub enum Tokens {
    Fixed(String),
    Password(Box<Password>),
}

pub struct Password {
    http: reqwest::Client,
    url: String,
    client_id: String,
    client_secret: Option<String>,
    username: String,
    password: String,
    cached: Mutex<Option<(String, Instant)>>,
}

#[derive(Deserialize)]
struct Grant {
    access_token: String,
    expires_in: Option<u64>,
}

impl Tokens {
    /// `NPC_CLIENT_TOKEN`, or `NPC_CLIENT_USERNAME` / `NPC_CLIENT_PASSWORD`
    /// (with `NPC_CLIENT_ID`, optional `NPC_CLIENT_SECRET`).
    pub fn from_env(token_url: String) -> Result<Self> {
        let var = |n: &str| std::env::var(n).ok().filter(|v| !v.is_empty());
        if let Some(t) = var("NPC_CLIENT_TOKEN") {
            return Ok(Self::Fixed(t));
        }
        let need = |n: &str| var(n).ok_or_else(|| NpcError::Config(format!("{n} (or NPC_CLIENT_TOKEN) is not set")));
        Ok(Self::Password(Box::new(Password {
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(15))
                .build()
                .map_err(|e| NpcError::Config(e.to_string()))?,
            url: token_url,
            client_id: need("NPC_CLIENT_ID")?,
            client_secret: var("NPC_CLIENT_SECRET"),
            username: need("NPC_CLIENT_USERNAME")?,
            password: need("NPC_CLIENT_PASSWORD")?,
            cached: Mutex::new(None),
        })))
    }

    pub async fn token(&self) -> Result<String> {
        match self {
            Self::Fixed(t) => Ok(t.clone()),
            Self::Password(p) => p.token().await,
        }
    }
}

impl Password {
    async fn token(&self) -> Result<String> {
        let mut cached = self.cached.lock().await;
        if let Some((t, until)) = cached.as_ref() {
            if Instant::now() < *until {
                return Ok(t.clone());
            }
        }
        let mut form = vec![
            ("grant_type", "password"),
            ("scope", "openid"),
            ("client_id", self.client_id.as_str()),
            ("username", self.username.as_str()),
            ("password", self.password.as_str()),
        ];
        if let Some(s) = &self.client_secret {
            form.push(("client_secret", s));
        }
        let up = |status, m: String| NpcError::upstream("keycloak", status, m);
        let r = self.http.post(&self.url).form(&form).send().await.map_err(|e| up(0, e.to_string()))?;
        let status = r.status();
        if !status.is_success() {
            return Err(up(status.as_u16(), "login refused".into()));
        }
        let g: Grant = r.json().await.map_err(|e| up(status.as_u16(), e.to_string()))?;
        // Renewed at half its life, so it is never stale at a reconnect.
        let life = Duration::from_secs(g.expires_in.unwrap_or(60) / 2);
        *cached = Some((g.access_token.clone(), Instant::now() + life));
        Ok(g.access_token)
    }
}

/// `sub` of a token, unverified: servers verify it, the client only needs to
/// know who it is.
pub fn subject(token: &str) -> Result<uuid::Uuid> {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    let sub = || -> Option<uuid::Uuid> {
        let body = URL_SAFE_NO_PAD.decode(token.split('.').nth(1)?).ok()?;
        let v: serde_json::Value = serde_json::from_slice(&body).ok()?;
        v["sub"].as_str()?.parse().ok()
    };
    sub().ok_or_else(|| NpcError::Config("the token has no UUID `sub`".into()))
}
