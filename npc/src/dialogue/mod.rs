//! Dialogue trees (`docs/NPC_DIALOGUES.md`): conversations a game master writes,
//! played on what players type. Each node says a line word for word, or gives
//! the model a brief it phrases in the NPC's own voice; the written lines and the
//! tree's style also teach the model how the NPC speaks.
//!
//! Pure: what was heard in, what to answer out. Speaking, and asking the model
//! to phrase a brief or to tell which branch a free sentence means, is the
//! caller's (`actions::llm_turn`).

pub mod classify;
pub mod story;
pub mod translate;

use std::{
    collections::{BTreeMap, HashMap},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};

use crate::error::{NpcError, Result};

pub const FORMAT_VERSION: u32 = 1;
pub const MAX_BYTES: usize = 512 * 1024;
const MAX_LINE: usize = 400;
const MAX_BRIEF: usize = 1000;
/// A conversation left this long is over.
pub const IDLE: Duration = Duration::from_secs(300);

// ─── As written ─────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DialogueFile {
    pub format_version: u32,
    /// Its name, unique among an NPC's dialogues.
    pub id: String,
    /// How the NPC speaks, for the model, in and out of this tree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<Style>,
    /// Names and words kept as they are when the dialogue is translated (places, corporations).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub glossary: Vec<String>,
    /// The same tree in other languages, translated by the studio and read by the author
    /// (`translate.rs`), by language (`en`, `español`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub translations: BTreeMap<String, translate::Translation>,
    /// Short lines said with no model and no tree, by occasion (`greeting`, `busy`), for the NPC to
    /// never be silent: a player who arrives, a model that is busy. Variants are rotated and not repeated
    /// within [`BARK_REPEAT`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub barks: BTreeMap<String, Vec<String>>,
    /// What opens it.
    pub start: Start,
    pub nodes: BTreeMap<String, NodeDef>,
    /// Where the studio draws each node (`x`, `y`); nothing to the game.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub layout: BTreeMap<String, [f64; 2]>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Style {
    /// A few words: `bourru mais juste`, `parle en vieux marin`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tone: Option<String>,
    /// The only language the NPC speaks, the one its words are written in: `français`, `la langue
    /// des mineurs`. The words that open a tree are of that language, and the model that fills the
    /// gaps between the trees speaks it too, whatever the player writes in. Absent: the player's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// Exchanges in its voice, shown to the model as examples.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub examples: Vec<Example>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Example {
    pub player: String,
    pub npc: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Start {
    /// Words or phrases that open it, any of them (`travail`, `une mission`).
    /// Empty: only a game master or a goal opens it.
    #[serde(default, rename = "match", skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<String>,
    /// What a sentence that opens it means, for the model when no word matches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intent: Option<String>,
    /// The first node.
    pub node: String,
    /// It opens only when these hold (`has.quest`, `need.hunger > 60`, `!done.welcome`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub when: Vec<String>,
    /// Once per player (a quest given once).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub once: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeDef {
    /// Said word for word; with `llm` too, said only without a model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub say: Option<String>,
    /// A brief the model phrases (what to say, not how).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub llm: Option<String>,
    /// Facts the model may use for a brief, and only those.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub facts: Vec<String>,
    /// Facts of the NPC's mind this node sets (`has.quete: true`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub effects: BTreeMap<String, serde_yaml::Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<ChoiceDef>,
    /// When the player's answer fits no choice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub otherwise: Option<OtherwiseDef>,
    /// A gesture of the game's emote wheel played with the line (`yes`, `no`, `dance`…: `gateway::act::EMOTES`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emote: Option<String>,
    /// The conversation stops after this node.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub end: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChoiceDef {
    #[serde(default, rename = "match", skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<String>,
    /// What an answer for this choice means, for the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intent: Option<String>,
    pub to: String,
    /// The choice is there only when these hold.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub when: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OtherwiseDef {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub say: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub llm: Option<String>,
    /// Where to go (default: stay, asking again).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

// ─── Compiled ───────────────────────────────────────────────────────────────

/// What a node makes the NPC say.
#[derive(Debug, Clone, PartialEq)]
pub enum Line {
    /// Word for word.
    Exact(String),
    /// For the model to phrase, with only these facts; `fallback` (the node's
    /// `say`) is said when there is no model, and shown to it as an example.
    Brief { brief: String, facts: Vec<String>, fallback: Option<String> },
}

/// What the model is told of a [`Line::Brief`], after the situation: the same in game and in the studio's trial.
pub fn told_to_model(brief: &str, facts: &[String], fallback: Option<&str>) -> String {
    let mut b = format!("\nTu suis un dialogue écrit. Consigne pour ta réplique : {brief}.");
    if !facts.is_empty() {
        b.push_str(&format!(" Faits que tu peux donner, et aucun autre : {}.", facts.join(" ; ")));
    }
    if let Some(f) = fallback {
        b.push_str(&format!(" Exemple de réplique, à dire avec tes mots : « {f} »."));
    }
    b.push_str(" Réponds en une ou deux phrases, avec ta façon de parler.");
    b
}

/// The value a fact set by a node has for conditions (a yes is 1, a text is nothing).
pub fn fact_value(v: &serde_yaml::Value) -> f64 {
    v.as_f64().or_else(|| v.as_bool().map(|b| f64::from(u8::from(b)))).unwrap_or(0.0)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    words: Vec<Vec<String>>,
    pub intent: Option<String>,
    to: usize,
    when: Vec<Cond>,
}

/// What the NPC knows, for conditions: its mind's inputs and the facts its
/// conversations set (`dialogue_facts`). Absent = 0.
pub type Facts = HashMap<String, f64>;

/// What is this player's alone (`done.<dialogue>`, `knows.<secret>`, `stage`…): see [`story`].
/// A condition on facts: `has.x`, `!has.x`, `need.hunger > 60`.
#[derive(Debug, Clone, PartialEq)]
pub struct Cond {
    name: String,
    cmp: crate::mind::model::Cmp,
    value: f64,
}

impl Cond {
    pub fn parse(text: &str) -> Result<Self> {
        use crate::mind::model::Cmp;
        let t = text.trim();
        let (name, cmp, value) = if let Some(n) = t.strip_prefix('!') {
            (n.trim(), Cmp::Eq, 0.0)
        } else if let Some((n, op, v)) =
            [">=", "<=", "!=", "==", ">", "<"].iter().find_map(|op| t.split_once(op).map(|(n, v)| (n, *op, v)))
        {
            let value: f64 = v.trim().parse().map_err(|_| bad(format!("'{text}': a number after {op}")))?;
            let cmp = match op {
                ">=" => Cmp::Ge,
                "<=" => Cmp::Le,
                "!=" => Cmp::Ne,
                "==" => Cmp::Eq,
                ">" => Cmp::Gt,
                _ => Cmp::Lt,
            };
            (n.trim(), cmp, value)
        } else {
            (t, Cmp::Ne, 0.0)
        };
        let done = name.strip_prefix(story::DONE).is_some_and(|r| !r.is_empty());
        if !done && !story::is_told(name) {
            crate::mind::model::check_input(name).map_err(|e| bad(format!("condition '{text}': {e}")))?;
        }
        Ok(Self { name: name.to_string(), cmp, value })
    }

    /// Does it hold for these facts (an absent fact is 0)?
    pub fn test(&self, facts: &Facts) -> bool {
        self.holds(facts.get(&self.name).copied().unwrap_or(0.0))
    }

    fn holds(&self, v: f64) -> bool {
        use crate::mind::model::Cmp;
        match self.cmp {
            Cmp::Lt => v < self.value,
            Cmp::Le => v <= self.value,
            Cmp::Gt => v > self.value,
            Cmp::Ge => v >= self.value,
            Cmp::Eq => v == self.value,
            Cmp::Ne => v != self.value,
        }
    }
}

/// The facts conditions read, from an NPC's state: its mind's inputs (when it
/// has a mind) and what its conversations set.
pub fn dialogue_facts(state: &crate::npc::state::NpcState) -> Facts {
    let mut f: Facts =
        state.get(crate::mind::promise::INPUTS_KEY).and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
    for (k, v) in state.snapshot().board {
        if let Some(fact) = k.strip_prefix("fact:") {
            f.insert(
                fact.to_string(),
                v.as_f64().or_else(|| v.as_bool().map(|b| f64::from(u8::from(b)))).unwrap_or(0.0),
            );
        }
    }
    f
}

#[derive(Debug, Clone, PartialEq)]
struct Node {
    name: String,
    line: Line,
    effects: Vec<(String, serde_yaml::Value)>,
    emote: Option<String>,
    choices: Vec<Choice>,
    otherwise: Option<(Option<Line>, Option<usize>)>,
    end: bool,
}

/// A dialogue ready to play.
#[derive(Debug, Clone, PartialEq)]
pub struct Dialogue {
    pub id: String,
    pub style: Style,
    pub barks: BTreeMap<String, Vec<String>>,
    start_when: Vec<Cond>,
    start_words: Vec<Vec<String>>,
    pub start_intent: Option<String>,
    start: usize,
    once: bool,
    nodes: Vec<Node>,
    /// The same dialogue in each language of its reviewed translations (same nodes, same order): the
    /// player's game language picks one (`Dialogues::heard_in`). A draft is never played.
    variants: HashMap<String, Dialogue>,
    /// One line the client made (a dodge, who is who): having heard it is no part of a story.
    passing: bool,
}

impl Dialogue {
    pub fn passing(mut self) -> Self {
        self.passing = true;
        self
    }

    /// The same dialogue as it is played for whoever plays in `lang`: same nodes, same order.
    pub fn in_language(mut self, lang: &str, d: Dialogue) -> Self {
        self.variants.insert(lang.into(), d);
        self
    }
}

fn bad(m: String) -> NpcError {
    NpcError::BadRequest(m)
}

fn bounded(what: &str, s: &str, max: usize) -> Result<String> {
    let t = s.trim();
    if t.is_empty() || t.chars().count() > max || t.chars().any(|c| c.is_control() && c != '\n') {
        return Err(bad(format!("{what}: 1 to {max} characters, no control character")));
    }
    Ok(t.to_string())
}

impl Dialogue {
    pub fn parse(yaml: &str) -> Result<Self> {
        if yaml.len() > MAX_BYTES {
            return Err(bad(format!("dialogue larger than {MAX_BYTES} bytes")));
        }
        let f: DialogueFile = serde_yaml::from_str(yaml)?;
        if f.format_version != FORMAT_VERSION {
            return Err(bad(format!(
                "format_version {} is not supported (this reads {FORMAT_VERSION})",
                f.format_version
            )));
        }
        Self::compile(f)
    }

    pub fn load(path: &str) -> Result<Self> {
        let text = std::fs::read_to_string(path)?;
        Self::parse(&text).map_err(|e| bad(format!("{path}: {e}")))
    }

    /// The file form, as the studio edits it.
    pub fn from_file(f: DialogueFile) -> Result<Self> {
        if f.format_version != FORMAT_VERSION {
            return Err(bad(format!(
                "format_version {} is not supported (this reads {FORMAT_VERSION})",
                f.format_version
            )));
        }
        Self::compile(f)
    }

    fn compile(f: DialogueFile) -> Result<Self> {
        let mut variants = HashMap::new();
        for (lang, tr) in &f.translations {
            if tr.reviewed {
                variants.insert(lang.clone(), Self::compile_plain(translate::localized(&f, lang, false))?);
            }
        }
        let mut d = Self::compile_plain(f)?;
        d.variants = variants;
        Ok(d)
    }

    fn compile_plain(f: DialogueFile) -> Result<Self> {
        let id = bounded("id", &f.id, 64)?;
        let index: HashMap<&str, usize> = f.nodes.keys().enumerate().map(|(i, n)| (n.as_str(), i)).collect();
        let to =
            |from: &str, n: &str| index.get(n).copied().ok_or_else(|| bad(format!("node '{from}': no node '{n}'")));
        let line_of =
            |from: &str, say: &Option<String>, llm: &Option<String>, facts: &[String]| -> Result<Option<Line>> {
                Ok(match (say, llm) {
                    (Some(s), None) => Some(Line::Exact(bounded(from, s, MAX_LINE)?)),
                    (s, Some(b)) => Some(Line::Brief {
                        brief: bounded(from, b, MAX_BRIEF)?,
                        facts: facts.iter().map(|x| bounded(from, x, MAX_BRIEF)).collect::<Result<_>>()?,
                        fallback: s.as_ref().map(|s| bounded(from, s, MAX_LINE)).transpose()?,
                    }),
                    (None, None) => None,
                })
            };
        let mut nodes = Vec::new();
        for (name, n) in &f.nodes {
            let line = line_of(name, &n.say, &n.llm, &n.facts)?
                .ok_or_else(|| bad(format!("node '{name}': `say` or `llm`")))?;
            if n.end && !n.choices.is_empty() {
                return Err(bad(format!("node '{name}': an end has no choices")));
            }
            let mut choices = Vec::new();
            for c in &n.choices {
                let words = words(&c.words);
                if words.is_empty() && c.intent.is_none() {
                    return Err(bad(format!("node '{name}': a choice needs `match` words or an `intent`")));
                }
                let when = c.when.iter().map(|w| Cond::parse(w)).collect::<Result<_>>()?;
                choices.push(Choice { words, intent: c.intent.clone(), to: to(name, &c.to)?, when });
            }
            let otherwise = match &n.otherwise {
                Some(o) => {
                    Some((line_of(name, &o.say, &o.llm, &[])?, o.to.as_deref().map(|t| to(name, t)).transpose()?))
                }
                None => None,
            };
            for (k, v) in &n.effects {
                let ok_name = ["has.", story::KNOWS].iter().any(|p| k.strip_prefix(p).is_some_and(story::valid_id));
                if !ok_name || !(v.is_bool() || v.is_i64()) {
                    return Err(bad(format!(
                        "node '{name}': effect on '{k}': a fact `has.…` (or a secret told, `knows.…`) set to true, false or a number"
                    )));
                }
            }
            if let Some(e) = n.emote.as_deref().filter(|e| !crate::gateway::act::EMOTES.contains(e)) {
                return Err(bad(format!(
                    "node '{name}': emote '{e}' is not one of {}",
                    crate::gateway::act::EMOTES.join(", ")
                )));
            }
            nodes.push(Node {
                name: name.clone(),
                emote: n.emote.clone(),
                line,
                effects: n.effects.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
                choices,
                otherwise,
                end: n.end,
            });
        }
        let start = to("start", &f.start.node)?;
        let start_words = words(&f.start.words);
        let style = f.style.unwrap_or_default();
        for e in &style.examples {
            bounded("style example", &e.player, MAX_LINE)?;
            bounded("style example", &e.npc, MAX_LINE)?;
        }
        let start_when = f.start.when.iter().map(|w| Cond::parse(w)).collect::<Result<_>>()?;
        let mut barks = BTreeMap::new();
        for (occasion, lines) in f.barks {
            if !BARK_OCCASIONS.contains(&occasion.as_str()) {
                return Err(bad(format!(
                    "barks: unknown occasion '{occasion}' (one of {})",
                    BARK_OCCASIONS.join(", ")
                )));
            }
            if lines.len() > MAX_BARKS {
                return Err(bad(format!("barks.{occasion}: {MAX_BARKS} variants at most")));
            }
            let mut clean = Vec::new();
            for l in lines {
                let l = l.trim();
                if l.is_empty() {
                    continue;
                }
                bounded("bark", l, MAX_LINE)?;
                clean.push(l.to_string());
            }
            if !clean.is_empty() {
                barks.insert(occasion, clean);
            }
        }
        Ok(Self {
            id,
            style,
            barks,
            start_when,
            start_words,
            start_intent: f.start.intent,
            start,
            once: f.start.once,
            nodes,
            variants: HashMap::new(),
            passing: false,
        })
    }
}

// ─── What was not understood ────────────────────────────────────────────────

/// Where the sentences no dialogue understood are kept, for the owner to read (the client's
/// store). Set once at start; without one, nothing is kept.
pub trait Unheard: Send + Sync {
    fn note(&self, npc: uuid::Uuid, text: &str);
}

static UNHEARD: std::sync::OnceLock<std::sync::Arc<dyn Unheard>> = std::sync::OnceLock::new();

pub fn set_unheard(sink: std::sync::Arc<dyn Unheard>) {
    let _ = UNHEARD.set(sink);
}

/// A player's sentence that no dialogue of this NPC took.
pub fn note_unheard(npc: Option<uuid::Uuid>, text: &str) {
    if let (Some(npc), Some(sink)) = (npc, UNHEARD.get()) {
        sink.note(npc, text);
    }
}

// ─── Matching words ─────────────────────────────────────────────────────────

/// Lower case, no accents, words only: `Évidemment !` → `evidemment`.
pub fn normalize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        let c = match c {
            'à' | 'â' | 'ä' | 'á' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' | 'í' => 'i',
            'ô' | 'ö' | 'ó' => 'o',
            'ù' | 'û' | 'ü' | 'ú' => 'u',
            'ç' => 'c',
            'ÿ' => 'y',
            'œ' => {
                out.push('o');
                'e'
            }
            c if c.is_alphanumeric() => c,
            _ => ' ',
        };
        out.push(c);
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn words(list: &[String]) -> Vec<Vec<String>> {
    list.iter()
        .map(|w| normalize(w).split(' ').filter(|x| !x.is_empty()).map(str::to_string).collect::<Vec<_>>())
        .filter(|w| !w.is_empty())
        .collect()
}

/// A word without its plural mark: `epees` → `epee`, `bateaux` → `bateau`.
/// Short words are left alone (`tas`, `vis`, `prix` stay as they are).
fn singular(w: &str) -> &str {
    match w.strip_suffix('s').or_else(|| w.strip_suffix('x')) {
        Some(stem) if stem.chars().count() >= 4 => stem,
        _ => w,
    }
}

/// Edits (insertion, deletion, substitution, swap of two neighbours) from one word to another.
fn edits(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut rows = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in rows.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in rows[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut d = (rows[i - 1][j] + 1).min(rows[i][j - 1] + 1).min(rows[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d = d.min(rows[i - 2][j - 2] + 1);
            }
            rows[i][j] = d;
        }
    }
    rows[a.len()][b.len()]
}

/// How many slips a typo may make of a word: none for short words (`oui`, `non`, `pas`
/// would meet each other), one from five letters, two from nine.
fn slips(word: &str) -> usize {
    match word.chars().count() {
        0..=4 => 0,
        5..=8 => 1,
        _ => 2,
    }
}

/// Words that say the same thing, as players type them (text-message spellings, slang):
/// each line is one meaning, its first word the one the others stand for. Both the author's
/// words and the player's go through it, so writing either one is enough. Only words that
/// mean the same everywhere in the game: `sa` is `ca` (the author's `ça`), never `sa` the
/// possessive, because the author's own `sa` stands for `ca` too and still meets itself.
const SAME_MEANING: &[&[&str]] = &[
    &["bonjour", "salut", "slt", "bjr", "coucou", "cc", "hello", "hey", "yo", "bonsoir"],
    &["adieu", "bye", "ciao", "aplus"],
    &["merci", "mrc", "mci", "thx", "thanks"],
    &["oui", "ouais", "ouai", "wi", "yep", "yes", "ok", "okay", "oki", "dac", "dacc", "daccord"],
    &["non", "nan", "nope", "no"],
    &["qui", "ki"],
    &["quoi", "koi", "kwa"],
    &["quel", "kel", "quelle"],
    &["quand", "kan", "kand"],
    &["pourquoi", "pk", "pq", "pkoi", "pourkoi"],
    &["ca", "sa"],
    &["travail", "boulot", "job", "taf", "taff"],
    &["argent", "thune", "fric", "pognon"],
    &["village", "bled"],
];

/// The word standing for all that mean the same.
fn same_meaning(w: &str) -> &str {
    SAME_MEANING.iter().find(|g| g.contains(&w)).map_or(w, |g| g[0])
}

/// The same word: the plural of the other, the other with a typo (`mision`, `eppee`,
/// `traivail`), or another way to write it (`slt`, `koi`). `b` is the word the author wrote;
/// `a` what the player typed.
fn same_word(a: &str, b: &str) -> bool {
    let (a, b) = (same_meaning(singular(a)), same_meaning(singular(b)));
    if a == b || singular(a) == singular(b) {
        return true;
    }
    let (sa, sb) = (singular(a), singular(b));
    sa.chars().count().abs_diff(sb.chars().count()) <= slips(sb) && edits(sa, sb) <= slips(sb)
}

/// Does the sentence hold one of the phrases, word for word (plurals aside)?
pub(crate) fn matches(text: &[&str], phrases: &[Vec<String>]) -> bool {
    phrases.iter().any(|p| text.windows(p.len()).any(|w| w.iter().zip(p).all(|(a, b)| same_word(a, b))))
}

// ─── Playing ────────────────────────────────────────────────────────────────

/// What to do with what a player said.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// No dialogue of the NPC is concerned: the usual conversation.
    None,
    /// Say this; set these facts; `ended`: the conversation is over.
    Reply {
        dialogue: String,
        node: String,
        line: Line,
        effects: Vec<(String, serde_yaml::Value)>,
        /// A gesture to play with the line.
        emote: Option<String>,
        ended: bool,
    },
    /// Words do not tell: the model is to say which of these the sentence
    /// means (by index), or none; then [`Dialogues::resolve`].
    Ask { intents: Vec<String> },
}

