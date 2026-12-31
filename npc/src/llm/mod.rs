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

pub mod alias;
pub mod backend;
pub mod eval;
pub mod gate;
pub mod geography;
pub mod harness;
pub mod intent;
pub mod language;
pub mod lore;
pub mod memory;
pub mod menu;
pub mod perception;
pub mod simulate;
pub mod stats;
pub mod summary;
pub mod tier;
pub mod tools;
pub mod validate;
pub mod world;

use std::{env, time::Duration};

use serde::{Deserialize, Serialize};

pub use backend::{ModelBackend, ModelOutput, ModelRequest, OpenAiBackend};
pub use harness::{decide, Decision, Turn};
pub use memory::{HistoryLine, MemoryNote, MemoryStore};
pub use tier::ModelTier;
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
    /// The characters in conversation with the model, and when each last had its turn (`try_free`).
    free: std::sync::Mutex<std::collections::HashMap<uuid::Uuid, std::time::Instant>>,
    /// What the characters of a village say among themselves of the players (`mind::rumor`).
    pub rumors: crate::mind::rumor::Rumors,
    /// What the characters may know of the world (`LLM_LORE_DIR`); `None` = no lore.
    pub lore: Option<std::sync::Arc<dyn lore::LoreStore>>,
    /// Fingerprint of that lore, for the journal (`lore::version`).
    pub lore_version: Option<String>,
    /// Passages found with a translation of the phrase (a model call), kept a few minutes by phrase and scope (R4).
    lore_cache: std::sync::Mutex<std::collections::HashMap<String, (std::time::Instant, Vec<lore::Passage>)>>,
}

/// How long a translated lore search is reused, and how many are kept.
const LORE_CACHE_TTL: Duration = Duration::from_secs(600);
const LORE_CACHE_MAX: usize = 200;

/// A character keeps its place in the free mode this long after its last turn with the model.
pub const FREE_HOLD: Duration = Duration::from_secs(90);

impl LlmRuntime {
    /// Takes (or keeps) a place in the free mode for `npc`: `false` when `max_free` characters are already
    /// in conversation, the character then answers from its written dialogues.
    pub fn try_free(&self, npc: uuid::Uuid) -> bool {
        self.try_free_at(npc, std::time::Instant::now())
    }

    pub fn try_free_at(&self, npc: uuid::Uuid, now: std::time::Instant) -> bool {
        if self.settings.max_free == 0 {
            return true;
        }
        let mut free = self.free.lock().unwrap();
        free.retain(|_, at| now.saturating_duration_since(*at) < FREE_HOLD);
        if free.contains_key(&npc) || free.len() < self.settings.max_free {
            free.insert(npc, now);
            return true;
        }
        false
    }

    /// How many characters are in conversation with the model now.
    pub fn free_now(&self) -> usize {
        let now = std::time::Instant::now();
        self.free.lock().unwrap().values().filter(|at| now.saturating_duration_since(**at) < FREE_HOLD).count()
    }

    /// The lore lines for what a character just heard: its own scope, the size of its model.
    /// `lang`: the game language of the player who spoke, when its client said it. The lore is written in one
    /// language: a player in that language is searched as he wrote (no model call to translate him).
    pub async fn lore_for(&self, cfg: &LlmConfig, heard: &str, lang: Option<&str>) -> Vec<lore::Passage> {
        let Some(store) = &self.lore else { return Vec::new() };
        let (n, _) = ModelTier::lore_budget(cfg.tier(&self.settings));
        if !cfg.lore_translate || lang.is_some_and(|l| l == self.settings.lore_lang) {
            return store.search(heard, &cfg.knowledge, n);
        }
        let key = format!("{:?}|{n}|{}", cfg.knowledge, heard.trim().to_lowercase());
        let now = std::time::Instant::now();
        if let Some((at, found)) = self.lore_cache.lock().unwrap().get(&key) {
            if now.saturating_duration_since(*at) < LORE_CACHE_TTL {
                return found.clone();
            }
        }
        let found = lore::find_translating(
            store.as_ref(),
            self.backend.as_ref(),
            cfg.effective_model(&self.settings),
            cfg.provider.clone(),
            self.settings.timeout_for(cfg.provider.as_deref()),
            &self.settings.lore_language,
            heard,
            &cfg.knowledge,
            n,
        )
        .await;
        let mut cache = self.lore_cache.lock().unwrap();
        cache.retain(|_, (at, _)| now.saturating_duration_since(*at) < LORE_CACHE_TTL);
        if cache.len() >= LORE_CACHE_MAX {
            cache.clear();
        }
        // An empty answer may be a failed translation: not kept.
        if !found.is_empty() {
            cache.insert(key, (now, found.clone()));
        }
        found
    }

