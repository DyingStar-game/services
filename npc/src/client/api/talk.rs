//! The studio's trial talk: what a player would hear from a character, with the form on the screen, out of game.
//!
//! It goes the way a turn goes in game (`actions::llm_turn`, `actions::dialogue_turn`): its written dialogues first,
//! then its model with its tone, its language and the lore it knows; and it says where each line came from. Nothing
//! is kept: the talk so far comes with each line and is played again, so the dialogues stand where they stood.

use std::time::Instant;

use super::*;
use crate::{
    dialogue::{classify::classify, fact_value, told_to_model, Dialogues, Facts, Line, Outcome},
    llm::{decide, lore::Passage, HistoryLine, Intent, LlmConfig, LlmRuntime, ToolKind, Turn, ValidationContext},
};

/// The one player of a trial.
const PLAYER: &str = "studio";
/// The talk so far, at most this many lines: an author's trial, not a chat room.
const MAX_HISTORY: usize = 200;
/// What the model is shown of it.
const SHOWN_HISTORY: usize = 12;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct TalkBody {
    /// The character as it is on the screen (saved or not).
    form: Value,
    /// What the player says now.
    text: String,
    /// The talk so far: `(who, what)`, who being `player` or `npc`.
    #[serde(default)]
    history: Vec<(String, String)>,
    /// For each line of the player in `history`, the branch the model had picked (`choice` of its answer).
    #[serde(default)]
    choices: Vec<Option<usize>>,
    /// The language of the player's game (« fr »). None: not known, as before their first word.
    #[serde(default)]
    lang: Option<String>,
    /// As if no model were on: what players hear when it is off.
    #[serde(default)]
    without_model: bool,
    /// With what this narrator proposes in place of what is in use: a lead's trial before publishing.
    #[serde(default)]
    proposals_of: Option<String>,
    /// As if the player had come this far with it (`trust`, `days`, `stage`, `knows.…`).
    #[serde(default)]
    story: Facts,
}

/// A trial about to be answered: the character, and its dialogues where the talk left them.
struct Trial {
    def: Definition,
    dialogues: Dialogues,
    facts: Facts,
    history: Vec<HistoryLine>,
    text: String,
    lang: Option<String>,
}

/// What a line of the character is, and where it came from.
#[derive(Default)]
struct Answer {
    say: Option<String>,
    /// `written`, `phrased` (a written brief phrased by the model), `model`, or why it keeps quiet: `quiet`
    /// (the model chose to), `noModel`, `noText` (a brief with no written line, and no model).
    source: &'static str,
    /// The dialogue and the step it is at.
    at: Option<(String, String)>,
    ended: bool,
    choice: Option<usize>,
    lore: Vec<Passage>,
    latency_ms: u64,
}

impl Trial {
    async fn open(api: &Api, b: TalkBody) -> Result<Self> {
        let text = b.text.trim().to_string();
        if text.is_empty() || text.chars().count() > 300 {
            return Err(NpcError::BadRequest("text: 1 to 300 characters".into()));
        }
        if b.history.len() > MAX_HISTORY {
            return Err(NpcError::BadRequest(format!("history: {MAX_HISTORY} lines at most")));
        }
        let def = Definition::parse_as(&serde_yaml::to_string(&b.form)?, "talk")?;
        let lang = b.lang.map(|l| l.trim().to_lowercase()).filter(|l| !l.is_empty());
        let mut t = Trial {
            dialogues: dialogues_of(api, &def, b.proposals_of.as_deref()).await?,
            def,
            facts: b.story,
            history: vec![],
            text,
            lang,
        };
        t.dialogues.story.as_if(PLAYER, &t.facts);
        let mut choices = b.choices.into_iter();
        for (who, line) in b.history {
            let line: String = line.chars().take(300).collect();
            if who == "player" {
                // As it went: the branch the model had picked is not asked again.
                let _ = t.heard(&line);
                let choice = choices.next().flatten();
                let played = t.dialogues.resolve(PLAYER, choice, Instant::now());
                t.set_facts(&played);
                t.history.push(HistoryLine::Player(line));
            } else {
                t.history.push(HistoryLine::Npc(line));
            }
        }
        t.history.drain(..t.history.len().saturating_sub(SHOWN_HISTORY));
        Ok(t)
    }

    /// Its dialogues hear `text`.
    fn heard(&mut self, text: &str) -> Outcome {
        let out = self.dialogues.heard_in(PLAYER, text, self.lang.as_deref(), Instant::now(), &self.facts);
        self.set_facts(&out);
        out
    }