#[derive(Debug, Clone)]
struct Talk {
    dialogue: usize,
    node: usize,
    at: Instant,
    /// What `Ask` was about: starting (dialogues) or choosing (choices).
    asked: Option<Asked>,
}

#[derive(Debug, Clone)]
enum Asked {
    Start(Vec<usize>),
    /// The choices offered, by their index in the node.
    Choice(Vec<usize>),
}

/// An NPC's dialogues and where each player stands in them.
#[derive(Debug, Default)]
pub struct Dialogues {
    pub list: Vec<Dialogue>,
    /// When each bark was last said (the line itself).
    barked: HashMap<String, Instant>,
    talks: HashMap<String, Talk>,
    /// What it lived with each player (dialogues done, secrets told, the step of its arc), and what all know.
    pub story: story::Story,
    /// The game language each player plays in, as their client sent it with their last line ([`Dialogues::heard_in`]):
    /// picks the reviewed translation their dialogue is played in; none = as written.
    langs: HashMap<String, String>,
}

/// `d` as it is played in `lang`: its reviewed translation in that language, else as written.
fn played<'a>(d: &'a Dialogue, lang: Option<&str>) -> &'a Dialogue {
    lang.and_then(|l| d.variants.get(l)).unwrap_or(d)
}

/// The occasions a bark may be written for: a player who arrives, a model that cannot answer now.
pub const BARK_OCCASIONS: [&str; 2] = ["greeting", "busy"];
const MAX_BARKS: usize = 20;
/// A bark is not said again before this.
pub const BARK_REPEAT: std::time::Duration = std::time::Duration::from_secs(600);