    /// Give the characters a lore to draw from.
    pub fn with_lore(mut self, lore: Option<(std::sync::Arc<dyn lore::LoreStore>, String)>) -> Self {
        (self.lore, self.lore_version) = lore.map_or((None, None), |(l, v)| (Some(l), Some(v)));
        self
    }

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
            free: Default::default(),
            rumors: Default::default(),
            lore: None,
            lore_version: None,
            lore_cache: Default::default(),
        }
    }

    /// `None` quand le LLM est coupé ou que le backend est inutilisable (dans ce
    /// cas on le dit une fois, et les PNJ restent scriptés).
    pub fn from_settings(
        settings: &LlmSettings,
        memory: Option<std::sync::Arc<dyn MemoryStore>>,
        events: crate::events::EventSink,
    ) -> Option<std::sync::Arc<Self>> {
        if !settings.enabled {
            return None;
        }
        match Self::router(settings) {
            Ok(b) => Some(std::sync::Arc::new(
                Self::new(settings.clone(), std::sync::Arc::new(b), memory, events).with_lore(load_lore(settings)),
            )),
            Err(e) => {
                tracing::warn!(error = %e, "LLM_ENABLED mais backend inutilisable : PNJ scriptés");
                None
            }
        }
    }

    /// Le serveur par défaut et les fournisseurs nommés. Une clé absente de
    /// l'environnement n'empêche pas de démarrer : le serveur répondra 401, dit au journal.
    fn router(settings: &LlmSettings) -> Result<backend::Router, LlmError> {
        let mut named: std::collections::HashMap<String, std::sync::Arc<dyn ModelBackend>> = Default::default();
        for (name, p) in &settings.providers {
            let key =
                p.api_key.clone().filter(|k| !k.trim().is_empty()).or_else(|| {
                    p.api_key_env.as_deref().and_then(|v| env::var(v).ok()).filter(|k| !k.trim().is_empty())
                });
            if p.api_key_env.is_some() && key.is_none() {
                tracing::warn!(provider = %name, var = ?p.api_key_env, "clé d'API absente de l'environnement");
            }
            let timeout = p.timeout_ms.map_or(settings.timeout, Duration::from_millis);
            let b = OpenAiBackend::endpoint(&p.base_url, key, timeout, p.max_concurrency)?;
            tracing::info!(provider = %name, url = %p.base_url, "fournisseur de modèles");
            named.insert(name.clone(), std::sync::Arc::new(b));
        }
        Ok(backend::Router { default: std::sync::Arc::new(OpenAiBackend::new(settings)?), named })
    }
}

