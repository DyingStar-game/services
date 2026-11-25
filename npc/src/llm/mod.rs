//! Harnais LLM des PNJ (voir `docs/NPC_LLM_HARNESS.md`).
//!
//! Le modèle ne contrôle jamais le réseau, Horizon ni la base : il renvoie une
//! *intention* JSON (`tools::RawTurn`) qui est validée (`validate`) contre l'état
//! courant avant d'être traduite en action. Tout échec (timeout, sortie
//! invalide, cible inconnue) se traduit par un repli sur le comportement
//! scripté : le harnais ne bloque jamais un PNJ.
//!
//! Backends visés : tout serveur compatible OpenAI — Ollama
//! (`http://localhost:11434/v1`) ou LM Studio (`http://localhost:1234/v1`).
//!
//! État : lots 1, 3 et 4 du dossier de reprise (types, outils + validateur,
//! backend). Rien n'est encore branché dans le scheduler (lot 5, `llm_turn`).

pub mod backend;
pub mod geography;
pub mod harness;
pub mod intent;
pub mod memory;
pub mod perception;
pub mod stats;
pub mod tools;
pub mod validate;

use std::{env, time::Duration};

use serde::{Deserialize, Serialize};

pub use backend::{ModelBackend, ModelOutput, ModelRequest, OpenAiBackend};
pub use harness::{Decision, Turn, decide};
pub use memory::{HistoryLine, MemoryNote, MemoryStore};
pub use tools::{Intent, ToolKind};
pub use validate::{Rejection, ValidationContext};

/// Ce que les PNJ partagent pour parler à un modèle : réglages, backend,
/// mémoire, compteurs et coupe-circuit. N'existe que si `LLM_ENABLED=true`.
pub struct LlmRuntime {
    pub settings: LlmSettings,
    pub backend: std::sync::Arc<dyn ModelBackend>,
    /// Mémoire longue (notes en base) ; `None` = pas de souvenirs entre sessions.
    pub memory: Option<std::sync::Arc<dyn MemoryStore>>,
    /// Journal des décisions (`npc_events`).
    pub events: crate::events::EventSink,
    pub stats: stats::LlmStats,
    /// API joueur de Social/Économie, appelées avec le token du PNJ ; `None` = les outils
    /// `social_status`, `wallet` et `pay` ne sont jamais proposés.
    pub api: Option<std::sync::Arc<crate::player_api::PlayerApi>>,
    /// Coupe-circuit à chaud (`PUT /api/admin/llm`) : vrai = tous les PNJ
    /// retombent sur leur comportement scripté, sans redéploiement.
    paused: std::sync::atomic::AtomicBool,
}