impl Dialogues {
    /// A written line for `occasion`, from any of the NPC's dialogues: the variant said least recently, none
    /// that was said within [`BARK_REPEAT`]. `None`: nothing written, or all said too recently.
    /// `lang`: the game language of the player it is said to (none: as written).
    pub fn bark(&mut self, occasion: &str, lang: Option<&str>, now: Instant) -> Option<String> {
        let line = self
            .list
            .iter()
            .map(|d| played(d, lang))
            .filter_map(|d| d.barks.get(occasion))
            .flatten()
            .filter(|l| self.barked.get(*l).is_none_or(|at| now.saturating_duration_since(*at) >= BARK_REPEAT))
            .min_by_key(|l| self.barked.get(*l).copied())?
            .clone();
        self.barked.insert(line.clone(), now);
        Some(line)
    }

    /// Dialogue `i` as it is played for `player` (in their game language).
    fn view(&self, i: usize, player: &str) -> &Dialogue {
        played(&self.list[i], self.langs.get(player).map(String::as_str))
    }

    pub fn new(list: Vec<Dialogue>) -> Self {
        Self { list, ..Default::default() }
    }

    /// The language its dialogues are written in, when one of them says so.
    pub fn language(&self) -> Option<String> {
        self.list.iter().find_map(|d| d.style.language.clone())
    }

