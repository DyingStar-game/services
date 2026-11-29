//! Rules, « quand… alors… » (`docs/NPC_CERVEAU.md`): what an author adds on top
//! of a mind without writing its goals. A trigger (a player says some words,
//! someone comes near, a condition becomes true), conditions, then effects: a
//! line, a dialogue opened, an urge weighed by the mind (`want`), facts set.
//!
//! Rules push the mind, they do not drive it: an urge is one more input the
//! mind weighs against hunger, tiredness and the shift, as a promise is.
//!
//! ```yaml
//! rules:
//!   accueillir:
//!     about: saluer les joueurs qui arrivent
//!     on: { meets: player }
//!     when: ["!shift.work"]
//!     then:
//!       - say: "Bienvenue au village !"
//!     cooldown: 300
//! ```

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    time::{Duration, Instant},
};

use serde::Deserialize;

use crate::{
    dialogue::{matches, normalize, words, Cond, Facts},
    error::{NpcError, Result},
};

/// A rule fires at most this often by default (seconds).
const COOLDOWN_S: u32 = 60;
/// An urge lasts this long by default (seconds).
const URGE_S: u32 = 3600;
const MAX_RULES: usize = 64;
const MAX_TEXT: usize = 400;

// ─── As written ─────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleDef {
    /// What it is, for the author.
    #[serde(default)]
    pub about: Option<String>,
    pub on: TriggerDef,
    /// It fires only when these hold too.
    #[serde(default)]
    pub when: Vec<String>,
    pub then: Vec<EffectDef>,
    /// Seconds before it may fire again (for the same person, when there is one).
    #[serde(default = "cooldown")]
    pub cooldown: u32,
}

fn cooldown() -> u32 {
    COOLDOWN_S
}

/// `{ hears: [bonjour, salut] }`, `{ meets: player }`, `{ becomes: "need.faim > 80" }`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields, remote = "Self")]
pub enum TriggerDef {
    /// A player near says one of these words or phrases.
    Hears(Vec<String>),
    /// A player (`player`) or another NPC (`npc`) comes near.
    Meets(String),
    /// A condition becomes true.
    Becomes(String),
}

/// `{ say: "…" }`, `{ dialogue: id }`, `{ want: { goal, strength, for } }`, `{ set: { has.x: true } }`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields, remote = "Self")]
pub enum EffectDef {
    /// Say this, to the person concerned (or the nearest player).
    Say(String),
    /// Open one of the mind's dialogues for the person concerned.
    Dialogue(String),
    /// An urge for one of the mind's goals, weighed like a promise.
    Want(WantDef),
    /// Facts of its mind (`has.*`), as a dialogue sets them.
    Set(BTreeMap<String, serde_yaml::Value>),
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WantDef {
    pub goal: String,
    #[serde(default = "strength")]
    pub strength: f64,
    /// Seconds it lasts.
    #[serde(default = "urge", rename = "for")]
    pub duration: u32,
}

fn strength() -> f64 {
    0.6
}

fn urge() -> u32 {
    URGE_S
}

macro_rules! singleton {
    ($t:ty) => {
        impl<'de> Deserialize<'de> for $t {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
                struct Derived($t);
                impl<'de> Deserialize<'de> for Derived {
                    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
                        <$t>::deserialize(d).map(Derived)
                    }
                }
                serde_yaml::with::singleton_map::deserialize::<Derived, _>(d).map(|x| x.0)
            }
        }
    };
}
singleton!(TriggerDef);
singleton!(EffectDef);

// ─── Compiled ───────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub enum Trigger {
    Hears(Vec<Vec<String>>),
    Meets { npc: bool },
    Becomes(Cond),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    Say(String),
    Dialogue(String),
    Want { goal: String, strength: f64, duration: Duration },
    Set(Vec<(String, f64)>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    pub name: String,
    pub about: Option<String>,
    pub trigger: Trigger,
    pub when: Vec<Cond>,
    pub then: Vec<Effect>,
    pub cooldown: Duration,
}

fn bad(m: String) -> NpcError {
    NpcError::BadRequest(m)
}