impl LlmRuntime {
    pub fn new(
        settings: LlmSettings,
        backend: std::sync::Arc<dyn ModelBackend>,
        memory: Option<std::sync::Arc<dyn MemoryStore>>,
        events: crate::events::EventSink,
    ) -> Self {
        Self {
            settings,
            backend,
            memory,
            events,
            stats: stats::LlmStats::default(),
            api: None,
            paused: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// `None` quand le LLM est coupé ou que le backend est inutilisable (dans ce
    /// cas on le dit une fois, et les PNJ restent scriptés).
    pub fn from_settings(
        settings: &LlmSettings,
        memory: Option<std::sync::Arc<dyn MemoryStore>>,
        events: crate::events::EventSink,
        api: Option<std::sync::Arc<crate::player_api::PlayerApi>>,
    ) -> Option<std::sync::Arc<Self>> {
        if !settings.enabled {
            return None;
        }
        match OpenAiBackend::new(settings) {
            Ok(b) => Some(std::sync::Arc::new(
                Self::new(settings.clone(), std::sync::Arc::new(b), memory, events).with_api(api),
            )),
            Err(e) => {
                tracing::warn!(error = %e, "LLM_ENABLED mais backend inutilisable : PNJ scriptés");
                None
            }
        }
    }

    pub fn with_api(mut self, api: Option<std::sync::Arc<crate::player_api::PlayerApi>>) -> Self {
        self.api = api;
        self
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Erreurs du harnais. Aucune n'est fatale : l'appelant se replie sur le
/// comportement scripté.
#[derive(Debug, thiserror::Error)]
pub enum LlmError {
    #[error("LLM désactivé")]
    Disabled,
    #[error("configuration LLM invalide : {0}")]
    Config(String),
    #[error("délai dépassé")]
    Timeout,
    #[error("erreur HTTP : {0}")]
    Http(String),
    #[error("le backend a répondu {status} : {body}")]
    Status { status: u16, body: String },
    #[error("réponse du backend illisible : {0}")]
    BadResponse(String),
    #[error("mémoire indisponible : {0}")]
    Store(String),
    #[error("sortie du modèle rejetée : {0}")]
    Rejected(Rejection),
}

/// Réglages globaux du service (variables d'environnement), partagés par tous
/// les PNJ. `LLM_ENABLED=false` est le coupe-circuit global.
#[derive(Clone)]
pub struct LlmSettings {
    /// Coupe-circuit : `false` (défaut) = aucun appel, tout est scripté.
    pub enabled: bool,
    /// Racine de l'API compatible OpenAI, **suffixe `/v1` inclus**
    /// (Ollama : `http://localhost:11434/v1`, LM Studio : `http://localhost:1234/v1`).
    pub base_url: String,
    /// Clé d'API, inutile en local (Ollama l'ignore, LM Studio aussi).
    pub api_key: Option<String>,
    /// Modèle utilisé quand le PNJ n'en nomme pas (`llm.model`).
    pub default_model: String,
    /// Budget total d'un tour (tentative et éventuel nouvel essai compris).
    pub timeout: Duration,
    /// Appels simultanés au serveur de modèle (`LLM_MAX_CONCURRENCY`, 1 par défaut). Un modèle
    /// local ralentit de plus d'un ordre de grandeur dès que deux requêtes se chevauchent
    /// (0,2 s seule, 5,5 s à deux) : le service met les appels en file plutôt que de les superposer.
    pub max_concurrency: usize,
}

impl Default for LlmSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            base_url: "http://localhost:11434/v1".to_string(),
            api_key: None,
            default_model: String::new(),
            timeout: Duration::from_millis(6_000),
            max_concurrency: 1,
        }
    }
}

impl LlmSettings {
    pub fn from_env() -> Self {
        let d = Self::default();
        let non_empty = |name: &str| env::var(name).ok().filter(|v| !v.trim().is_empty());
        Self {
            enabled: env::var("LLM_ENABLED").is_ok_and(|v| v == "true" || v == "1"),
            base_url: non_empty("LLM_BASE_URL")
                .map(|u| u.trim_end_matches('/').to_string())
                .unwrap_or(d.base_url),
            api_key: non_empty("LLM_API_KEY"),
            default_model: non_empty("LLM_MODEL").unwrap_or(d.default_model),
            timeout: non_empty("LLM_TIMEOUT_MS")
                .and_then(|v| v.parse().ok())
                .map(Duration::from_millis)
                .unwrap_or(d.timeout),
            max_concurrency: non_empty("LLM_MAX_CONCURRENCY")
                .and_then(|v| v.parse().ok())
                .filter(|n| *n >= 1)
                .unwrap_or(d.max_concurrency),
        }
    }
}

/// Bloc `llm:` d'un PNJ. Absent = PNJ entièrement scripté (aucune régression).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LlmConfig {
    /// `false` coupe le LLM pour ce PNJ sans retirer le bloc.
    #[serde(default = "default_true")]
    pub enabled: bool,

    /// Modèle de ce PNJ ; `None` = `LLM_MODEL`.
    #[serde(default)]
    pub model: Option<String>,

    /// Plafond de tokens générés par tour (JSON compris).
    #[serde(default = "default_max_tokens")]
    pub max_tokens: u32,

    /// 0.0–2.0. Bas = décisions stables ; les petits modèles divaguent vite.
    #[serde(default = "default_temperature")]
    pub temperature: f32,

    /// Délai minimal entre deux tours de ce PNJ.
    #[serde(default = "default_cooldown_ms")]
    pub cooldown_ms: u64,

    /// Liste blanche d'outils (`say`, `go_to_place`, `wait`, `no_op`), en plus
    /// de `action_profile` et des plages horaires.
    #[serde(default = "default_tools")]
    pub tools: Vec<String>,

    /// Capacité de base de tout PNJ : monter dans un véhicule (conducteur ou
    /// passager), le démarrer, le conduire, en descendre. Ajoutée à `tools`
    /// sans avoir à la lister ; `false` pour un PNJ qui ne doit jamais s'en servir.
    #[serde(default = "default_vehicle")]
    pub vehicle: bool,

    /// Longueur maximale (caractères) d'une réplique ; au-delà : rejet.
    #[serde(default = "default_max_text_chars")]
    pub max_text_chars: usize,

    /// Effort de réflexion demandé aux modèles « raisonneurs » (Qwen3, gpt-oss…).
    /// `none` (défaut) coupe la réflexion : sinon elle consomme `max_tokens` et
    /// le JSON arrive vide ou tronqué. `null` n'envoie pas le paramètre.
    #[serde(default = "default_reasoning_effort")]
    pub reasoning_effort: Option<String>,