    /// How the NPC speaks: the styles of its dialogues, for the model.
    pub fn style(&self) -> Option<String> {
        let mut out = String::new();
        for d in &self.list {
            if let Some(t) = &d.style.tone {
                out.push_str(&format!("Ta façon de parler : {t}.\n"));
            }
            for e in &d.style.examples {
                out.push_str(&format!("Exemple — on te dit « {} », tu réponds « {} ».\n", e.player, e.npc));
            }
        }
        (!out.is_empty()).then_some(out)
    }

    /// Open a dialogue with a player (a game master, a goal), whatever was said.
    pub fn open(&mut self, player: &str, id: &str, now: Instant) -> Outcome {
        let Some(d) = self.list.iter().position(|x| x.id == id) else { return Outcome::None };
        let start = self.view(d, player).start;
        self.enter(player, d, start, now)
    }

    /// One of them has this id.
    pub fn has(&self, id: &str) -> bool {
        self.list.iter().any(|d| d.id == id)
    }

    /// Add a dialogue (a game master's, live), or replace the one with its id.
    pub fn add(&mut self, d: Dialogue) {
        match self.list.iter().position(|x| x.id == d.id) {
            Some(i) => {
                // Whoever was in the old one starts afresh.
                self.talks.retain(|_, t| t.dialogue != i);
                self.list[i] = d;
            }
            None => self.list.push(d),
        }
    }

