//! A character's story with each player: the secrets it told them, the step their story is at, the days they met and
//! the dialogues they finished; and, over it, what the whole world knows by now (`docs/STUDIO_NARRATION.md` §3).
//!
//! Conditions read it like any fact (`knows.<secret>`, `world.<secret>`, `stage`, `trust`, `days`, `done.<dialogue>`),
//! but a player's facts are theirs alone. It lives with the dialogues, which hear the players; the client keeps it
//! (`client::brain`), and forgets it with the player.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use serde::{Deserialize, Serialize};

use super::{bad, bounded, matches, words, Cond, Facts};
use crate::error::Result;

/// A secret this player was told, by this character or another.
pub const KNOWS: &str = "knows.";
/// What the narration made known to all.
pub const WORLD: &str = "world.";
pub const DONE: &str = "done.";
/// The step of the arc this player's story is at (0: none yet).
pub const STAGE: &str = "stage";
/// How much the character trusts them (`mind::affinity`), set by who plays it: not kept here.
pub const TRUST: &str = "trust";
/// The days they spoke together.
pub const DAYS: &str = "days";
/// The last of them (days since 1970).
const LAST_DAY: &str = "last_day";

const MAX_STAGES: usize = 12;
const MAX_TITLE: usize = 80;
const MAX_TOLD: usize = 1000;
/// What everybody knows is told in this many characters at most: a line of dialogue.
const MAX_FACT: usize = 300;

/// The name of a secret, or of a fact of the world.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_alphanumeric() || c == '_')
}

/// Is it a fact of a player's story, or of the world?
pub fn is_told(name: &str) -> bool {
    [KNOWS, WORLD].iter().any(|p| name.strip_prefix(p).is_some_and(valid_id)) || [STAGE, TRUST, DAYS].contains(&name)
}

/// One step of a character's story, as written.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StageDef {
    /// For the narration.
    pub title: String,
    /// What brings a player there, from the step before.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub when: Vec<String>,
    /// Who it is with them from then on, over the rest: goes to the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub told: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
struct Stage {
    when: Vec<Cond>,
    told: Option<String>,
}

fn compile(arc: &[StageDef]) -> Result<Vec<Stage>> {
    if arc.len() > MAX_STAGES {
        return Err(bad(format!("a story has {MAX_STAGES} steps at most")));
    }
    let of = |s: &StageDef| {
        bounded("the title of a step", &s.title, MAX_TITLE)?;
        let told = s.told.as_deref().map(str::trim).filter(|t| !t.is_empty());
        Ok(Stage {
            when: s.when.iter().map(|w| Cond::parse(w)).collect::<Result<_>>()?,
            told: told.map(|t| bounded("what a step says", t, MAX_TOLD)).transpose()?,
        })
    };
    arc.iter().map(of).collect()
}

pub fn check(arc: &[StageDef]) -> Result<()> {
    compile(arc).map(drop)
}

/// Something everybody knows now: a secret a lead made public, or an event of the world.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldFact {
    pub id: String,
    /// What anybody says of it.
    pub text: String,
    /// The words that bring it up.
    pub about: Vec<String>,
}

impl WorldFact {
    pub fn check(&self) -> Result<()> {
        if !valid_id(&self.id) {
            return Err(bad("a fact's name: letters, digits and _, 64 at most".into()));
        }
        bounded("what everybody knows", &self.text, MAX_FACT)?;
        if words(&self.about).is_empty() {
            return Err(bad("a fact needs the words that bring it up".into()));
        }
        Ok(())
    }
}

/// What is new in a village (`client::journal`): anybody there says it, word for word.
#[derive(Debug, Clone, PartialEq)]
pub struct News {
    /// `world.<id>` holds while it is news.
    pub id: String,
    pub fr: String,
    pub en: String,
    words: Vec<Vec<String>>,
}

impl News {
    /// `about`: the words that bring it up.
    pub fn new(id: String, about: Vec<String>, fr: String, en: String) -> Self {
        Self { id, fr, en, words: words(&about) }
    }

    pub fn told(&self, lang: Option<&str>) -> &str {
        match lang {
            Some(l) if l != "fr" => &self.en,
            _ => &self.fr,
        }
    }
}