    /// `true` (défaut) : les outils d'action (déplacement, véhicule, moteur, suivi)
    /// ne sont proposés au modèle que si la phrase du joueur les demande. Les petits
    /// modèles (≈ 4 B) agissent sinon sur tout ce qu'on leur dit. `false` pour un
    /// modèle plus gros, qui choisit seul.
    #[serde(default = "default_true")]
    pub gate_actions: bool,

    /// Fiche de personnage complétant celle du rôle (3–5 traits, ton, savoirs).
    #[serde(default)]
    pub persona: Option<String>,

    /// Plafond d'un don d'argent (outil `pay`), en unités du jeu. `0` (défaut) : le PNJ
    /// ne donne jamais d'argent, même si `pay` figure dans `tools`.
    #[serde(default)]
    pub pay_max: u64,
}

fn default_true() -> bool {
    true
}
fn default_max_tokens() -> u32 {
    120
}
fn default_temperature() -> f32 {
    0.4
}
fn default_cooldown_ms() -> u64 {
    5_000
}
fn default_tools() -> Vec<String> {
    vec!["say".to_string(), "no_op".to_string()]
}
fn default_vehicle() -> bool {
    true
}
fn default_reasoning_effort() -> Option<String> {
    Some("none".to_string())
}
fn default_max_text_chars() -> usize {
    140
}

impl Default for LlmConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            model: None,
            max_tokens: default_max_tokens(),
            temperature: default_temperature(),
            cooldown_ms: default_cooldown_ms(),
            tools: default_tools(),
            vehicle: true,
            max_text_chars: default_max_text_chars(),
            reasoning_effort: default_reasoning_effort(),
            gate_actions: true,
            persona: None,
            pay_max: 0,
        }
    }
}

impl LlmConfig {
    /// Refuse une configuration incohérente ; appelé avant toute écriture en base.
    pub fn validate(&self) -> Result<(), LlmError> {
        let bad = |m: String| Err(LlmError::Config(m));
        if !(1..=512).contains(&self.max_tokens) {
            return bad(format!("max_tokens {} hors de 1..=512", self.max_tokens));
        }
        if !(0.0..=2.0).contains(&self.temperature) {
            return bad(format!("temperature {} hors de 0.0..=2.0", self.temperature));
        }
        if !(1..=2_000).contains(&self.max_text_chars) {
            return bad(format!("max_text_chars {} hors de 1..=2000", self.max_text_chars));
        }
        if self.tools.is_empty() {
            return bad("tools est vide : aucun outil à proposer au modèle".into());
        }
        for t in &self.tools {
            if ToolKind::parse(t).is_none() {
                return bad(format!(
                    "outil inconnu '{t}' (attendu : {})",
                    ToolKind::ALL.map(ToolKind::name).join(", ")
                ));
            }
        }
        Ok(())
    }

    /// Outils de la liste blanche, dédoublonnés, dans l'ordre déclaré.
    pub fn tool_kinds(&self) -> Vec<ToolKind> {
        let mut out: Vec<ToolKind> = Vec::new();
        for k in self.tools.iter().filter_map(|t| ToolKind::parse(t)) {
            if !out.contains(&k) {
                out.push(k);
            }
        }
        if self.vehicle {
            for k in ToolKind::VEHICLE {
                if !out.contains(&k) {
                    out.push(k);
                }
            }
        }
        out
    }