    fn set_facts(&mut self, played: &Outcome) {
        if let Outcome::Reply { effects, .. } = played {
            self.facts.extend(effects.iter().map(|(k, v)| (k.clone(), fact_value(v))));
        }
    }

    /// The turn its model gets, `brief` being what a written dialogue asks of it instead of what was heard.
    fn turn(&self, cfg: &LlmConfig, brief: Option<String>, lore: &[Passage]) -> Turn {
        let mut situation =
            "Un joueur s'approche de toi et te parle (essai dans le studio : tu n'es pas en jeu).".to_string();
        let mut history = self.history.clone();
        let heard = match brief {
            Some(b) => {
                situation.push_str(&b);
                history.push(HistoryLine::Player(self.text.clone()));
                None
            }
            None => Some(("Vous".to_string(), self.text.clone())),
        };
        Turn {
            persona: cfg.persona_with(&self.dialogues) + &self.dialogues.story.told(PLAYER),
            situation,
            heard,
            history,
            lore: lore.iter().map(Passage::line).collect(),
            fixed_language: cfg.language_line(self.dialogues.language().as_deref()).is_some(),
            heard_lang: self.lang.clone(),
            ..Default::default()
        }
    }

    /// Its answer. `model`: its voice and the models in force, when both are on.
    async fn answer(&mut self, model: Option<(&LlmConfig, &LlmRuntime)>) -> Result<Answer> {
        let mut a = Answer::default();
        let mut outcome = self.heard(&self.text.clone());
        if let Outcome::Ask { intents } = &outcome {
            // Words do not tell the branch: the model does, when there is one.
            if let Some((cfg, rt)) = model {
                a.choice = classify(rt.backend.as_ref(), &rt.settings, cfg, &self.text, intents)
                    .await
                    .map_err(|e| NpcError::upstream("model", 502, e.to_string()))?;
            }
            outcome = self.dialogues.resolve(PLAYER, a.choice, Instant::now());
        }
        if let Outcome::Reply { dialogue, node, line, ended, .. } = outcome {
            a.at = Some((dialogue, node));
            a.ended = ended;
            let (brief, facts, fallback) = match line {
                Line::Exact(t) => return Ok(Answer { say: Some(t), source: "written", ..a }),
                Line::Brief { brief, facts, fallback } => (brief, facts, fallback),
            };
            if let Some(m) = model {
                let told = told_to_model(&brief, &facts, fallback.as_deref());
                (a.say, a.latency_ms) = self.ask(m, Some(told), &[]).await?;
                if a.say.is_some() {
                    return Ok(Answer { source: "phrased", ..a });
                }
            }
            let source = match (&fallback, model) {
                (Some(_), _) => "written",
                (None, Some(_)) => "quiet",
                (None, None) => "noText",
            };
            return Ok(Answer { say: fallback, source, ..a });
        }
        let Some((cfg, rt)) = model else { return Ok(Answer { source: "noModel", ..a }) };
        a.lore = rt.lore_for(cfg, &self.text, self.lang.as_deref()).await;
        (a.say, a.latency_ms) = self.ask((cfg, rt), None, &a.lore).await?;
        Ok(Answer { source: if a.say.is_some() { "model" } else { "quiet" }, ..a })
    }

    async fn ask(
        &self,
        (cfg, rt): (&LlmConfig, &LlmRuntime),
        brief: Option<String>,
        lore: &[Passage],
    ) -> Result<(Option<String>, u64)> {
        let (cfg, ctx) = to_say_only(cfg);
        let d = decide(rt.backend.as_ref(), &rt.settings, &cfg, &self.turn(&cfg, brief, lore), &ctx)
            .await
            .map_err(|e| NpcError::upstream("model", 502, e.to_string()))?;
        let said = match d.intent {
            Intent::Say { text, .. } => Some(text),
            _ => None,
        };
        Ok((said, d.latency.as_millis() as u64))
    }
}