/// What the whole world knows by now.
#[derive(Debug, Default)]
pub struct World {
    pub facts: Vec<WorldFact>,
    words: Vec<Vec<Vec<String>>>,
}

impl World {
    pub fn new(facts: Vec<WorldFact>) -> Self {
        Self { words: facts.iter().map(|f| words(&f.about)).collect(), facts }
    }

    fn knows(&self, id: &str) -> bool {
        self.facts.iter().any(|f| f.id == id)
    }

    /// The fact a sentence brings up.
    pub fn about(&self, said: &[&str]) -> Option<&WorldFact> {
        self.facts.iter().zip(&self.words).find(|(_, w)| matches(said, w)).map(|(f, _)| f)
    }
}

/// A fact learnt with a player, to keep: for whom it was playing then.
pub type Learnt = (Option<uuid::Uuid>, String, String, f64);

#[derive(Debug, Default)]
pub struct Story {
    /// Whose story it is, for who keeps it.
    whose: Option<uuid::Uuid>,
    arc: Vec<Stage>,
    /// Its secrets, as it tells them.
    secrets: Vec<(String, String)>,
    players: HashMap<String, Facts>,
    /// Those whose kept facts were read.
    read: HashSet<String>,
    learnt: Vec<Learnt>,
    pub world: Arc<World>,
    /// What is new where it lives.
    pub news: Arc<Vec<News>>,
}

impl Story {
    /// `secrets`: the name of each and what the character says when it tells it.
    pub fn new(arc: &[StageDef], secrets: Vec<(String, String)>) -> Self {
        // Checked when it was kept: only a file edited by hand can fail.
        Self { arc: compile(arc).unwrap_or_default(), secrets, ..Default::default() }
    }

    /// It plays `whose` from now on: another one's players are forgotten.
    pub fn plays(&mut self, whose: Option<uuid::Uuid>) {
        if self.whose != whose {
            self.whose = whose;
            self.players.clear();
            self.read.clear();
        }
    }

    pub fn knows_of(&self, player: &str) -> bool {
        self.read.contains(player)
    }

    /// What was kept of `player`; what was learnt meanwhile stays.
    pub fn restore(&mut self, player: &str, kept: Facts) {
        self.read.insert(player.to_string());
        let now = self.players.entry(player.to_string()).or_default();
        for (k, v) in kept {
            now.entry(k).and_modify(|n| *n = n.max(v)).or_insert(v);
        }
    }

    /// A trial: `player` came this far already, and today is one of the days they met.
    pub fn as_if(&mut self, player: &str, facts: &Facts) {
        let theirs = facts.iter().filter(|(k, _)| is_told(k) && !k.starts_with(WORLD));
        let mut f: Facts = theirs.map(|(k, v)| (k.clone(), *v)).collect();
        if f.contains_key(DAYS) {
            f.insert(LAST_DAY.into(), (crate::clock::unix_s() / 86_400) as f64);
        }
        self.restore(player, f);
    }

    /// Only those are remembered from now on (the others are read again when they come back).
    pub fn keep_only(&mut self, here: impl Fn(&str) -> bool) {
        self.players.retain(|p, _| here(p));
        self.read.retain(|p| here(p));
    }

    /// A fact that is not to be kept (the trust of the moment, a secret learnt from somebody else).
    pub fn note(&mut self, player: &str, name: &str, v: f64) {
        if let Some(f) = self.players.get_mut(player) {
            f.insert(name.to_string(), v);
        }
    }

    /// What to keep since the last time.
    pub fn take_learnt(&mut self) -> Vec<Learnt> {
        std::mem::take(&mut self.learnt)
    }

    pub(super) fn learn(&mut self, player: &str, name: &str, v: f64) {
        let f = self.players.entry(player.to_string()).or_default();
        if f.insert(name.to_string(), v) != Some(v) {
            self.learnt.push((self.whose, player.to_string(), name.to_string(), v));
        }
    }