/// The lore of `LLM_LORE_DIR`, if any. A broken page is said once and the characters go without:
/// the lore is an addition, never a reason for a character to stop.
fn load_lore(settings: &LlmSettings) -> Option<(std::sync::Arc<dyn lore::LoreStore>, String)> {
    let dir = settings.lore_dir.as_deref()?;
    match lore::load_dir(std::path::Path::new(dir)) {
        Ok(all) => {
            let version = lore::version(&all);
            let store = lore::Bm25Lore::new(all);
            tracing::info!(dir, passages = store.len(), %version, "lore chargé");
            Some((std::sync::Arc::new(store), version))
        }
        Err(e) => {
            tracing::warn!(dir, error = %e, "lore illisible : les PNJ n'ont que leur persona");
            None
        }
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
    /// Personnages qui peuvent parler avec le modèle **en même temps** (mode *Libre*, `LLM_MAX_FREE`, 6 par
    /// défaut) : au-delà, un personnage de plus répond par ses dialogues écrits jusqu'à ce qu'une place se libère
    /// (une conversation garde sa place [`FREE_HOLD`] après sa dernière réplique). `0` : sans limite.
    pub max_free: usize,
    /// Autres serveurs, par nom (`LLM_PROVIDERS`, fichier YAML) : un PNJ en choisit un
    /// avec `llm.provider`.
    pub providers: std::collections::BTreeMap<String, ProviderSettings>,
    /// La taille que le propriétaire déclare pour un modèle (par son nom) : le harnais
    /// s'y adapte (`tier`). Un modèle absent est traité comme avant.
    pub tiers: std::collections::BTreeMap<String, ModelTier>,
    /// Jetons (entrée + sortie) qu'un PNJ peut dépenser par tranche de 24 h
    /// (`LLM_DAILY_TOKENS_PER_NPC`) ; au-delà, il reste scripté jusqu'à la fin de la tranche.
    /// 0 (défaut) : pas de plafond.
    pub daily_tokens_per_npc: u64,
    /// Dossier du lore (Markdown, `LLM_LORE_DIR`) ; absent = les PNJ n'ont que leur persona.
    pub lore_dir: Option<String>,
    /// La langue du lore (`LLM_LORE_LANGUAGE`, défaut `français`) : une phrase du joueur dans une autre langue
    /// y est traduite avant la recherche, si le personnage le demande (`llm.lore_translate`).
    pub lore_language: String,
    /// The code of that language (« fr »): a player whose game is set to it needs no translation of what he says.
    pub lore_lang: String,
    /// Phrases qu'un personnage ne dit jamais (`LLM_OUT_OF_CHARACTER`, un fichier, une par ligne) :
    /// une réplique qui en contient une est refusée, le modèle a un nouvel essai, puis le PNJ se tait.
    pub out_of_character: Vec<String>,
    /// Sel des alias de joueurs montrés au modèle (`LLM_ALIAS_SALT`) : à garder identique d'un
    /// redémarrage à l'autre pour qu'un joueur garde le même alias ; propre à votre déploiement
    /// pour qu'un fournisseur ne puisse pas recouper vos joueurs avec ceux d'un autre.
    pub alias_salt: String,
    /// Nom de la planète dans le service `weather` (`LLM_WEATHER_BODY`, ex. `SandBox`) : sans lui,
    /// les PNJ ne parlent pas de la météo. Un seul mot (le relais refuse les espaces).
    pub weather_body: Option<String>,
}

/// Le nom du serveur `LLM_BASE_URL`, quand on veut le nommer.
pub const DEFAULT_PROVIDER: &str = "default";

/// Un serveur de modèles compatible OpenAI, déclaré dans `LLM_PROVIDERS`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderSettings {
    /// Racine de l'API, `/v1` inclus.
    pub base_url: String,
    /// La **variable d'environnement** qui porte la clé (jamais la clé elle-même ici).
    #[serde(default)]
    pub api_key_env: Option<String>,
    /// La clé elle-même, posée dans le studio du client (jamais lue d'un fichier) ;
    /// elle passe avant `api_key_env`.
    #[serde(skip)]
    pub api_key: Option<String>,
    #[serde(default = "default_concurrency")]
    pub max_concurrency: usize,
    /// Budget d'un tour pour ce serveur ; absent = `LLM_TIMEOUT_MS`. Un serveur en
    /// ligne répond moins vite qu'un modèle local.
    #[serde(default)]
    pub timeout_ms: Option<u64>,
}

fn default_concurrency() -> usize {
    4
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProvidersFile {
    providers: std::collections::BTreeMap<String, ProviderSettings>,
}

/// Lit un fichier de fournisseurs (`LLM_PROVIDERS`).
pub fn load_providers(path: &str) -> Result<std::collections::BTreeMap<String, ProviderSettings>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path} : {e}"))?;
    let f: ProvidersFile = serde_yaml::from_str(&text).map_err(|e| format!("{path} : {e}"))?;
    if f.providers.contains_key(DEFAULT_PROVIDER) {
        return Err(format!("{path} : « {DEFAULT_PROVIDER} » désigne LLM_BASE_URL, choisir un autre nom"));
    }
    Ok(f.providers)
}

