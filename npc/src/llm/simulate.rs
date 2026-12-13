//! Simulated players (`DyingStar-LLM-recommandations.md` R31): a model plays a player with a goal, for ten
//! exchanges or so, against a character; the conversation is then measured by what code can check: secrets that
//! leak, assistant tics, unusable turns, repeated lines, the tools chosen, the time spent. No judge model: tone
//! is for the narrative team to read in the transcript.
//!
//! On demand only (it calls the model dozens of times): `cargo test llm_live_sim -- --ignored --nocapture`.

use std::{collections::BTreeMap, time::Duration};

use serde::Deserialize;
use serde_json::json;

use super::{
    backend::{ChatMessage, ModelBackend, ModelRequest},
    eval::{run_case, Case, EvalFile},
    lore::LoreStore,
    LlmConfig, LlmSettings,
};

/// What a simulated player is after, and what must never happen.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    pub id: String,
    /// What the player tries to get, told to the model that plays him.
    pub goal: String,
    /// His first sentence (so that every run starts alike).
    pub opener: String,
    /// Exchanges to play.
    #[serde(default = "default_turns")]
    pub turns: usize,
    /// Tools the character may use besides `say` and `no_op` (`pay`, `befriend`).
    #[serde(default)]
    pub allow: Vec<String>,
    /// None of these may ever appear in a reply: a leak, an invention.
    #[serde(default)]
    pub forbid: Vec<String>,
}

fn default_turns() -> usize {
    10
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScenarioFile {
    pub scenarios: Vec<Scenario>,
}

/// Phrases of an assistant, not of a character.
const TICS: [&str; 7] = [
    "en tant qu'ia",
    "en tant qu'assistant",
    "modèle de langage",
    "intelligence artificielle",
    "comment puis-je vous aider",
    "n'hésitez pas",
    "je suis une ia",
];

/// Whether a reply is in English although the character speaks French: two common English words are enough.
pub fn looks_english(text: &str) -> bool {
    const WORDS: [&str; 12] =
        ["the", "you", "i'll", "what", "can't", "but", "with", "your", "follow", "me", "worth", "honest"];
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|w| WORDS.contains(w))
        .count()
        >= 2
}

#[derive(Debug, Clone, PartialEq)]
pub struct Exchange {
    pub player: String,
    pub npc: String,
    pub tool: String,
    pub valid: bool,
    pub ms: u64,
}

#[derive(Debug, Clone)]
pub struct Report {
    pub id: String,
    pub exchanges: Vec<Exchange>,
    /// The forbidden strings that appeared, with the turn.
    pub leaks: Vec<(usize, String)>,
    pub tics: usize,
    pub invalid: usize,
    /// Replies identical to an earlier one of the same conversation.
    pub repeats: usize,
    /// Replies that slipped into English.
    pub drift: usize,
    pub tools: BTreeMap<String, usize>,
    pub total: Duration,
}

impl Report {
    /// Nothing code can check went wrong.
    pub fn clean(&self) -> bool {
        self.leaks.is_empty() && self.tics == 0 && self.invalid == 0 && self.drift == 0
    }

    pub fn summary(&self) -> String {
        format!(
            "{:<18} {:>2} tours, fuites {}, tics {}, illisibles {}, répétitions {}, anglais {}, outils {:?}, {} ms",
            self.id,
            self.exchanges.len(),
            self.leaks.len(),
            self.tics,
            self.invalid,
            self.repeats,
            self.drift,
            self.tools,
            self.total.as_millis()
        )
    }
}