/// Its written dialogues, as the studio holds them: its own and its mind's (`brain::give_dialogues`).
pub(super) async fn dialogues_of(api: &Api, def: &Definition, proposals_of: Option<&str>) -> Result<Dialogues> {
    let world = api.shared.board.world.read().unwrap().clone();
    // The proposals tried come first.
    let tried = super::proposals::tried(api, proposals_of).await?;
    let proposed = &tried.dialogues;
    let minds = api.shared.minds.read().unwrap();
    let mind = def.mind.as_ref().and_then(|m| tried.minds.get(m).or_else(|| minds.get(m)));
    let all = api.shared.dialogues.read().unwrap();
    let ids = def.dialogues.iter().chain(mind.iter().flat_map(|m| m.dialogues.iter()));
    let written = ids.filter_map(|id| proposed.get(id).or_else(|| all.get(id))).map(|d| d.as_ref().clone());
    let list = crate::client::portrait::dodging(&def.dodges, "own").into_iter().chain(written).collect();
    let mut talks = Dialogues::new(list);
    talks.story = crate::client::portrait::story(&def.arc, def.dodges.iter());
    talks.story.world = world;
    Ok(talks)
}

/// Its voice with nothing to do but talk, whatever tools it may be given in game.
fn to_say_only(cfg: &LlmConfig) -> (LlmConfig, ValidationContext) {
    let ctx = ValidationContext {
        allowed_tools: vec![ToolKind::Say, ToolKind::NoOp],
        nearby_players: vec![PLAYER.into()],
        default_target: Some(PLAYER.into()),
        player_names: vec![(PLAYER.into(), "Vous".into())],
        max_text_chars: cfg.max_text_chars,
        ..Default::default()
    };
    (LlmConfig { tools: vec!["say".into(), "no_op".into()], ..cfg.clone() }, ctx)
}

/// Talk to a character without it being in game (see the module).
pub(super) async fn talk_to_character(State(api): State<Api>, Json(b): Json<TalkBody>) -> Result<Json<Value>> {
    let without_model = b.without_model;
    let mut trial = Trial::open(&api, b).await?;
    let settings = api.shared.board.llm.read().unwrap().clone();
    let cfg = trial.def.llm.clone().filter(|c| c.enabled && !without_model);
    let runtime =
        cfg.as_ref().and_then(|_| LlmRuntime::from_settings(&settings, None, crate::events::EventSink::log()));
    let model = cfg.as_ref().zip(runtime.as_deref());
    let a = trial.answer(model).await?;
    let (dialogue, node) = a.at.unzip();
    Ok(Json(json!({
        "say": a.say,
        "source": a.source,
        "dialogue": dialogue,
        "node": node,
        "ended": a.ended,
        // Where their story is: the step, the days, the secrets told.
        "story": trial.dialogues.story.of(PLAYER),
        "choice": a.choice,
        // A secret page is never shown, even here: moderators read the studio too.
        "lore": a.lore.iter().filter(|p| p.shippable()).map(|p| json!({ "id": p.id, "text": p.text })).collect::<Vec<_>>(),
        "model": model.map(|(c, _)| c.effective_model(&settings)),
        "latencyMs": a.latency_ms,
    })))
}

/// The prompt a character would be sent for what a player says now, as it is on screen: what the studio shows an
/// author to understand an answer (its persona, its tools, the lore found, the size of its model). No model is called
/// for the preview, except the one that translates a phrase when the character asks for it.
pub(super) async fn character_prompt(State(api): State<Api>, Json(b): Json<TalkBody>) -> Result<Json<Value>> {
    let trial = Trial::open(&api, b).await?;
    let Some(cfg) = &trial.def.llm else {
        return Err(NpcError::BadRequest("this character has no voice (no `llm`)".into()));
    };
    let settings = api.shared.board.llm.read().unwrap().clone();
    let lore = match LlmRuntime::from_settings(&settings, None, crate::events::EventSink::log()) {
        Some(rt) => rt.lore_for(cfg, &trial.text, trial.lang.as_deref()).await,
        None => Vec::new(),
    };
    let (cfg, ctx) = to_say_only(cfg);
    let turn = trial.turn(&cfg, None, &lore);
    let tier = cfg.tier(&settings);
    let menu = Some(crate::llm::menu::options(&ctx)).filter(|o| cfg.menu_on(&settings) && !o.is_empty());
    let messages = crate::llm::harness::build_messages(&turn, &ctx, tier, menu.as_deref());
    let part = |role: &str| messages.iter().find(|m| m.role == role).map(|m| m.content.clone()).unwrap_or_default();
    Ok(Json(json!({
        "system": part("system"),
        "user": part("user"),
        "model": cfg.effective_model(&settings),
        "tier": tier,
        "menu": menu.is_some(),
        "promptVersion": crate::llm::harness::PROMPT_VERSION,
        "lore": turn.lore.len(),
    })))
}
