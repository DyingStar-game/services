//! The language model as the owner sets it in the studio, over the
//! environment (`LLM_*`): whether the NPCs speak with a model, which server
//! (its address, its key), which model, and other servers by name. Each field
//! set here wins; one left empty keeps the environment's. Kept by this client
//! (its store), never sent to the gateway; the keys are written, never read
//! back by the page (it is told whether one is set).

use std::{collections::BTreeMap, time::Duration};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{
    error::{NpcError, Result},
    llm::{LlmSettings, ModelTier, ProviderSettings, DEFAULT_PROVIDER},
};

/// What the studio set (every field optional: the environment's otherwise).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Overrides {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_concurrency: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_free: Option<usize>,
    /// Other servers, by name (over those of `LLM_PROVIDERS` by the same name).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub providers: BTreeMap<String, Provider>,
    /// The size declared for each model, by name (what the harness adapts to).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub model_tiers: BTreeMap<String, ModelTier>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Provider {
    pub base_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_concurrency: Option<usize>,
}

/// A change from the studio: a key absent keeps the one kept, `""` takes it
/// away, a value sets it. The other fields are given whole (`null`: the
/// environment's).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Change {
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
    #[serde(default)]
    pub max_concurrency: Option<usize>,
    #[serde(default)]
    pub max_free: Option<usize>,
    #[serde(default)]
    pub providers: BTreeMap<String, ProviderChange>,
    /// Given whole: a model left out has no declared size.
    #[serde(default)]
    pub model_tiers: BTreeMap<String, ModelTier>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProviderChange {
    pub base_url: String,
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
    #[serde(default)]
    pub max_concurrency: Option<usize>,
}

const MAX_TIMEOUT_MS: u64 = 120_000;
const MAX_CONCURRENCY: usize = 32;

fn url_ok(u: &str) -> bool {
    (u.starts_with("http://") || u.starts_with("https://")) && u.len() <= 500 && !u.chars().any(char::is_whitespace)
}