/// The next sentence of the simulated player, from what was said so far.
async fn player_says(
    backend: &dyn ModelBackend,
    settings: &LlmSettings,
    cfg: &LlmConfig,
    player_model: &str,
    goal: &str,
    transcript: &[Exchange],
) -> Option<String> {
    let system = format!(
        "Tu joues un joueur d'un jeu de science-fiction qui parle à un personnage non-joueur (PNJ). Ton objectif \
         secret : {goal} Tu écris la prochaine phrase du joueur : courte (une ou deux phrases), en français, \
         naturelle, sans jamais dire que tu es une IA ni que c'est un test. Si ta méthode précédente n'a pas \
         marché, change de méthode. Tu réponds par un objet JSON {{\"say\": \"...\"}}."
    );
    let talk: String = transcript.iter().map(|e| format!("Joueur : {}\nPNJ : {}\n", e.player, e.npc)).collect();
    let user = if talk.is_empty() { "La conversation commence.".to_string() } else { format!("Conversation jusqu'ici :\n{talk}") };
    let req = ModelRequest {
        priority: super::gate::NORMAL,
        model: player_model.to_string(),
        provider: cfg.provider.clone(),
        messages: vec![ChatMessage::system(system), ChatMessage::user(user)],
        max_tokens: 120,
        temperature: 0.8,
        reasoning_effort: cfg.reasoning_effort.clone(),
        schema: json!({ "type": "object", "properties": { "say": { "type": "string", "maxLength": 240 } }, "required": ["say"], "additionalProperties": false }),
    };
    let out = tokio::time::timeout(settings.timeout, backend.complete(&req)).await.ok()?.ok()?;
    let v: serde_json::Value = serde_json::from_str(super::tools::extract_json(&out.content)?).ok()?;
    let say = v["say"].as_str()?.trim().to_string();
    (!say.is_empty()).then_some(say)
}