    fn holds(&self, player: &str, when: &[Cond], facts: &Facts) -> bool {
        when.iter().all(|c| {
            // A player's own first; `facts` may stand for it (a trial « as if »).
            let v = self.story.fact(player, &c.name).or_else(|| facts.get(&c.name).copied());
            c.holds(v.unwrap_or(0.0))
        })
    }

    /// A player said `text` to the NPC; `facts`: what it knows (conditions). As written: see [`Self::heard_in`].
    pub fn heard(&mut self, player: &str, text: &str, now: Instant, facts: &Facts) -> Outcome {
        self.heard_in(player, text, None, now, facts)
    }

    /// The same, said by a player whose game is in `lang` (« fr », « en »…, as their client sent it): their dialogue
    /// is played in its reviewed translation in that language, as written when there is none. The language holds
    /// for what follows with that player ([`Self::resolve`]) until their next line.
    pub fn heard_in(&mut self, player: &str, text: &str, lang: Option<&str>, now: Instant, facts: &Facts) -> Outcome {
        match lang {
            Some(l) => self.langs.insert(player.to_string(), l.to_string()),
            None => self.langs.remove(player),
        };
        self.talks.retain(|_, t| now.duration_since(t.at) < IDLE);
        self.go_on(player, facts);
        let norm = normalize(text);
        let said: Vec<&str> = norm.split(' ').filter(|w| !w.is_empty()).collect();
        if let Some(t) = self.talks.get(player).cloned() {
            let node = &self.view(t.dialogue, player).nodes[t.node];
            // The choices whose conditions hold, only.
            let open: Vec<usize> =
                (0..node.choices.len()).filter(|i| self.holds(player, &node.choices[*i].when, facts)).collect();
            if let Some(i) = open.iter().copied().find(|i| matches(&said, &node.choices[*i].words)) {
                let to = node.choices[i].to;
                return self.enter(player, t.dialogue, to, now);
            }
            let with_intent: Vec<usize> = open.into_iter().filter(|i| node.choices[*i].intent.is_some()).collect();
            if !with_intent.is_empty() && t.asked.is_none() {
                let intents = with_intent.iter().map(|i| node.choices[*i].intent.clone().expect("filtered")).collect();
                self.talks.get_mut(player).expect("there").asked = Some(Asked::Choice(with_intent));
                return Outcome::Ask { intents };
            }
            return self.otherwise(player, t, now);
        }
        // Not in a dialogue: does this open one?
        let open: Vec<usize> = (0..self.list.len())
            .filter(|d| self.may_open(player, *d) && self.holds(player, &self.view(*d, player).start_when, facts))
            .collect();
        if let Some(d) = open.iter().copied().find(|d| matches(&said, &self.view(*d, player).start_words)) {
            let start = self.view(d, player).start;
            return self.enter(player, d, start, now);
        }
        // What the whole world knows by now, whoever is asked.
        if let Some(f) = self.story.world.about(&said) {
            return Outcome::Reply {
                dialogue: "world".into(),
                node: f.id.clone(),
                line: Line::Brief {
                    brief: "Dis avec tes mots ce que tout le monde sait maintenant à ce sujet, sans rien y ajouter"
                        .into(),
                    facts: vec![f.text.clone()],
                    fallback: Some(f.text.clone()),
                },
                effects: Vec::new(),
                emote: None,
                ended: true,
            };
        }
        // What is new in its village.
        if let Some(n) = self.story.news_about(&said) {
            return Outcome::Reply {
                dialogue: "news".into(),
                node: n.id.clone(),
                line: Line::Exact(n.told(self.langs.get(player).map(String::as_str)).to_string()),
                effects: Vec::new(),
                emote: None,
                ended: true,
            };
        }
        let with_intent: Vec<usize> =
            open.into_iter().filter(|d| self.view(*d, player).start_intent.is_some()).collect();
        if with_intent.is_empty() {
            return Outcome::None;
        }
        let intents =
            with_intent.iter().map(|d| self.view(*d, player).start_intent.clone().expect("filtered")).collect();
        self.talks.insert(
            player.into(),
            Talk { dialogue: usize::MAX, node: 0, at: now, asked: Some(Asked::Start(with_intent)) },
        );
        Outcome::Ask { intents }
    }