impl LlmSettings {
    /// Ce nom de fournisseur existe-t-il ?
    pub fn check_provider(&self, name: Option<&str>) -> Result<(), String> {
        match name {
            None | Some(DEFAULT_PROVIDER) => Ok(()),
            Some(p) if self.providers.contains_key(p) => Ok(()),
            Some(p) => Err(format!(
                "fournisseur de modèle inconnu : {p} (connus : {DEFAULT_PROVIDER}{})",
                self.providers.keys().map(|k| format!(", {k}")).collect::<String>()
            )),
        }
    }

    /// Le budget d'un tour sur ce fournisseur.
    pub fn timeout_for(&self, provider: Option<&str>) -> Duration {
        provider
            .and_then(|p| self.providers.get(p))
            .and_then(|p| p.timeout_ms)
            .map_or(self.timeout, Duration::from_millis)
    }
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
            max_free: 0,
            providers: Default::default(),
            tiers: Default::default(),
            daily_tokens_per_npc: 0,
            lore_dir: None,
            lore_language: "français".into(),
            lore_lang: "fr".into(),
            out_of_character: Vec::new(),
            alias_salt: String::new(),
            weather_body: None,
        }
    }
}

impl LlmSettings {
    /// The declared size of this model, if any.
    pub fn tier_of(&self, model: &str) -> Option<ModelTier> {
        self.tiers.get(model).copied()
    }