fn text(what: &str, s: &str) -> Result<String> {
    let t = s.trim();
    if t.is_empty() || t.chars().count() > MAX_TEXT {
        return Err(bad(format!("{what}: 1 to {MAX_TEXT} characters")));
    }
    Ok(t.to_string())
}

/// Checked against the mind they belong to: its goals and its dialogues.
pub fn compile(defs: &BTreeMap<String, RuleDef>, goals: &[&str], dialogues: &[String]) -> Result<Vec<Rule>> {
    if defs.len() > MAX_RULES {
        return Err(bad(format!("at most {MAX_RULES} rules")));
    }
    defs.iter()
        .map(|(name, d)| {
            let at = |e: NpcError| bad(format!("rule '{name}': {e}"));
            let trigger = match &d.on {
                TriggerDef::Hears(w) => {
                    let w = words(w);
                    if w.is_empty() {
                        return Err(at(bad("`hears` needs words".into())));
                    }
                    Trigger::Hears(w)
                }
                TriggerDef::Meets(who) => match who.as_str() {
                    "player" => Trigger::Meets { npc: false },
                    "npc" => Trigger::Meets { npc: true },
                    other => return Err(at(bad(format!("`meets` is player or npc, not '{other}'")))),
                },
                TriggerDef::Becomes(c) => Trigger::Becomes(Cond::parse(c).map_err(at)?),
            };
            let when = d.when.iter().map(|c| Cond::parse(c)).collect::<Result<Vec<_>>>().map_err(at)?;
            if d.then.is_empty() {
                return Err(at(bad("`then` needs an effect".into())));
            }
            let then = d
                .then
                .iter()
                .map(|e| {
                    Ok(match e {
                        EffectDef::Say(s) => Effect::Say(text("say", s)?),
                        EffectDef::Dialogue(id) => {
                            if !dialogues.contains(id) {
                                return Err(bad(format!("dialogue '{id}' is not among the mind's dialogues")));
                            }
                            Effect::Dialogue(id.clone())
                        }
                        EffectDef::Want(w) => {
                            if !goals.contains(&w.goal.as_str()) {
                                return Err(bad(format!("no goal '{}' in this mind", w.goal)));
                            }
                            if !(0.0..=1.0).contains(&w.strength) {
                                return Err(bad("want: strength within 0..1".into()));
                            }
                            Effect::Want {
                                goal: w.goal.clone(),
                                strength: w.strength,
                                duration: Duration::from_secs(u64::from(w.duration.clamp(1, 86_400))),
                            }
                        }
                        EffectDef::Set(facts) => Effect::Set(
                            facts
                                .iter()
                                .map(|(k, v)| {
                                    if !k.starts_with("has.") {
                                        return Err(bad(format!("set: '{k}' (only has.* facts)")));
                                    }
                                    crate::mind::model::check_input(k).map_err(|e| bad(e.to_string()))?;
                                    let n = v
                                        .as_f64()
                                        .or_else(|| v.as_bool().map(|b| f64::from(u8::from(b))))
                                        .ok_or_else(|| bad(format!("set: '{k}' is a number or true/false")))?;
                                    Ok((k.clone(), n))
                                })
                                .collect::<Result<_>>()?,
                        ),
                    })
                })
                .collect::<Result<Vec<_>>>()
                .map_err(at)?;
            Ok(Rule {
                name: name.clone(),
                about: d.about.clone(),
                trigger,
                when,
                then,
                cooldown: Duration::from_secs(u64::from(d.cooldown.min(86_400))),
            })
        })
        .collect()
}

// ─── Firing ─────────────────────────────────────────────────────────────────

/// What happened around the NPC since the last look.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Events {
    /// New lines of players near: `(who, text)`.
    pub heard: Vec<(String, String)>,
    /// Players near, and other NPCs near.
    pub players: Vec<String>,
    pub npcs: Vec<String>,
}

/// A rule that fired, for whom.
#[derive(Debug, Clone, PartialEq)]
pub struct Fired {
    pub rule: String,
    /// The person concerned: who spoke, who came near.
    pub who: Option<String>,
    pub then: Vec<Effect>,
}