    /// What the model said a sentence meant: the index of an intent of the last
    /// `Ask`, or `None`.
    pub fn resolve(&mut self, player: &str, choice: Option<usize>, now: Instant) -> Outcome {
        let Some(t) = self.talks.get(player).cloned() else { return Outcome::None };
        match (t.asked.clone(), choice) {
            (Some(Asked::Start(ds)), Some(i)) if i < ds.len() => {
                self.talks.remove(player);
                let start = self.view(ds[i], player).start;
                self.enter(player, ds[i], start, now)
            }
            (Some(Asked::Start(_)), _) => {
                self.talks.remove(player);
                Outcome::None
            }
            (Some(Asked::Choice(offered)), Some(i)) => {
                let Some(c) = offered.get(i).and_then(|c| self.view(t.dialogue, player).nodes[t.node].choices.get(*c))
                else {
                    return self.otherwise(player, t, now);
                };
                let to = c.to;
                self.enter(player, t.dialogue, to, now)
            }
            (Some(Asked::Choice(_)), None) => self.otherwise(player, t, now),
            (None, _) => Outcome::None,
        }
    }

    fn may_open(&self, player: &str, d: usize) -> bool {
        let x = &self.list[d];
        !(x.once && self.story.fact(player, &format!("{}{}", story::DONE, x.id)).is_some())
    }

    /// One more line of `player`: the days they met, and the steps of the story it brings.
    fn go_on(&mut self, player: &str, facts: &Facts) {
        let mut s = std::mem::take(&mut self.story);
        s.met(player, crate::clock::unix_s() / 86_400);
        let at = s.fact(player, story::STAGE).or_else(|| facts.get(story::STAGE).copied()).unwrap_or(0.0);
        s.go_on(player, at.max(0.0) as usize, |s, when| {
            when.iter().all(|c| c.holds(s.fact(player, &c.name).or_else(|| facts.get(&c.name).copied()).unwrap_or(0.0)))
        });
        self.story = s;
    }

    /// It has nothing written to say, whatever it hears.
    pub fn is_mute(&self) -> bool {
        self.list.is_empty() && self.story.world.facts.is_empty() && self.story.news.is_empty()
    }

    fn otherwise(&mut self, player: &str, t: Talk, now: Instant) -> Outcome {
        let node = &self.view(t.dialogue, player).nodes[t.node];
        match node.otherwise.clone() {
            Some((line, to)) => {
                let to = to.unwrap_or(t.node);
                match line {
                    // Its own line, then where it leads (without the node's line).
                    Some(line) => {
                        self.talks.insert(player.into(), Talk { dialogue: t.dialogue, node: to, at: now, asked: None });
                        let d = self.view(t.dialogue, player);
                        Outcome::Reply {
                            dialogue: d.id.clone(),
                            node: d.nodes[to].name.clone(),
                            line,
                            effects: Vec::new(),
                            emote: None,
                            ended: false,
                        }
                    }
                    None => self.enter(player, t.dialogue, to, now),
                }
            }
            // Out of the tree: the usual conversation takes it back.
            None => {
                self.talks.remove(player);
                Outcome::None
            }
        }
    }

    fn enter(&mut self, player: &str, d: usize, node: usize, now: Instant) -> Outcome {
        // Field by field (not `view`): `talks` and `story` are written below while `n` is still read.
        let base = &self.list[d];
        let n = &played(base, self.langs.get(player).map(String::as_str)).nodes[node];
        let id = base.id.clone();
        if n.end {
            self.talks.remove(player);
            // The lines the client writes itself (a dodge, who is who) are said again and again.
            if !base.passing {
                self.story.learn(player, &format!("{}{id}", story::DONE), 1.0);
            }
        } else {
            self.talks.insert(player.into(), Talk { dialogue: d, node, at: now, asked: None });
        }
        // What is this player's alone is not a fact of the NPC, common to all.
        let (theirs, effects): (Vec<_>, Vec<_>) =
            n.effects.iter().cloned().partition(|(k, _)| k.starts_with(story::KNOWS));
        for (k, v) in &theirs {
            self.story.learn(player, k, fact_value(v));
        }
        Outcome::Reply {
            dialogue: id,
            node: n.name.clone(),
            line: n.line.clone(),
            effects,
            emote: n.emote.clone(),
            ended: n.end,
        }
    }