    /// `name` for this player; none: not a fact of theirs, or nothing known of it.
    pub fn fact(&self, player: &str, name: &str) -> Option<f64> {
        if let Some(id) = name.strip_prefix(WORLD) {
            return (self.world.knows(id) || self.news.iter().any(|n| n.id == id)).then_some(1.0);
        }
        self.players.get(player)?.get(name).copied()
    }

    /// The news a sentence brings up.
    pub(super) fn news_about(&self, said: &[&str]) -> Option<&News> {
        self.news.iter().find(|n| matches(said, &n.words))
    }

    /// All that is known of this player.
    pub fn of(&self, player: &str) -> Facts {
        self.players.get(player).cloned().unwrap_or_default()
    }

    /// They speak together on day `today` (since 1970). A trial says how many days it already was.
    pub(super) fn met(&mut self, player: &str, today: u64) {
        let of = |n: &str| self.fact(player, n);
        if of(LAST_DAY) == Some(today as f64) {
            return;
        }
        let days = of(DAYS).unwrap_or(0.0) + 1.0;
        self.learn(player, DAYS, days);
        self.learn(player, LAST_DAY, today as f64);
    }

    /// On with their story, as far as `holds` lets it go. It never goes back.
    pub(super) fn go_on(&mut self, player: &str, from: usize, holds: impl Fn(&Self, &[Cond]) -> bool) {
        let mut at = from;
        while self.arc.get(at).is_some_and(|s| holds(self, &s.when)) {
            at += 1;
            self.learn(player, STAGE, at as f64);
        }
    }