    pub fn from_env() -> Self {
        let d = Self::default();
        let non_empty = |name: &str| env::var(name).ok().filter(|v| !v.trim().is_empty());
        Self {
            enabled: env::var("LLM_ENABLED").is_ok_and(|v| v == "true" || v == "1"),
            base_url: non_empty("LLM_BASE_URL").map(|u| u.trim_end_matches('/').to_string()).unwrap_or(d.base_url),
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
            max_free: non_empty("LLM_MAX_FREE").and_then(|v| v.parse().ok()).unwrap_or(d.max_free),
            lore_dir: non_empty("LLM_LORE_DIR"),
            lore_language: non_empty("LLM_LORE_LANGUAGE").unwrap_or(d.lore_language),
            lore_lang: non_empty("LLM_LORE_LANG").map(|v| v.to_lowercase()).unwrap_or(d.lore_lang),
            weather_body: non_empty("LLM_WEATHER_BODY"),
            alias_salt: non_empty("LLM_ALIAS_SALT").unwrap_or_default(),
            out_of_character: non_empty("LLM_OUT_OF_CHARACTER")
                .map(|p| validate::load_phrases(&p).unwrap_or_else(|e| panic!("LLM_OUT_OF_CHARACTER : {e}")))
                .unwrap_or_default(),
            daily_tokens_per_npc: non_empty("LLM_DAILY_TOKENS_PER_NPC").and_then(|v| v.parse().ok()).unwrap_or(0),
            // Une erreur ici est une erreur de configuration : on refuse de démarrer.
            providers: non_empty("LLM_PROVIDERS")
                .map(|p| load_providers(&p).unwrap_or_else(|e| panic!("LLM_PROVIDERS : {e}")))
                .unwrap_or_default(),
            // La taille de `LLM_MODEL` : `small`, `medium` ou `large` (`LLM_MODEL_TIER`).
            tiers: non_empty("LLM_MODEL")
                .zip(non_empty("LLM_MODEL_TIER"))
                .map(|(m, t)| {
                    let tier = serde_json::from_value(serde_json::Value::String(t.trim().to_lowercase()))
                        .unwrap_or_else(|_| panic!("LLM_MODEL_TIER : small, medium ou large (reçu '{t}')"));
                    [(m, tier)].into()
                })
                .unwrap_or_default(),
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

    /// Le serveur qui sert ce modèle, parmi `LLM_PROVIDERS` ; `None` = `LLM_BASE_URL`.
    /// Avec un fournisseur, nommer aussi `model` (`LLM_MODEL` est celui du serveur local).
    #[serde(default)]
    pub provider: Option<String>,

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

    /// R8 : le modèle ne choisit plus un outil dans une liste libre mais un **numéro** dans le menu
    /// des actions faisables ce tour-ci (`llm/menu.rs`). Pour les petits modèles ; sans effet sur un
    /// grand (taille déclarée `large`), qui garde le choix libre. `false` par défaut : à activer là
    /// où le banc montre un gain.
    #[serde(default)]
    pub menu: bool,

    /// Une phrase du joueur qui ne retrouve aucun passage du lore (une autre langue que la sienne) est
    /// d'abord traduite dans la langue du lore (`LLM_LORE_LANGUAGE`), puis cherchée : un appel de plus au
    /// modèle, **seulement quand la recherche directe ne trouve rien**. `false` par défaut.
    #[serde(default)]
    pub lore_translate: bool,

    /// Whose notes and talks these are, when not the body's: a citizen of the crowd (`client::citizen`).
    #[serde(skip)]
    pub remembers_as: Option<uuid::Uuid>,
    /// Whom they are close to in their village, and how they call them (`client::ties`): their rumours come first.
    #[serde(skip)]
    pub close: Vec<(uuid::Uuid, String)>,
    /// Somebody came to talk to them: they turn and wave, and let them speak first.
    #[serde(skip)]
    pub lets_speak_first: bool,
    /// Where a citizen works (scene of the building), to answer it with no model (`npc::small_talk`).
    #[serde(skip)]
    pub workplace: Option<String>,

    /// Fiche de personnage complétant celle du rôle (3–5 traits, ton, savoirs).
    #[serde(default)]
    pub persona: Option<String>,

    /// Plafond d'un don d'argent (outil `pay`), en unités du jeu. `0` (défaut) : le PNJ
    /// ne donne jamais d'argent, même si `pay` figure dans `tools`.
    #[serde(default)]
    pub pay_max: u64,

    /// Ce qu'un même joueur peut recevoir de ce PNJ par tranche de 24 h. `0` (défaut) : `pay_max`,
    /// soit un seul don maximal par joueur et par jour : la parole d'un joueur ne vide pas la bourse.
    #[serde(default)]
    pub pay_per_player_day: u64,

    /// Échanges qu'un joueur doit avoir eus avec ce PNJ avant que celui-ci puisse accepter son amitié
    /// (outil `befriend`). Le PNJ ne propose jamais l'amitié lui-même : il n'accepte qu'une demande
    /// que le joueur a déjà envoyée par Social.
    #[serde(default = "default_befriend_min_talks")]
    pub befriend_min_talks: u32,

    /// Affinité (`mind::affinity`, -100..100) qu'un joueur doit inspirer pour que le PNJ accepte son amitié.
    /// Parler seul n'y mène pas (plafond 15) : il faut un geste aimable ou une promesse tenue.
    #[serde(default = "default_befriend_min_affinity")]
    pub befriend_min_affinity: i64,

    /// Affinité à partir de laquelle le PNJ propose lui-même son amitié, sans demande du joueur.
    #[serde(default = "default_befriend_offer_affinity")]
    pub befriend_offer_affinity: i64,

    /// Affinité requise pour qu'un don d'argent (`pay`) soit proposé, en plus de l'amitié.
    #[serde(default = "default_pay_min_affinity")]
    pub pay_min_affinity: i64,

    /// Ce que ce PNJ connaît du monde : étiquettes et noms de rôles du lore (`config/lore/`).
    /// Vide : seul le lore `public` sans rôle lui est accessible.
    #[serde(default)]
    pub knowledge: Vec<String>,

    /// Le PNJ connaît ce qui se passe autour de lui (missions ouvertes), lu des services du jeu
    /// par le relais de la gateway et gardé 5 minutes. `false` : il n'en parle pas.
    #[serde(default = "default_true")]
    pub world_facts: bool,

    /// La seule langue qu'il parle (« français », « langue des mineurs »…) : il répond toujours dans
    /// celle-ci, quelle que soit celle du joueur. Absent (défaut) : il répond dans la langue du joueur.
    #[serde(default)]
    pub language: Option<String>,

    /// Quelques répliques que ce personnage dirait (2 ou 3) : un petit modèle copie un exemple.
    #[serde(default)]
    pub examples: Vec<String>,

    /// Des répliques qu'il ne dirait jamais (1 ou 2), typiquement une formule d'assistant.
    #[serde(default)]
    pub counter_examples: Vec<String>,

    /// Ce qu'il dit quand le modèle ne peut pas répondre (panne, délai, budget du jour dépensé) à un
    /// joueur qui lui a parlé : jamais le silence. Une réplique après l'autre ; vide : il se tait.
    #[serde(default)]
    pub busy_lines: Vec<String>,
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
            remembers_as: None,
            close: Vec::new(),
            lets_speak_first: false,
            workplace: None,
            model: None,
            provider: None,
            max_tokens: default_max_tokens(),
            temperature: default_temperature(),
            cooldown_ms: default_cooldown_ms(),
            tools: default_tools(),
            vehicle: true,
            max_text_chars: default_max_text_chars(),
            reasoning_effort: default_reasoning_effort(),
            gate_actions: true,
            menu: false,
            lore_translate: false,
            persona: None,
            pay_max: 0,
            pay_per_player_day: 0,
            befriend_min_talks: default_befriend_min_talks(),
            befriend_min_affinity: default_befriend_min_affinity(),
            befriend_offer_affinity: default_befriend_offer_affinity(),
            pay_min_affinity: default_pay_min_affinity(),
            knowledge: Vec::new(),
            world_facts: true,
            language: None,
            examples: Vec::new(),
            counter_examples: Vec::new(),
            busy_lines: Vec::new(),
        }
    }
}