fn name_ok(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 40
        && n != DEFAULT_PROVIDER
        && n.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

fn text(v: Option<String>) -> Option<String> {
    v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// A key change over the one kept.
fn key(kept: Option<&String>, given: Option<String>) -> Option<String> {
    match given {
        None => kept.cloned(),
        Some(k) => text(Some(k)),
    }
}

impl Overrides {
    /// `change` over these, checked. Refuses what the client could not use.
    pub fn changed(&self, change: Change) -> Result<Self> {
        let bad = |m: String| Err(NpcError::BadRequest(m));
        let base_url = text(change.base_url).map(|u| u.trim_end_matches('/').to_string());
        if let Some(u) = base_url.as_deref().filter(|u| !url_ok(u)) {
            return bad(format!("baseUrl: '{u}' is not an http(s) address"));
        }
        if change.timeout_ms.is_some_and(|t| !(500..=MAX_TIMEOUT_MS).contains(&t)) {
            return bad(format!("timeoutMs must be within 500..={MAX_TIMEOUT_MS}"));
        }
        if change.max_concurrency.is_some_and(|n| !(1..=MAX_CONCURRENCY).contains(&n)) {
            return bad(format!("maxConcurrency must be within 1..={MAX_CONCURRENCY}"));
        }
        if change.max_free.is_some_and(|n| n > MAX_CONCURRENCY * 4) {
            return bad(format!("maxFree must be within 0..={}", MAX_CONCURRENCY * 4));
        }
        let mut providers = BTreeMap::new();
        for (name, p) in change.providers {
            if !name_ok(&name) {
                return bad(format!("provider '{name}': a name of [a-z0-9_-], not '{DEFAULT_PROVIDER}'"));
            }
            let url = p.base_url.trim().trim_end_matches('/').to_string();
            if !url_ok(&url) {
                return bad(format!("provider '{name}': '{url}' is not an http(s) address"));
            }
            if p.timeout_ms.is_some_and(|t| !(500..=MAX_TIMEOUT_MS).contains(&t))
                || p.max_concurrency.is_some_and(|n| !(1..=MAX_CONCURRENCY).contains(&n))
            {
                return bad(format!("provider '{name}': timeoutMs or maxConcurrency out of range"));
            }
            let kept = self.providers.get(&name).and_then(|k| k.api_key.as_ref());
            providers.insert(
                name,
                Provider {
                    base_url: url,
                    api_key: key(kept, p.api_key),
                    timeout_ms: p.timeout_ms,
                    max_concurrency: p.max_concurrency,
                },
            );
        }
        let mut model_tiers = BTreeMap::new();
        for (model, tier) in change.model_tiers {
            let model = model.trim().to_string();
            if model.is_empty() || model.len() > 200 {
                return bad("modelTiers: a model name of 1 to 200 characters".into());
            }
            model_tiers.insert(model, tier);
        }
        Ok(Self {
            enabled: change.enabled,
            base_url,
            api_key: key(self.api_key.as_ref(), change.api_key),
            model: text(change.model),
            timeout_ms: change.timeout_ms,
            max_concurrency: change.max_concurrency,
            max_free: change.max_free,
            providers,
            model_tiers,
        })
    }

    /// The settings in force: the environment's, with these over them.
    pub fn over(&self, env: &LlmSettings) -> LlmSettings {
        let mut s = env.clone();
        if let Some(e) = self.enabled {
            s.enabled = e;
        }
        if let Some(u) = &self.base_url {
            s.base_url = u.clone();
        }
        if let Some(k) = &self.api_key {
            s.api_key = Some(k.clone());
        }
        if let Some(m) = &self.model {
            s.default_model = m.clone();
        }
        if let Some(t) = self.timeout_ms {
            s.timeout = Duration::from_millis(t);
        }
        if let Some(n) = self.max_concurrency {
            s.max_concurrency = n;
        }
        if let Some(n) = self.max_free {
            s.max_free = n;
        }
        s.tiers.extend(self.model_tiers.iter().map(|(m, t)| (m.clone(), *t)));
        for (name, p) in &self.providers {
            s.providers.insert(
                name.clone(),
                ProviderSettings {
                    base_url: p.base_url.clone(),
                    api_key_env: None,
                    api_key: p.api_key.clone(),
                    max_concurrency: p.max_concurrency.unwrap_or(4),
                    timeout_ms: p.timeout_ms,
                },
            );
        }
        s
    }

    /// For the page: what is set here (keys only said set or not), and what the
    /// environment gives under it (its key neither).
    pub fn view(&self, env: &LlmSettings) -> Value {
        let set = |k: &Option<String>| k.as_deref().is_some_and(|k| !k.is_empty());
        let providers: BTreeMap<&String, Value> = self
            .providers
            .iter()
            .map(|(n, p)| {
                (n, json!({ "baseUrl": p.base_url, "apiKeySet": set(&p.api_key), "timeoutMs": p.timeout_ms, "maxConcurrency": p.max_concurrency }))
            })
            .collect();
        let env_providers: BTreeMap<&String, Value> = env
            .providers
            .iter()
            .map(|(n, p)| {
                (n, json!({ "baseUrl": p.base_url, "apiKeySet": p.api_key_env.is_some() || p.api_key.is_some() }))
            })
            .collect();
        json!({
            "set": {
                "enabled": self.enabled,
                "baseUrl": self.base_url,
                "apiKeySet": set(&self.api_key),
                "model": self.model,
                "timeoutMs": self.timeout_ms,
                "maxConcurrency": self.max_concurrency,
                "maxFree": self.max_free,
                "providers": providers,
                "modelTiers": self.model_tiers,
            },
            "environment": {
                "enabled": env.enabled,
                "baseUrl": env.base_url,
                "apiKeySet": set(&env.api_key),
                "model": (!env.default_model.is_empty()).then(|| env.default_model.clone()),
                "timeoutMs": env.timeout.as_millis() as u64,
                "maxConcurrency": env.max_concurrency,
                "maxFree": env.max_free,
                "providers": env_providers,
                "modelTiers": env.tiers,
            },
        })
    }
}

/// The models a server offers (`GET <base>/models`, OpenAI-compatible), to
/// check an address and a key before keeping them.
pub async fn models_of(base_url: &str, key: Option<&str>) -> Result<Vec<String>> {
    let url = format!("{}/models", base_url.trim_end_matches('/'));
    let mut req = reqwest::Client::new().get(&url).timeout(Duration::from_secs(8));
    if let Some(k) = key.filter(|k| !k.is_empty()) {
        req = req.bearer_auth(k);
    }
    let r = req.send().await.map_err(|e| NpcError::Upstream { service: "model", status: 0, message: e.to_string() })?;
    let status = r.status();
    if !status.is_success() {
        return Err(NpcError::Upstream {
            service: "model",
            status: status.as_u16(),
            message: format!("{url}: {status}"),
        });
    }
    let v: Value =
        r.json().await.map_err(|e| NpcError::Upstream { service: "model", status: 0, message: e.to_string() })?;
    let mut ids: Vec<String> =
        v["data"].as_array().into_iter().flatten().filter_map(|m| m["id"].as_str().map(str::to_string)).collect();
    ids.sort();
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(v: Value) -> Change {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn the_size_declared_for_a_model_is_kept_and_over_the_environments() {
        let env = LlmSettings { tiers: [("qwen".to_string(), ModelTier::Small)].into(), ..Default::default() };
        let o = Overrides::default()
            .changed(change(json!({ "modelTiers": { " qwen ": "large", "mini": "small" } })))
            .unwrap();
        let s = o.over(&env);
        assert_eq!(s.tier_of("qwen"), Some(ModelTier::Large), "the studio wins");
        assert_eq!(s.tier_of("mini"), Some(ModelTier::Small));
        assert_eq!(s.tier_of("other"), None);
        assert!(Overrides::default().changed(change(json!({ "modelTiers": { "": "small" } }))).is_err());
        assert!(serde_json::from_value::<Change>(json!({ "modelTiers": { "x": "huge" } })).is_err());
        // Given whole: leaving it out forgets the declaration.
        let cleared = o.changed(change(json!({}))).unwrap();
        assert_eq!(cleared.over(&LlmSettings::default()).tier_of("mini"), None);
        assert_eq!(o.view(&env)["set"]["modelTiers"]["qwen"], "large");
    }

    #[test]
    fn what_the_studio_sets_wins_over_the_environment() {
        let env = LlmSettings { default_model: "qwen".into(), api_key: Some("env-key".into()), ..Default::default() };
        let o = Overrides::default()
            .changed(change(
                json!({ "enabled": true, "baseUrl": "https://api.example/v1/", "apiKey": "sk-1", "model": "big" }),
            ))
            .unwrap();
        let s = o.over(&env);
        assert!(s.enabled);
        assert_eq!(
            (s.base_url.as_str(), s.api_key.as_deref(), s.default_model.as_str()),
            ("https://api.example/v1", Some("sk-1"), "big")
        );
        // Nothing set: the environment's.
        let s = Overrides::default().over(&env);
        assert_eq!((s.default_model.as_str(), s.api_key.as_deref()), ("qwen", Some("env-key")));
    }

    #[test]
    fn a_key_is_kept_unless_given_again_or_taken_away() {
        let o = Overrides::default().changed(change(json!({ "apiKey": "sk-1" }))).unwrap();
        let kept = o.changed(change(json!({ "model": "m" }))).unwrap();
        assert_eq!(kept.api_key.as_deref(), Some("sk-1"), "absent: kept");
        let gone = kept.changed(change(json!({ "apiKey": "" }))).unwrap();
        assert!(gone.api_key.is_none(), "\"\": taken away");
        // Never shown.
        let v = o.view(&LlmSettings::default()).to_string();
        assert!(!v.contains("sk-1") && v.contains("\"apiKeySet\":true"));
    }

    #[test]
    fn servers_by_name_are_checked_and_keep_their_key() {
        let o = Overrides::default()
            .changed(change(
                json!({ "providers": { "groq": { "baseUrl": "https://api.groq.com/openai/v1", "apiKey": "gk" } } }),
            ))
            .unwrap();
        let again = o
            .changed(change(json!({ "providers": { "groq": { "baseUrl": "https://api.groq.com/openai/v1" } } })))
            .unwrap();
        assert_eq!(again.providers["groq"].api_key.as_deref(), Some("gk"));
        let s = again.over(&LlmSettings::default());
        assert_eq!(s.providers["groq"].api_key.as_deref(), Some("gk"));
        assert!(s.check_provider(Some("groq")).is_ok());
        for bad in [
            json!({ "providers": { "default": { "baseUrl": "http://x" } } }),
            json!({ "providers": { "Groq!": { "baseUrl": "http://x" } } }),
            json!({ "providers": { "g": { "baseUrl": "ftp://x" } } }),
            json!({ "baseUrl": "localhost:1234" }),
            json!({ "timeoutMs": 10 }),
            json!({ "maxConcurrency": 0 }),
        ] {
            assert!(Overrides::default().changed(change(bad.clone())).is_err(), "{bad}");
        }
    }
}