    /// The player is in one of the NPC's dialogues.
    pub fn in_dialogue(&self, player: &str) -> bool {
        self.talks.get(player).is_some_and(|t| t.dialogue != usize::MAX)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn a_dialogue_can_say_which_language_its_npc_speaks() {
        let yaml = FORGE.replace("style:\n", "style:\n  language: français\n");
        let d = Dialogue::parse(&yaml).unwrap();
        assert_eq!(d.style.language.as_deref(), Some("français"));
        assert_eq!(Dialogue::parse(FORGE).unwrap().style.language, None, "not said: the player's language");
    }

    pub(crate) const FORGE: &str = r#"
format_version: 1
id: forgeron_minerai
style:
  tone: bourru mais juste
  examples:
    - { player: "Bonjour", npc: "Mouais. Qu'est-ce qu'il te faut ?" }
start:
  match: [travail, boulot, "une mission"]
  intent: le joueur cherche du travail
  node: accueil
  once: true
nodes:
  accueil:
    say: "Du travail ? Tu sais manier une pioche ?"
    choices:
      - { match: [oui, "bien sûr", évidemment], intent: il sait miner, to: proposer }
      - { match: [non], intent: il ne sait pas miner, to: refus }
    otherwise: { llm: "Repose la question autrement, sans t'énerver" }
  proposer:
    llm: Propose d'aller chercher dix minerais à la mine ; insiste sur le danger
    facts: ["Le minerai se paie 5 crédits l'unité"]
    effects: { has.quete_minerai: true }
    end: true
  refus:
    say: "Alors reviens quand tu sauras."
    end: true
"#;

    fn t() -> Instant {
        Instant::now()
    }

    #[test]
    fn words_match_whole_whatever_the_case_and_accents() {
        assert_eq!(normalize("Évidemment, c'est ÇA !"), "evidemment c est ca");
        let p = words(&["une mission".into(), "oui".into()]);
        assert!(matches(&["tu", "as", "une", "mission"], &p));
        assert!(!matches(&["ouistiti"], &p), "whole words only");
    }

    #[test]
    fn another_way_to_write_a_word_is_the_same_word() {
        let p = words(&["bonjour".into(), "qui es-tu".into(), "ça va".into()]);
        assert!(matches(&["slt"], &p), "a greeting");
        assert!(matches(&["ki", "es", "tu"], &p), "a text-message spelling");
        assert!(matches(&["sa", "va"], &p), "sa is ça");
        // The author may write it either way.
        let q = words(&["slt".into()]);
        assert!(matches(&["bonjour"], &q));
        // A short word that means something else is not one of them.
        assert!(!matches(&["non"], &words(&["oui".into()])));
        assert!(!matches(&["quand"], &words(&["qui".into()])));
    }

    #[test]
    fn barks_rotate_are_not_repeated_within_the_window_and_are_checked_when_read() {
        let with = |barks: &str| FORGE.replace("start:", &format!("barks:\n{barks}\nstart:"));
        let mut d =
            Dialogues::new(vec![
                Dialogue::parse(&with("  greeting: [\"A\", \"B\"]\n  busy: [\"Un instant.\"]")).unwrap()
            ]);
        let t0 = t();
        let first = d.bark("greeting", None, t0).unwrap();
        let second = d.bark("greeting", None, t0).unwrap();
        assert_ne!(first, second, "the variant said least recently comes next");
        assert_eq!(d.bark("greeting", None, t0), None, "both were said just now");
        assert!(d.bark("greeting", None, t0 + BARK_REPEAT).is_some(), "later, again");
        assert_eq!(d.bark("busy", None, t0).as_deref(), Some("Un instant."));
        assert_eq!(d.bark("farewell", None, t0), None, "an occasion nobody wrote");
        assert!(Dialogue::parse(&with("  farewell: [\"Salut.\"]")).is_err(), "an unknown occasion is refused");
    }

    #[test]
    fn a_node_may_play_a_gesture_of_the_wheel_and_only_one_the_gateway_allows() {
        let with = |emote: &str| {
            FORGE.replace(
                "    say: \"Alors reviens quand tu sauras.\"",
                &format!("    say: \"Alors reviens quand tu sauras.\"\n    emote: {emote}"),
            )
        };
        let mut d = Dialogues::new(vec![Dialogue::parse(&with("no")).unwrap()]);
        d.heard("p", "du boulot ?", t(), &Facts::new());
        let Outcome::Reply { emote, .. } = d.heard("p", "non", t(), &Facts::new()) else { panic!() };
        assert_eq!(emote.as_deref(), Some("no"));
        assert!(Dialogue::parse(&with("tpose")).is_err(), "a gag emote is refused when the file is read");
        let Outcome::Reply { emote, .. } =
            Dialogues::new(vec![Dialogue::parse(FORGE).unwrap()]).heard("q", "du boulot ?", t(), &Facts::new())
        else {
            panic!()
        };
        assert_eq!(emote, None);
    }

    #[test]
    fn a_tree_is_played_on_what_players_type() {
        let mut d = Dialogues::new(vec![Dialogue::parse(FORGE).unwrap()]);
        // A sentence without its words: the model says it does not open it.
        assert!(matches!(d.heard("p1", "Il fait beau", t(), &Facts::new()), Outcome::Ask { .. }));
        assert_eq!(d.resolve("p1", None, t()), Outcome::None, "nothing to do with it");
        assert!(!d.in_dialogue("p1"));
        let Outcome::Reply { line, ended, .. } = d.heard("p1", "Tu aurais du BOULOT ?", t(), &Facts::new()) else {
            panic!()
        };
        assert_eq!(line, Line::Exact("Du travail ? Tu sais manier une pioche ?".into()));
        assert!(!ended && d.in_dialogue("p1") && !d.in_dialogue("p2"));
        let Outcome::Reply { line, effects, ended, .. } = d.heard("p1", "Bien sur !", t(), &Facts::new()) else {
            panic!()
        };
        assert!(matches!(line, Line::Brief { ref facts, .. } if facts.len() == 1));
        assert_eq!(effects[0].0, "has.quete_minerai");
        assert!(ended && !d.in_dialogue("p1"));
        assert_eq!(d.heard("p1", "du travail ?", t(), &Facts::new()), Outcome::None, "once per player");
        assert!(
            matches!(d.heard("p2", "du travail ?", t(), &Facts::new()), Outcome::Reply { .. }),
            "another player may"
        );
    }

    #[test]
    fn when_words_do_not_tell_the_model_is_asked() {
        let mut d = Dialogues::new(vec![Dialogue::parse(FORGE).unwrap()]);
        assert_eq!(
            d.heard("p", "Je cherche à gagner quelques crédits", t(), &Facts::new()),
            Outcome::Ask { intents: vec!["le joueur cherche du travail".into()] }
        );
        assert!(matches!(d.resolve("p", Some(0), t()), Outcome::Reply { .. }));
        assert_eq!(
            d.heard("p", "Je me débrouille avec les outils", t(), &Facts::new()),
            Outcome::Ask { intents: vec!["il sait miner".into(), "il ne sait pas miner".into()] }
        );
        let Outcome::Reply { node, .. } = d.resolve("p", Some(1), t()) else { panic!() };
        assert_eq!(node, "refus");
    }

    #[test]
    fn an_answer_off_the_tree_asks_again_then_the_tree_goes_on() {
        let mut d = Dialogues::new(vec![Dialogue::parse(FORGE).unwrap()]);
        d.heard("p", "travail", t(), &Facts::new());
        assert!(matches!(d.heard("p", "hein ?", t(), &Facts::new()), Outcome::Ask { .. }));
        let Outcome::Reply { line, node, ended, .. } = d.resolve("p", None, t()) else { panic!() };
        assert!(matches!(line, Line::Brief { .. }) && node == "accueil" && !ended, "asked again, still there");
        assert!(matches!(d.heard("p", "oui", t(), &Facts::new()), Outcome::Reply { ended: true, .. }));
    }

    #[test]
    fn a_conversation_left_alone_is_over_and_a_game_master_may_open_one() {
        let mut d = Dialogues::new(vec![Dialogue::parse(FORGE).unwrap()]);
        let now = t();
        d.heard("p", "travail", now, &Facts::new());
        // Too late: `oui` no longer answers anything, it is heard afresh.
        assert!(matches!(d.heard("p", "oui", now + IDLE + Duration::from_secs(1), &Facts::new()), Outcome::Ask { .. }));
        assert!(!d.in_dialogue("p"));
        assert!(matches!(d.open("p", "forgeron_minerai", now), Outcome::Reply { .. }));
        assert_eq!(d.open("p", "inconnu", now), Outcome::None);
        assert!(d.style().unwrap().contains("bourru"));
    }

    #[test]
    fn conditions_open_and_offer_only_what_holds() {
        let tree = FORGE
            .replace(
                "  node: accueil\n  once: true",
                "  node: accueil\n  when: [\"need.hunger < 80\", \"!done.forgeron_minerai\"]",
            )
            .replace("to: refus }", "to: refus, when: [has.diplome] }");
        let mut d = Dialogues::new(vec![Dialogue::parse(&tree).unwrap()]);
        let starving = Facts::from([("need.hunger".to_string(), 95.0)]);
        assert!(!matches!(d.heard("p", "travail", t(), &starving), Outcome::Reply { .. }), "too hungry to talk work");
        d.resolve("p", None, t());
        assert!(matches!(d.heard("p", "travail", t(), &Facts::new()), Outcome::Reply { .. }));
        // `non` is a choice only with a diploma: here it is not heard as one.
        assert!(matches!(d.heard("p", "non", t(), &Facts::new()), Outcome::Ask { ref intents } if intents.len() == 1));
        let Outcome::Reply { node, .. } = d.resolve("p", Some(0), t()) else { panic!() };
        assert_eq!(node, "proposer", "the only choice offered");
        assert!(!matches!(d.heard("p", "travail", t(), &Facts::new()), Outcome::Reply { .. }), "done: not again");
        assert!(Dialogue::parse(&FORGE.replace("  once: true", "  when: [humeur.joie]")).is_err(), "unknown input");
    }

    #[test]
    fn a_dialogue_given_live_replaces_its_namesake() {
        let mut d = Dialogues::new(vec![Dialogue::parse(FORGE).unwrap()]);
        d.heard("p", "travail", t(), &Facts::new());
        assert!(d.in_dialogue("p"));
        d.add(Dialogue::parse(&FORGE.replace("Tu sais manier une pioche ?", "Tu sais conduire ?")).unwrap());
        assert!(!d.in_dialogue("p"), "who was in the old one starts afresh");
        assert_eq!(d.list.len(), 1);
        let Outcome::Reply { line, .. } = d.open("p", "forgeron_minerai", t()) else { panic!() };
        assert_eq!(line, Line::Exact("Du travail ? Tu sais conduire ?".into()));
    }

    #[test]
    fn mistakes_are_refused() {
        for (from, to) in [
            ("to: refus", "to: ailleurs"),
            ("node: accueil", "node: rien"),
            ("say: \"Alors reviens quand tu sauras.\"", "say: \"\""),
            ("    end: true\n  refus:", "    end: true\n    choices: [{ match: [x], to: refus }]\n  refus:"),
            ("effects: { has.quete_minerai: true }", "effects: { quete: true }"),
            ("format_version: 1", "format_version: 9"),
        ] {
            let text = FORGE.replace(from, to);
            assert_ne!(text, FORGE, "{from}");
            assert!(Dialogue::parse(&text).is_err(), "{to}");
        }
    }
}

#[cfg(test)]
mod shipped {
    use super::*;
    #[test]
    fn the_shipped_dialogues_load() {
        let d = crate::client::load_dialogues(std::path::Path::new("config/dialogues")).unwrap();
        assert!(d.contains_key("village_guide"));
        crate::client::definition::Definition::parse(&std::fs::read_to_string("config/client/guide.yaml").unwrap())
            .unwrap();
    }

