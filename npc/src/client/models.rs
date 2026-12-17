//! Which model each NPC speaks with, by NPC (`config/models.yaml`, `NPC_MODELS`):
//! the NPCs a client keeps for its roles have no definition of their own, their role gives
//! the model; this file names a different one for some of them. It wins over
//! a definition's and a role's `llm:` block.
//!
//! ```yaml
//! # Par PNJ : son id ou son nom.
//! "Bérengère Chevalier": { provider: openrouter, model: "mistralai/mistral-small-3.2-24b-instruct:free" }
//! 5c95aa9a-8be1-4d1d-b752-a455e2149e34: { model: "qwen/qwen3-8b" }
//! ```

use std::{collections::HashMap, path::Path};

use serde::Deserialize;

use crate::{
    error::{NpcError, Result},
    llm::{LlmConfig, LlmSettings},
};

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelChoice {
    /// Among `LLM_PROVIDERS`; absent = the default server.
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
}

/// By NPC id or name.
#[derive(Debug, Clone, Default)]
pub struct Models(HashMap<String, ModelChoice>);

impl Models {
    /// No file: no override.
    pub fn load(path: &Path, llm: &LlmSettings) -> Result<Self> {
        let Ok(text) = std::fs::read_to_string(path) else { return Ok(Self::default()) };
        // Only comments: nothing to override.
        let all: HashMap<String, ModelChoice> = serde_yaml::from_str::<Option<_>>(&text)
            .map_err(|e| NpcError::Config(format!("{}: {e}", path.display())))?
            .unwrap_or_default();
        for (who, c) in &all {
            llm.check_provider(c.provider.as_deref())
                .map_err(|e| NpcError::Config(format!("{}: {who}: {e}", path.display())))?;
            if c.provider.is_some() && c.model.is_none() {
                return Err(NpcError::Config(format!("{}: {who}: a provider goes with its model", path.display())));
            }
        }
        Ok(Self(all))
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn of(&self, id: &str, name: &str) -> Option<&ModelChoice> {
        self.0.get(id).or_else(|| self.0.get(name))
    }

    /// Its own model, if it has one, over what its role or definition says.
    /// An NPC without a voice (`llm:`) is not given one.
    pub fn apply(&self, id: &str, name: &str, llm: Option<&mut LlmConfig>) {
        let (Some(c), Some(cfg)) = (self.of(id, name), llm) else { return };
        if c.provider.is_some() {
            cfg.provider = c.provider.clone();
        }
        if c.model.is_some() {
            cfg.model = c.model.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_npc_gets_its_own_model_and_its_server() {
        let dir = std::env::temp_dir().join(format!("npc-models-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("models.yaml");
        std::fs::write(&p, "Alice: { provider: groq, model: llama }\nb-1: { model: petit }\n").unwrap();
        let mut llm = LlmSettings::default();
        assert!(Models::load(&p, &llm).is_err(), "unknown provider");
        llm.providers.insert(
            "groq".into(),
            crate::llm::ProviderSettings {
                base_url: "https://x/v1".into(),
                api_key_env: None,
                api_key: None,
                max_concurrency: 1,
                timeout_ms: None,
            },
        );
        let m = Models::load(&p, &llm).unwrap();
        let mut cfg = LlmConfig::default();
        m.apply("a-1", "Alice", Some(&mut cfg));
        assert_eq!((cfg.provider.as_deref(), cfg.model.as_deref()), (Some("groq"), Some("llama")));
        let mut cfg = LlmConfig::default();
        m.apply("b-1", "Bob", Some(&mut cfg));
        assert_eq!((cfg.provider, cfg.model.as_deref()), (None, Some("petit")));
        assert!(Models::load(&dir.join("absent.yaml"), &llm).unwrap().is_empty());
        std::fs::write(&p, "Alice: { provider: groq }\n").unwrap();
        assert!(Models::load(&p, &llm).is_err(), "a provider without its model");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