    /// Modèle effectif : celui du PNJ, sinon celui du service.
    pub fn effective_model<'a>(&'a self, settings: &'a LlmSettings) -> &'a str {
        self.model
            .as_deref()
            .filter(|m| !m.trim().is_empty())
            .unwrap_or(&settings.default_model)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_block_takes_defaults() {
        let c: LlmConfig = serde_yaml::from_str("{}").unwrap();
        assert_eq!(c, LlmConfig::default());
        assert!(c.enabled);
        // Capacité de base : tout PNJ sait monter, démarrer, conduire, descendre.
        let mut expected = vec![ToolKind::Say, ToolKind::NoOp];
        expected.extend(ToolKind::VEHICLE);
        assert_eq!(c.tool_kinds(), expected);
        c.validate().unwrap();
    }

    #[test]
    fn vehicle_capability_can_be_withdrawn_for_one_npc() {
        let c: LlmConfig = serde_yaml::from_str("vehicle: false").unwrap();
        assert_eq!(c.tool_kinds(), vec![ToolKind::Say, ToolKind::NoOp]);
        let d: LlmConfig = serde_yaml::from_str("{tools: [say, drive_to]}").unwrap();
        assert_eq!(d.tool_kinds().iter().filter(|k| **k == ToolKind::DriveTo).count(), 1, "pas de doublon");
    }

    #[test]
    fn parses_full_block() {
        let c: LlmConfig = serde_yaml::from_str(
            r#"
enabled: true
model: qwen2.5:3b-instruct
max_tokens: 80
temperature: 0.2
cooldown_ms: 8000
tools: [say, go_to_place, wait, no_op, say]
max_text_chars: 100
persona: "Magasinier bourru mais honnête."
"#,
        )
        .unwrap();
        c.validate().unwrap();
        let mut expected = vec![ToolKind::Say, ToolKind::GoToPlace, ToolKind::Wait, ToolKind::NoOp];
        expected.extend(ToolKind::VEHICLE);
        assert_eq!(c.tool_kinds(), expected);
        assert_eq!(c.cooldown_ms, 8000);
    }

    #[test]
    fn rejects_invalid_config() {
        for yaml in [
            "tools: [say, fly]",
            "tools: []",
            "max_tokens: 0",
            "max_tokens: 9999",
            "temperature: 3.5",
            "max_text_chars: 0",
        ] {
            let c: LlmConfig = serde_yaml::from_str(yaml).unwrap();
            assert!(c.validate().is_err(), "{yaml} aurait dû être refusé");
        }
    }

    #[test]
    fn reasoning_effort_defaults_to_none_and_can_be_unset() {
        let c: LlmConfig = serde_yaml::from_str("{}").unwrap();
        assert_eq!(c.reasoning_effort.as_deref(), Some("none"));
        let c: LlmConfig = serde_yaml::from_str("reasoning_effort: null").unwrap();
        assert_eq!(c.reasoning_effort, None);
    }

    #[test]
    fn unknown_field_is_a_parse_error() {
        assert!(serde_yaml::from_str::<LlmConfig>("modle: x").is_err());
    }

    #[test]
    fn model_falls_back_to_service_default() {
        let settings = LlmSettings { default_model: "llama3.2:3b".into(), ..Default::default() };
        let mut c = LlmConfig::default();
        assert_eq!(c.effective_model(&settings), "llama3.2:3b");
        c.model = Some("  ".into());
        assert_eq!(c.effective_model(&settings), "llama3.2:3b");
        c.model = Some("phi3".into());
        assert_eq!(c.effective_model(&settings), "phi3");
    }
}

#[cfg(test)]
mod optional_tests {
    use super::*;
    use crate::npc::spec::RosterFile;

    /// Aucune variable `LLM_*` : le service démarre avec le LLM coupé.
    #[test]
    fn without_any_env_the_llm_is_off() {
        let s = LlmSettings::default();
        assert!(!s.enabled);
        assert!(s.default_model.is_empty());
        assert!(s.api_key.is_none());
    }

    /// Les rosters livrés avec le dépôt n'ont pas de bloc `llm` : tous les PNJ
    /// restent scriptés, et ils se lisent toujours.
    #[test]
    fn shipped_rosters_have_no_llm_block() {
        let mut seen = 0;
        for entry in std::fs::read_dir("config").unwrap().flatten() {
            let path = entry.path();
            let name = path.file_name().unwrap().to_string_lossy().to_string();
            if !(name.starts_with("npcs") && name.ends_with(".yaml")) {
                continue;
            }
            let roster: RosterFile = serde_yaml::from_str(&std::fs::read_to_string(&path).unwrap())
                .unwrap_or_else(|e| panic!("{name} : {e}"));
            assert!(roster.npcs.iter().all(|n| n.llm.is_none()), "{name}");
            seen += roster.npcs.len();
        }
        assert!(seen > 0, "aucun PNJ lu : le test ne vérifie rien");
    }

    /// Un spec sérialisé sans LLM ne change pas : `llm: null` est relu comme `None`.
    #[test]
    fn spec_round_trips_without_llm() {
        let spec: crate::npc::spec::NpcSpec =
            serde_json::from_value(serde_json::json!({ "uuid": "u" })).unwrap();
        assert!(spec.llm.is_none());
        let back: crate::npc::spec::NpcSpec =
            serde_json::from_value(serde_json::to_value(&spec).unwrap()).unwrap();
        assert!(back.llm.is_none());
    }
}

#[cfg(test)]
mod every_tool_tests {
    use super::*;

    /// Un PNJ quelconque (pas Karl) peut recevoir n'importe quel outil du harnais
    /// par configuration seule, et la liste blanche le reflète.
    #[test]
    fn any_npc_can_be_given_every_tool_by_config_alone() {
        let all: Vec<String> = ToolKind::ALL.iter().map(|k| k.name().to_string()).collect();
        let cfg = LlmConfig { tools: all.clone(), ..Default::default() };
        cfg.validate().unwrap();
        assert_eq!(cfg.tool_kinds(), ToolKind::ALL.to_vec());
        let yaml = format!("tools: [{}]", all.join(", "));
        let parsed: LlmConfig = serde_yaml::from_str(&yaml).unwrap();
        assert_eq!(parsed.tool_kinds().len(), ToolKind::ALL.len());
    }
}