/// What a set of rules remembers between looks: what was near, what was true,
/// when each fired.
#[derive(Debug, Default)]
pub struct Watch {
    near: HashSet<String>,
    was: HashMap<String, bool>,
    last: HashMap<(String, Option<String>), Instant>,
}

impl Watch {
    /// The rules that fire now. A `becomes` rule fires when its condition turns
    /// true (not while it stays so); `meets`, when someone comes near (not while
    /// they stay); `hears`, on a new line. Each respects its cooldown, per person.
    pub fn look(&mut self, rules: &[Rule], facts: &Facts, events: &Events, now: Instant) -> Vec<Fired> {
        let near: HashSet<String> = events.players.iter().chain(&events.npcs).cloned().collect();
        let arrived: Vec<&String> = near.iter().filter(|w| !self.near.contains(*w)).collect();
        let mut out = Vec::new();
        for r in rules {
            let mut who: Vec<Option<String>> = Vec::new();
            match &r.trigger {
                Trigger::Hears(phrases) => {
                    for (w, t) in &events.heard {
                        let n = normalize(t);
                        let said: Vec<&str> = n.split(' ').filter(|x| !x.is_empty()).collect();
                        if matches(&said, phrases) {
                            who.push(Some(w.clone()));
                        }
                    }
                }
                Trigger::Meets { npc } => {
                    let pool = if *npc { &events.npcs } else { &events.players };
                    who.extend(arrived.iter().filter(|w| pool.contains(w)).map(|w| Some((*w).clone())));
                }
                Trigger::Becomes(c) => {
                    let now_true = c.test(facts);
                    let before = self.was.insert(r.name.clone(), now_true).unwrap_or(false);
                    if now_true && !before {
                        who.push(None);
                    }
                }
            }
            for w in who {
                if !r.when.iter().all(|c| c.test(facts)) {
                    continue;
                }
                let key = (r.name.clone(), w.clone());
                if self.last.get(&key).is_some_and(|t| now.duration_since(*t) < r.cooldown) {
                    continue;
                }
                self.last.insert(key, now);
                out.push(Fired { rule: r.name.clone(), who: w, then: r.then.clone() });
            }
        }
        self.near = near;
        out
    }
}

/// The urges rules gave, as the mind reads them (`want.<goal>`).
#[derive(Debug, Default)]
pub struct Urges(HashMap<String, (f64, Instant)>);

impl Urges {
    pub fn give(&mut self, goal: &str, strength: f64, duration: Duration, now: Instant) {
        let e = self.0.entry(goal.to_string()).or_insert((0.0, now));
        e.0 = e.0.max(strength);
        e.1 = e.1.max(now + duration);
    }

    /// `want.<goal>` inputs, the strongest of a promise and an urge winning.
    pub fn into_inputs(&mut self, inputs: &mut Facts, now: Instant) {
        self.0.retain(|_, (_, until)| *until > now);
        for (goal, (s, _)) in &self.0 {
            let k = format!("want.{goal}");
            let v = inputs.get(&k).copied().unwrap_or(0.0).max(*s);
            inputs.insert(k, v);
        }
    }