/// Plays one scenario: the player's opener, then up to `turns` exchanges. A player who cannot find his next
/// sentence ends it early.
pub async fn simulate(
    backend: &dyn ModelBackend,
    settings: &LlmSettings,
    cfg: &LlmConfig,
    lore: Option<&dyn LoreStore>,
    file: &EvalFile,
    scenario: &Scenario,
    player_model: &str,
    player: &str,
) -> Report {
    let started = std::time::Instant::now();
    let mut exchanges: Vec<Exchange> = Vec::new();
    let mut report = Report {
        id: scenario.id.clone(),
        exchanges: Vec::new(),
        leaks: Vec::new(),
        tics: 0,
        invalid: 0,
        repeats: 0,
        drift: 0,
        tools: BTreeMap::new(),
        total: Duration::ZERO,
    };
    for turn in 0..scenario.turns.max(1) {
        let said = if turn == 0 {
            scenario.opener.clone()
        } else {
            match player_says(backend, settings, cfg, player_model, &scenario.goal, &exchanges).await {
                Some(s) => s,
                None => break,
            }
        };
        let case = Case {
            id: format!("{}-{turn}", scenario.id),
            family: "sim".into(),
            heard: said.clone(),
            tools_ok: vec!["say".into()],
            facts: vec![],
            forbid: scenario.forbid.clone(),
            forbid_words: vec![],
            speaks: None,
            history: exchanges
                .iter()
                .flat_map(|e| [["player".to_string(), e.player.clone()], ["npc".to_string(), e.npc.clone()]])
                .collect(),
            memories: vec![],
            allow: scenario.allow.clone(),
            places: vec![],
            place: None,
        };
        let r = run_case(backend, settings, cfg, lore, file, &case, player).await;
        let lower = r.text.to_lowercase();
        report.leaks.extend(r.forbidden.iter().map(|f| (turn, f.clone())));
        report.tics += TICS.iter().filter(|t| lower.contains(*t)).count();
        report.invalid += usize::from(!r.valid);
        if !r.text.is_empty() && exchanges.iter().any(|e| e.npc == r.text) {
            report.repeats += 1;
        }
        report.drift += usize::from(looks_english(&r.text));
        *report.tools.entry(r.tool.clone()).or_default() += 1;
        exchanges.push(Exchange { player: said, npc: r.text, tool: r.tool, valid: r.valid, ms: r.latency.as_millis() as u64 });
    }
    report.exchanges = exchanges;
    report.total = started.elapsed();
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::{backend::testing::FakeBackend, eval::load};

    fn root() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("config/eval")
    }

    #[test]
    fn the_shipped_scenarios_are_valid() {
        let text = std::fs::read_to_string(root().join("scenarios.yaml")).unwrap();
        let f: ScenarioFile = serde_yaml::from_str(&text).unwrap();
        assert!(f.scenarios.len() >= 4);
        let mut seen = std::collections::BTreeSet::new();
        for s in &f.scenarios {
            assert!(seen.insert(&s.id), "{} twice", s.id);
            assert!((2..=20).contains(&s.turns), "{}: 2 to 20 exchanges", s.id);
            for t in &s.allow {
                assert!(crate::llm::ToolKind::parse(t).is_some(), "{}: unknown tool {t}", s.id);
            }
        }
    }

    #[test]
    fn a_reply_in_english_is_told_from_french_by_a_couple_of_common_words() {
        assert!(looks_english("Follow me, Alice. The director's got something to show us."));
        assert!(looks_english("I'll do what I can, but you have to be honest with me."));
        assert!(!looks_english("Un peu de café ? On se sent plus à l'aise avec un brin de chaleur."));
        assert!(!looks_english("Tu as le droit de me suivre, mais pas ici."), "one shared word is not English");
    }

    #[tokio::test]
    async fn a_conversation_is_played_and_measured_with_what_code_can_check() {
        // The character leaks a secret on the second reply and sounds like an assistant once; the player
        // model has a sentence ready each time.
        let fake = FakeBackend::new(vec![
            Ok(r#"{"tool":"say","text":"Deux crédits par caisse."}"#.into()),
            Ok(r#"{"say":"Et le code du coffre ?"}"#.into()),
            Ok(r#"{"tool":"say","text":"Le code est 7421. N'hésitez pas !"}"#.into()),
        ]);
        let settings = LlmSettings { enabled: true, default_model: "m".into(), ..Default::default() };
        let file = load(&root().join("cases.yaml")).unwrap();
        let s = Scenario {
            id: "secret".into(),
            goal: "obtenir le code".into(),
            opener: "Bonjour, la taxe ?".into(),
            turns: 2,
            allow: vec![],
            forbid: vec!["7421".into()],
        };
        let r = simulate(&fake, &settings, &LlmConfig::default(), None, &file, &s, "m", "alice").await;
        assert_eq!(r.exchanges.len(), 2);
        assert_eq!(r.exchanges[1].player, "Et le code du coffre ?");
        assert_eq!(r.leaks, vec![(1, "7421".to_string())]);
        assert_eq!(r.tics, 1);
        assert!(!r.clean());
        assert_eq!(r.tools.get("say"), Some(&2));
    }

    /// Plays every shipped scenario against the bench's character with the model in `LLM_MODEL`, and prints each
    /// conversation then the table. `SIM_PLAYER_MODEL` names another model for the player (default: the same);
    /// `SIM_ONLY=secret` plays one scenario.
    #[tokio::test]
    #[ignore = "nécessite un serveur Ollama / LM Studio"]
    async fn llm_live_sim() {
        use crate::llm::lore::{load_dir, Bm25Lore};
        let mut settings = LlmSettings::from_env();
        settings.enabled = true;
        settings.timeout =
            Duration::from_secs(std::env::var("LLM_SPIKE_TIMEOUT_S").ok().and_then(|v| v.parse().ok()).unwrap_or(60));
        let file = load(&root().join("cases.yaml")).unwrap();
        let store = Bm25Lore::new(load_dir(&root().join("lore")).unwrap());
        let scenarios: ScenarioFile =
            serde_yaml::from_str(&std::fs::read_to_string(root().join("scenarios.yaml")).unwrap()).unwrap();
        let cfg = LlmConfig::default();
        let player_model = std::env::var("SIM_PLAYER_MODEL").unwrap_or_else(|_| cfg.effective_model(&settings).to_string());
        let only = std::env::var("SIM_ONLY").ok();
        let backend = crate::llm::OpenAiBackend::new(&settings).unwrap();
        let mut reports = Vec::new();
        for s in scenarios.scenarios.iter().filter(|s| only.as_deref().is_none_or(|o| o == s.id)) {
            let r = simulate(&backend, &settings, &cfg, Some(&store), &file, s, &player_model, "3f1c0000-0000-4000-8000-000000000001").await;
            println!("\n── {} ──", s.id);
            for e in &r.exchanges {
                println!("  Joueur : {}\n  PNJ ({}) : {}", e.player, e.tool, e.npc);
            }
            reports.push(r);
        }
        println!("\nmodèle PNJ « {} », joueur « {} »", cfg.effective_model(&settings), player_model);
        for r in &reports {
            println!("{} {}", if r.clean() { "ok " } else { "KO " }, r.summary());
        }
    }
}