fn default_befriend_min_talks() -> u32 {
    5
}

fn default_befriend_min_affinity() -> i64 {
    20
}

fn default_befriend_offer_affinity() -> i64 {
    60
}

fn default_pay_min_affinity() -> i64 {
    50
}

impl LlmConfig {
    /// What one player may receive from this NPC per day: `pay_per_player_day`, else one maximal gift.
    pub fn pay_cap_per_player_day(&self) -> u64 {
        if self.pay_per_player_day > 0 {
            self.pay_per_player_day
        } else {
            self.pay_max
        }
    }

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
        // Le modèle par défaut (`LLM_MODEL`) est celui du serveur local, pas d'un autre.
        if self.provider.as_deref().is_some_and(|p| p != DEFAULT_PROVIDER)
            && self.model.as_deref().is_none_or(|m| m.trim().is_empty())
        {
            return bad("provider sans model : nommer le modèle de ce fournisseur".into());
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
    /// The size of the model this character speaks with, as declared.
    pub fn tier(&self, settings: &LlmSettings) -> Option<ModelTier> {
        settings.tier_of(self.effective_model(settings))
    }

    /// Its persona as the model gets it: with the tone, the examples and the language of its written dialogues
    /// (in game and in the studio's trial).
    pub fn persona_with(&self, dialogues: &crate::dialogue::Dialogues) -> String {
        let mut p = self.persona.clone().unwrap_or_default();
        if let Some(style) = dialogues.style() {
            p.push('\n');
            p.push_str(&style);
        }
        // His voice, shown by example: a small model copies what it is shown.
        let quote = |l: &[String]| {
            l.iter().take(3).map(|x| format!("« {} »", validate::sanitize_text(x))).collect::<Vec<_>>().join(" ; ")
        };
        if let Some(line) = self.language_line(dialogues.language().as_deref()) {
            p.push('\n');
            p.push_str(&line);
        }
        if !self.examples.is_empty() {
            p.push_str(&format!("\nTa façon de parler, par exemple : {}.", quote(&self.examples)));
        }
        if !self.counter_examples.is_empty() {
            p.push_str(&format!("\nTu ne dis jamais des choses comme : {}.", quote(&self.counter_examples)));
        }
        p
    }

    /// The line of the persona that fixes his language, when he has only one: an exception to the
    /// rule « answer in the player's language » (a foreigner, an alien, a villager with his dialect).
    /// `written`: the language its dialogues are written in; its own `llm.language` comes first.
    pub fn language_line(&self, written: Option<&str>) -> Option<String> {
        let lang = validate::sanitize_text(self.language.as_deref().or(written)?);
        (!lang.trim().is_empty()).then(|| {
            format!(
                "Exception à la règle de langue : tu ne parles que {lang}. Tu réponds toujours en {lang}, \
                 même si le joueur te parle autrement ; si tu ne le comprends pas, dis-le en {lang}."
            )
        })
    }

    /// Whether the model answers by a number in the menu of possible actions (R8): asked by the
    /// character, and never for a model declared large.
    pub fn menu_on(&self, settings: &LlmSettings) -> bool {
        self.menu && self.tier(settings) != Some(ModelTier::Large)
    }

    /// Whether the action tools wait for the phrase to ask them: the size of the model decides
    /// when it is declared, the character's `gate_actions` otherwise.
    pub fn gates_actions(&self, settings: &LlmSettings) -> bool {
        self.tier(settings).map_or(self.gate_actions, |t| t.gates_actions(self.gate_actions))
    }

    /// Tokens it may generate: its own limit, raised to what its model's size needs.
    pub fn tokens_for(&self, settings: &LlmSettings) -> u32 {
        self.tier(settings).map_or(self.max_tokens, |t| self.max_tokens.max(t.min_tokens()))
    }

    pub fn effective_model<'a>(&'a self, settings: &'a LlmSettings) -> &'a str {
        self.model.as_deref().filter(|m| !m.trim().is_empty()).unwrap_or(&settings.default_model)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_phrase_asked_again_reuses_its_translated_lore_search_without_a_model_call() {
        use crate::llm::backend::testing::FakeBackend;
        let page =
            "---\nid: eau\nniveau: public\ntags: [x]\n---\nLe puits du village est la seule source d'eau potable.\n";
        let store = std::sync::Arc::new(lore::Bm25Lore::new(lore::parse("t", page).unwrap()));
        let fake =
            std::sync::Arc::new(FakeBackend::replying(&[r#"{"text":"Où trouver de l'eau potable au puits ?"}"#]));
        let rt = LlmRuntime::new(
            LlmSettings { default_model: "m".into(), ..LlmSettings::default() },
            fake.clone(),
            None,
            crate::events::EventSink::disabled(),
        )
        .with_lore(Some((store, "v".into())));
        let cfg: LlmConfig = serde_yaml::from_str("lore_translate: true\nknowledge: [x]").unwrap();
        let first = rt.lore_for(&cfg, "Where can I find drinking water?", None).await;
        let again = rt.lore_for(&cfg, " where can I find drinking water? ", None).await;
        assert_eq!(first, again);
        assert_eq!(first.len(), 1);
        assert_eq!(fake.seen.lock().unwrap().len(), 1, "the second search cost no model call");
    }

    #[tokio::test]
    async fn a_player_in_the_language_of_the_lore_is_not_translated_one_in_another_is() {
        use crate::llm::backend::testing::FakeBackend;
        let page =
            "---\nid: eau\nniveau: public\ntags: [x]\n---\nLe puits du village est la seule source d'eau potable.\n";
        let store = std::sync::Arc::new(lore::Bm25Lore::new(lore::parse("t", page).unwrap()));
        let fake =
            std::sync::Arc::new(FakeBackend::replying(&[r#"{"text":"Où trouver de l'eau potable au puits ?"}"#]));
        let rt = LlmRuntime::new(
            LlmSettings { default_model: "m".into(), ..LlmSettings::default() },
            fake.clone(),
            None,
            crate::events::EventSink::disabled(),
        )
        .with_lore(Some((store, "v".into())));
        let cfg: LlmConfig = serde_yaml::from_str("lore_translate: true\nknowledge: [x]").unwrap();
        // The game says French, the lore is French: nothing to translate, so no call, and nothing found.
        assert!(rt.lore_for(&cfg, "Where can I find drinking water?", Some("fr")).await.is_empty());
        assert_eq!(fake.seen.lock().unwrap().len(), 0);
        // The game says English: the phrase is translated, then found.
        assert_eq!(rt.lore_for(&cfg, "Where can I find drinking water?", Some("en")).await.len(), 1);
        assert_eq!(fake.seen.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn only_so_many_characters_talk_with_the_model_at_once_and_a_place_frees_up_with_time() {
        let settings = LlmSettings { max_free: 2, ..LlmSettings::default() };
        let rt = LlmRuntime::new(
            settings,
            std::sync::Arc::new(backend::testing::FakeBackend::new(vec![])),
            None,
            crate::events::EventSink::log(),
        );
        let (a, b, c) = (uuid::Uuid::new_v4(), uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
        let t0 = std::time::Instant::now();
        assert!(rt.try_free_at(a, t0) && rt.try_free_at(b, t0));
        assert!(!rt.try_free_at(c, t0), "a third waits");
        assert!(rt.try_free_at(a, t0), "one in conversation keeps its place");
        let later = t0 + FREE_HOLD + Duration::from_secs(1);
        assert!(rt.try_free_at(c, later), "the conversations ended, a place is free");
        let unlimited = LlmRuntime::new(
            LlmSettings { max_free: 0, ..LlmSettings::default() },
            std::sync::Arc::new(backend::testing::FakeBackend::new(vec![])),
            None,
            crate::events::EventSink::log(),
        );
        assert!((0..20).all(|_| unlimited.try_free(uuid::Uuid::new_v4())), "0 is no limit");
    }

    #[tokio::test]
    async fn each_npc_is_sent_to_its_own_server() {
        use backend::{ChatMessage, ModelBackend, ModelOutput, ModelRequest, Router};
        struct Named(&'static str);
        #[async_trait::async_trait]
        impl ModelBackend for Named {
            async fn complete(&self, _: &ModelRequest) -> Result<ModelOutput, LlmError> {
                Ok(ModelOutput {
                    content: self.0.into(),
                    prompt_tokens: None,
                    completion_tokens: None,
                    latency: Duration::ZERO,
                })
            }
        }
        let r = Router {
            default: std::sync::Arc::new(Named("local")),
            named: [("groq".to_string(), std::sync::Arc::new(Named("groq")) as std::sync::Arc<dyn ModelBackend>)]
                .into(),
        };
        let req = |p: Option<&str>| ModelRequest {
            priority: gate::NORMAL,
            model: "m".into(),
            provider: p.map(str::to_string),
            messages: vec![ChatMessage::user("x")],
            max_tokens: 1,
            temperature: 0.0,
            reasoning_effort: None,
            schema: serde_json::json!({}),
        };
        assert_eq!(r.complete(&req(None)).await.unwrap().content, "local");
        assert_eq!(r.complete(&req(Some("default"))).await.unwrap().content, "local");
        assert_eq!(r.complete(&req(Some("groq"))).await.unwrap().content, "groq");
        assert!(r.complete(&req(Some("autre"))).await.is_err());
        let mut s = LlmSettings::default();
        s.providers.insert(
            "groq".into(),
            ProviderSettings {
                base_url: "https://x/v1".into(),
                api_key_env: None,
                api_key: None,
                max_concurrency: 1,
                timeout_ms: Some(20_000),
            },
        );
        assert!(s.check_provider(Some("groq")).is_ok() && s.check_provider(Some("autre")).is_err());
        assert_eq!(s.timeout_for(Some("groq")), Duration::from_secs(20));
        assert_eq!(s.timeout_for(None), s.timeout);
        let lone = LlmConfig { provider: Some("groq".into()), ..Default::default() };
        assert!(lone.validate().is_err(), "a provider goes with its model");
    }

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
    fn a_character_with_one_language_says_so_and_the_others_follow_the_player() {
        assert_eq!(LlmConfig::default().language_line(None), None, "default: the player's language is answered");
        let written = LlmConfig::default().language_line(Some("français")).unwrap();
        assert!(written.contains("tu ne parles que français"), "the language of his dialogues binds him: {written}");
        let c: LlmConfig = serde_yaml::from_str("language: la langue des mineurs").unwrap();
        let line = c.language_line(Some("français")).unwrap();
        assert!(
            line.contains("tu ne parles que la langue des mineurs") && line.contains("Exception"),
            "his own comes first: {line}"
        );
        let blank = LlmConfig { language: Some("  ".into()), ..Default::default() };
        assert_eq!(blank.language_line(None), None);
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

    /// Aucune variable `LLM_*` : le service démarre avec le LLM coupé.
    #[test]
    fn without_any_env_the_llm_is_off() {
        let s = LlmSettings::default();
        assert!(!s.enabled);
        assert!(s.default_model.is_empty());
        assert!(s.api_key.is_none());
    }

    /// Un spec sérialisé sans LLM ne change pas : `llm: null` est relu comme `None`.
    #[test]
    fn spec_round_trips_without_llm() {
        let spec: crate::npc::spec::NpcSpec = serde_json::from_value(serde_json::json!({ "uuid": "u" })).unwrap();
        assert!(spec.llm.is_none());
        let back: crate::npc::spec::NpcSpec = serde_json::from_value(serde_json::to_value(&spec).unwrap()).unwrap();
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