    /// The goal is reached: the urge is spent.
    pub fn spend(&mut self, goal: &str) {
        self.0.remove(goal);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const YAML: &str = r#"
accueillir:
  on: { meets: player }
  when: ["!shift.work"]
  then:
    - say: "Bienvenue au village !"
  cooldown: 300
soir:
  on: { becomes: "hour >= 0.75" }
  then:
    - want: { goal: manger, strength: 0.7 }
    - set: { has.soir: true }
travail:
  on: { hears: [du travail, mission] }
  then:
    - dialogue: missions
"#;

    fn rules() -> Vec<Rule> {
        let defs: BTreeMap<String, RuleDef> = serde_yaml::from_str(YAML).unwrap();
        compile(&defs, &["manger", "flaner"], &["missions".to_string()]).unwrap()
    }

    #[test]
    fn rules_are_checked_against_their_mind() {
        assert_eq!(rules().len(), 3);
        let bad = |y: &str| {
            let d: BTreeMap<String, RuleDef> = serde_yaml::from_str(y).unwrap();
            compile(&d, &["manger"], &[]).is_err()
        };
        assert!(bad("r: { on: { meets: chat }, then: [ { say: x } ] }"), "player or npc");
        assert!(bad("r: { on: { meets: player }, then: [ { want: { goal: voler } } ] }"), "no such goal");
        assert!(bad("r: { on: { meets: player }, then: [ { dialogue: absent } ] }"), "not the mind's dialogue");
        assert!(bad("r: { on: { meets: player }, then: [ { set: { need.faim: 3 } } ] }"), "only has.*");
        assert!(bad("r: { on: { meets: player }, then: [] }"), "an effect");
        assert!(serde_yaml::from_str::<BTreeMap<String, RuleDef>>("r: { on: { flies: x }, then: [] }").is_err());
    }

    #[test]
    fn a_rule_fires_on_its_trigger_once_and_waits_its_cooldown() {
        let r = rules();
        let mut w = Watch::default();
        let t0 = Instant::now();
        let ev = |players: &[&str], heard: &[(&str, &str)]| Events {
            heard: heard.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(),
            players: players.iter().map(|p| p.to_string()).collect(),
            npcs: vec![],
        };
        let facts: Facts = [("hour".to_string(), 0.5)].into();
        let f = w.look(&r, &facts, &ev(&["alice"], &[]), t0);
        assert_eq!(f.len(), 1);
        assert_eq!((f[0].rule.as_str(), f[0].who.as_deref()), ("accueillir", Some("alice")));
        assert!(w.look(&r, &facts, &ev(&["alice"], &[]), t0).is_empty(), "she stays: no second welcome");
        assert!(w.look(&r, &facts, &ev(&[], &[]), t0).is_empty());
        assert!(w.look(&r, &facts, &ev(&["alice"], &[]), t0 + Duration::from_secs(10)).is_empty(), "back too soon");
        assert_eq!(w.look(&r, &facts, &ev(&[], &[]), t0 + Duration::from_secs(400)).len(), 0);
        assert_eq!(
            w.look(&r, &facts, &ev(&["alice"], &[]), t0 + Duration::from_secs(400)).len(),
            1,
            "after its cooldown"
        );
        let working: Facts = [("shift.work".to_string(), 1.0)].into();
        assert!(w.look(&r, &working, &ev(&["bob"], &[]), t0 + Duration::from_secs(500)).is_empty(), "at work: not now");

        // A condition that becomes true fires once.
        let evening: Facts = [("hour".to_string(), 0.8)].into();
        let f = w.look(&r, &evening, &ev(&[], &[]), t0 + Duration::from_secs(600));
        assert_eq!(f.iter().map(|x| x.rule.as_str()).collect::<Vec<_>>(), ["soir"]);
        assert!(w.look(&r, &evening, &ev(&[], &[]), t0 + Duration::from_secs(700)).is_empty(), "it stays true: once");

        // Words heard, plurals too.
        let f = w.look(&r, &facts, &ev(&[], &[("carl", "Vous avez des missions ?")]), t0 + Duration::from_secs(800));
        assert_eq!((f[0].rule.as_str(), f[0].who.as_deref()), ("travail", Some("carl")));
    }

    #[test]
    fn an_urge_is_weighed_like_a_promise_and_fades() {
        let mut u = Urges::default();
        let t0 = Instant::now();
        u.give("manger", 0.7, Duration::from_secs(60), t0);
        let mut i: Facts = [("want.manger".to_string(), 0.8)].into();
        u.into_inputs(&mut i, t0);
        assert_eq!(i["want.manger"], 0.8, "a stronger promise wins");
        let mut i = Facts::new();
        u.into_inputs(&mut i, t0);
        assert_eq!(i["want.manger"], 0.7);
        let mut i = Facts::new();
        u.into_inputs(&mut i, t0 + Duration::from_secs(61));
        assert!(i.is_empty(), "faded");
    }
}