    #[test]
    fn a_plural_opens_what_its_singular_opens() {
        let p = words(&["epee".to_string(), "une mission".to_string()]);
        let has = |t: &str| {
            let n = normalize(t);
            let said: Vec<&str> = n.split(' ').collect();
            matches(&said, &p)
        };
        assert!(has("Tu fais des épées ?"));
        assert!(has("une épée"));
        assert!(!has("des missions ?"), "a phrase is matched whole: « une mission »");
        assert!(has("une missions"));
        assert!(!has("tu as un tas de pierres"), "short words keep their s");
        assert!(singular("bateaux") == "bateau" && singular("prix") == "prix" && singular("vis") == "vis");
    }

    #[test]
    fn a_typo_opens_what_the_right_spelling_opens() {
        let p = words(&["mission".to_string(), "a manger".to_string(), "oui".to_string(), "travail".to_string()]);
        let has = |t: &str| {
            let n = normalize(t);
            let said: Vec<&str> = n.split(' ').collect();
            matches(&said, &p)
        };
        assert!(has("t'as une mision ?"), "a letter missing");
        assert!(has("une misssion"), "a letter doubled");
        assert!(has("du travial"), "two letters swapped");
        assert!(has("du travaill"), "a letter too many");
        assert!(has("a mangr"), "a short word on a longer one");
        assert!(!has("ou"), "short words are exact: oui is not ou");
        assert!(!has("du tracas"), "an other word stays another word");
        assert!(!has("une demission"), "two letters more is another word");
    }
}