    /// Who the character is with this player, over its persona: the step their story is at, and what it told them.
    pub fn told(&self, player: &str) -> String {
        let mut out = String::new();
        let stage = self.fact(player, STAGE).unwrap_or(0.0) as usize;
        if let Some(t) = stage.checked_sub(1).and_then(|i| self.arc.get(i)).and_then(|s| s.told.as_deref()) {
            out.push_str(&format!("\nAvec la personne qui te parle : {t}"));
        }
        for (id, say) in &self.secrets {
            if self.fact(player, &format!("{KNOWS}{id}")).is_some_and(|v| v > 0.0) {
                out.push_str(&format!("\nTu lui as déjà confié, et n'en dis pas plus : « {say} »"));
            }
        }
        if let Some(n) = self.news.iter().find(|n| n.id == "news") {
            out.push_str(&format!(
                "\nCe qui se dit au village ces jours-ci, à n'évoquer que si on t'en parle : {}",
                n.fr
            ));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::dialogue::{Dialogue, Dialogues, Line, Outcome};

    fn one_line(id: &str, word: &str, when: &[&str], say: &str, effects: serde_json::Value) -> Dialogue {
        let file = serde_json::json!({
            "format_version": 1, "id": id,
            "start": { "match": [word], "node": "a", "when": when },
            "nodes": { "a": { "say": say, "end": true, "effects": effects } },
        });
        Dialogue::from_file(serde_json::from_value(file).unwrap()).unwrap()
    }

    fn said(o: Outcome) -> String {
        match o {
            Outcome::Reply { line: Line::Exact(t), .. } => t,
            o => panic!("{o:?}"),
        }
    }

    #[test]
    fn a_secret_told_to_one_player_is_theirs_alone_and_kept() {
        let none = serde_json::json!({});
        let mut d = Dialogues::new(vec![
            one_line("known", "puits", &["knows.puits_7"], "Je te l'ai dit.", none.clone()),
            one_line("tell", "puits", &["trust >= 20"], "C'est moi.", serde_json::json!({ "knows.puits_7": true })),
            one_line("dodge", "puits", &[], "Connais pas.", none),
        ]);
        d.story = Story::new(&[], vec![("puits_7".into(), "C'est moi.".into())]);
        let (now, facts) = (Instant::now(), Facts::new());
        d.story.restore("alice", Facts::from([(TRUST.into(), 40.0)]));
        assert_eq!(said(d.heard("bob", "Et le puits ?", now, &facts)), "Connais pas.");
        let Outcome::Reply { effects, .. } = d.heard("alice", "Et le puits ?", now, &facts) else { panic!() };
        assert!(effects.is_empty(), "it is not a fact of the NPC, common to all");
        assert_eq!(said(d.heard("alice", "le puits !", now, &facts)), "Je te l'ai dit.");
        assert_eq!(said(d.heard("bob", "le puits !", now, &facts)), "Connais pas.");
        assert!(d.story.told("alice").contains("C'est moi") && d.story.told("bob").is_empty());
        let kept = d.story.take_learnt();
        assert!(kept.iter().any(|(_, p, n, v)| p == "alice" && n == "knows.puits_7" && *v == 1.0));
        assert!(!kept.iter().any(|(_, _, n, _)| n == TRUST), "the trust is kept elsewhere");
        // Another session: read again.
        let mut again = Story::default();
        again.restore("alice", Facts::from([("knows.puits_7".into(), 1.0)]));
        assert_eq!(again.fact("alice", "knows.puits_7"), Some(1.0));
        again.plays(Some(uuid::Uuid::new_v4()));
        assert!(!again.knows_of("alice"), "somebody else's story");
    }

    #[test]
    fn a_story_goes_on_step_by_step_and_never_back() {
        let step = |title: &str, when: &[&str], told: &str| StageDef {
            title: title.into(),
            when: when.iter().map(|w| w.to_string()).collect(),
            told: Some(told.into()),
        };
        let arc = [
            step("Se méfie", &[], "tu te méfies"),
            step("S'ouvre", &["trust >= 20", "days >= 2"], "tu plaisantes"),
            step("Allié", &["done.aide"], "tu l'aides"),
        ];
        check(&arc).unwrap();
        assert!(check(&[step("x", &["humeur > 2"], "y")]).is_err());
        let mut d = Dialogues::new(vec![one_line("aide", "aide", &["stage >= 2"], "D'accord.", serde_json::json!({}))]);
        d.story = Story::new(&arc, vec![]);
        let (now, f) = (Instant::now(), Facts::new());
        assert_eq!(d.heard("p", "de l'aide ?", now, &f), Outcome::None, "too early");
        assert_eq!(d.story.fact("p", STAGE), Some(1.0));
        assert!(d.story.told("p").contains("méfies"));
        d.story.note("p", TRUST, 25.0);
        d.heard("p", "salut", now, &f);
        assert_eq!(d.story.fact("p", STAGE), Some(1.0), "one day only");
        d.story.note("p", LAST_DAY, 3.0); // the day before
        assert_eq!(said(d.heard("p", "de l'aide ?", now, &f)), "D'accord.", "the step opens the dialogue at once");
        d.story.note("p", TRUST, -50.0);
        d.heard("p", "salut", now, &f);
        assert_eq!(d.story.fact("p", STAGE), Some(3.0), "the dialogue is done, and trust lost does not undo it");
        assert!(d.story.told("p").contains("tu l'aides") && !d.story.told("p").contains("plaisantes"));
    }

    #[test]
    fn what_the_world_knows_anybody_says_and_whom_it_concerns_says_it_their_way() {
        let fact = WorldFact {
            id: "puits_7".into(),
            text: "Le puits 7, c'était un sabotage.".into(),
            about: vec!["puits".into()],
        };
        fact.check().unwrap();
        assert!(WorldFact { about: vec![], ..fact.clone() }.check().is_err());
        let world = Arc::new(World::new(vec![fact]));
        let (now, f) = (Instant::now(), Facts::new());
        let mut anybody = Dialogues::new(vec![]);
        anybody.story.world = Arc::clone(&world);
        let Outcome::Reply { line, ended: true, .. } = anybody.heard("p", "Et ce puits ?", now, &f) else { panic!() };
        assert!(matches!(line, Line::Brief { fallback: Some(t), .. } if t.contains("sabotage")));
        assert_eq!(anybody.heard("p", "Il fait beau", now, &f), Outcome::None);
        let mut lea = Dialogues::new(vec![one_line(
            "lea",
            "puits",
            &["world.puits_7"],
            "Tout le monde le sait.",
            serde_json::json!({}),
        )]);
        lea.story.world = world;
        assert_eq!(said(lea.heard("p", "le puits ?", now, &f)), "Tout le monde le sait.");
    }
}
