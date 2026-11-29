//! A mind file (`docs/NPC_CERVEAU.md` §2): what an NPC needs, wants and knows how
//! to do, as data. Read, checked, then compiled: fact names become small integers,
//! so planning runs on compact states.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::Deserialize;

use crate::error::{NpcError, Result};

pub const FORMAT_VERSION: u32 = 1;
pub const MAX_BYTES: usize = 256 * 1024;
/// A need's scale.
pub const NEED_MAX: f64 = 100.0;
/// Deepest task decomposition (and longest plan).
pub const MAX_DEPTH: usize = 32;

// ─── As written ─────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MindFile {
    pub format_version: u32,
    #[serde(default)]
    pub needs: BTreeMap<String, NeedDef>,
    /// Personality, 0..1: a value, or a range each NPC draws its own in.
    #[serde(default)]
    pub traits: BTreeMap<String, TraitDef>,
    pub goals: BTreeMap<String, GoalDef>,
    pub tasks: BTreeMap<String, Vec<MethodDef>>,
    #[serde(default)]
    pub operators: BTreeMap<String, OperatorDef>,
    /// Its dialogue trees (`config/dialogues/<id>.yaml`).
    #[serde(default)]
    pub dialogues: Vec<String>,
    /// « Quand… alors… » (`mind::rules`).
    #[serde(default)]
    pub rules: BTreeMap<String, super::rules::RuleDef>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NeedDef {
    /// Where it starts, 0..100.
    #[serde(default)]
    pub start: f64,
    /// Drift per planetary hour (negative: it empties).
    #[serde(default)]
    pub per_hour: f64,
    /// What the NPC feels when it is high (60 and more), told to its model:
    /// `tu as faim`.
    #[serde(default)]
    pub high: Option<String>,
    /// … and when it is low (30 and less): `tu te sens seul`.
    #[serde(default)]
    pub low: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum TraitDef {
    Fixed(f64),
    Ranged(TraitRange),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TraitRange {
    #[serde(default)]
    pub min: f64,
    #[serde(default = "one")]
    pub max: f64,
    /// How it shows, said to the NPC's model when it is high (`chaleureux`)…
    #[serde(default)]
    pub high: Option<String>,
    /// … or low (`réservé`).
    #[serde(default)]
    pub low: Option<String>,
}

/// A trait of personality, compiled.
#[derive(Debug, Clone, PartialEq)]
pub struct Trait {
    pub name: String,
    pub min: f64,
    pub max: f64,
    pub high: Option<String>,
    pub low: Option<String>,
}

/// FNV-1a: a hash that stays the same from one build to the next.
fn stable_hash(parts: &[&str]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for p in parts {
        for b in p.bytes().chain([0u8]) {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    h
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoalDef {
    #[serde(default = "one")]
    pub weight: f64,
    #[serde(default)]
    pub consider: Vec<ConsiderDef>,
    /// The task that achieves it.
    pub task: String,
    /// Takes over at once from a goal under way, whatever the margin.
    #[serde(default)]
    pub urgent: bool,
    /// What it is, in a few words, for the NPC's model: `aider quelqu'un à
    /// porter quelque chose`.
    #[serde(default)]
    pub about: Option<String>,
    /// The model may commit the NPC to it, for whoever it talks to (`want.<goal>`).
    #[serde(default)]
    pub promise: bool,
}

fn one() -> f64 {
    1.0
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConsiderDef {
    pub input: String,
    #[serde(default)]
    pub curve: Curve,
}

/// How an input becomes a score in 0..1. Written `bool`, `not`, `linear`,
/// `inverse`, or with its parameters: `{ linear: { from, to } }`,
/// `{ logistic: { mid, steep } }`, `{ threshold: 60 }`.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Default)]
#[serde(try_from = "CurveDef")]
pub enum Curve {
    /// 1 when the input is on (> 0).
    #[default]
    Bool,
    /// 1 when the input is off.
    Not,
    /// From 0 at `from` to 1 at `to` (default: the input's own scale).
    Linear(Option<Span>),
    /// From 1 at `from` to 0 at `to`.
    Inverse(Option<Span>),
    /// S-shaped around `mid`.
    Logistic { mid: f64, steep: f64 },
    /// 1 from this value on.
    Threshold(f64),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum CurveDef {
    Name(String),
    Full(CurveFull),
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields, remote = "Self")]
enum CurveFull {
    Linear(Span),
    Inverse(Span),
    Logistic { mid: f64, steep: f64 },
    Threshold(f64),
}

impl<'de> Deserialize<'de> for CurveFull {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        struct Derived(CurveFull);
        impl<'de> Deserialize<'de> for Derived {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
                CurveFull::deserialize(d).map(Derived)
            }
        }
        serde_yaml::with::singleton_map::deserialize::<Derived, _>(d).map(|x| x.0)
    }
}

impl TryFrom<CurveDef> for Curve {
    type Error = String;

    fn try_from(d: CurveDef) -> std::result::Result<Self, String> {
        Ok(match d {
            CurveDef::Name(n) => match n.as_str() {
                "bool" => Self::Bool,
                "not" => Self::Not,
                "linear" => Self::Linear(None),
                "inverse" => Self::Inverse(None),
                other => {
                    return Err(format!("unknown curve '{other}' (bool, not, linear, inverse, logistic, threshold)"))
                }
            },
            CurveDef::Full(CurveFull::Linear(s)) => Self::Linear(Some(s)),
            CurveDef::Full(CurveFull::Inverse(s)) => Self::Inverse(Some(s)),
            CurveDef::Full(CurveFull::Logistic { mid, steep }) => Self::Logistic { mid, steep },
            CurveDef::Full(CurveFull::Threshold(t)) => Self::Threshold(t),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Span {
    pub from: f64,
    pub to: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MethodDef {
    /// Conditions on facts: `at.cantine`, `!has.box`, `need.faim > 50`.
    #[serde(default)]
    pub when: Vec<String>,
    #[serde(rename = "do")]
    pub steps: Vec<StepDef>,
}

/// A step: a task or operator by name, or a primitive written in place.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum StepDef {
    Named(String),
    Inline(PrimitiveDef),
}

/// What the Rust side knows how to do (`mind::exec`), written `{ wait: 600 }`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields, remote = "Self")]
pub enum PrimitiveDef {
    /// Walk to a place: a named one (`cantine`, `travail`, `maison`…).
    WalkTo(String),
    /// Stand there, seconds.
    Wait(u32),
    /// Stroll around, within this radius (m).
    Stroll(f64),
    /// Find someone to talk to and join them (`someone`).
    Meet(String),
    /// Talk with whoever was met, seconds.
    Chat(u32),
    /// Run one of the service's actions, until it has nothing left to do.
    Action(String),
    /// Let these actions take turns as the service arbitrated them, for a
    /// while (a trade not yet cut into steps: the depot's).
    Routine { actions: Vec<String>, seconds: u32 },
    /// Reach these conditions with whatever operators get there (GOAP).
    Achieve(Vec<String>),
}

/// A one-key map, `{ wait: 600 }`, rather than a YAML tag.
impl<'de> Deserialize<'de> for PrimitiveDef {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        struct Derived(PrimitiveDef);
        impl<'de> Deserialize<'de> for Derived {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
                PrimitiveDef::deserialize(d).map(Derived)
            }
        }
        serde_yaml::with::singleton_map::deserialize::<Derived, _>(d).map(|x| x.0)
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OperatorDef {
    pub primitive: PrimitiveDef,
    #[serde(default)]
    pub requires: Vec<String>,
    /// `need.*`: added (a change); anything else: set (`true`, `false`, a number).
    #[serde(default)]
    pub effects: BTreeMap<String, serde_yaml::Value>,
    #[serde(default = "cost")]
    pub cost: u32,
}

fn cost() -> u32 {
    1
}

// ─── Compiled ───────────────────────────────────────────────────────────────

/// A fact's number, in a [`State`].
pub type FactId = u16;

/// The values of every fact the mind speaks of (bools are 0/1, needs 0..100).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct State(pub Vec<i32>);

impl State {
    pub fn get(&self, f: FactId) -> i32 {
        self.0.get(f as usize).copied().unwrap_or(0)
    }

    pub fn set(&mut self, f: FactId, v: i32) {
        if let Some(x) = self.0.get_mut(f as usize) {
            *x = v;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmp {
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
}

/// A condition on one fact.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cond {
    pub fact: FactId,
    pub cmp: Cmp,
    pub value: i32,
}

impl Cond {
    pub fn holds(&self, s: &State) -> bool {
        let v = s.get(self.fact);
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Set(i32),
    /// Kept within 0..100 (needs).
    Add(i32),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Effect {
    pub fact: FactId,
    pub change: Change,
}

impl Effect {
    pub fn apply(&self, s: &mut State) {
        let v = match self.change {
            Change::Set(v) => v,
            Change::Add(d) => (s.get(self.fact) + d).clamp(0, NEED_MAX as i32),
        };
        s.set(self.fact, v);
    }
}

/// A primitive, its places resolved to facts.
#[derive(Debug, Clone, PartialEq)]
pub enum Primitive {
    WalkTo(String),
    Wait(u32),
    Stroll(f64),
    Meet(String),
    Chat(u32),
    Action(String),
    Routine(Vec<String>, u32),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Operator {
    pub name: String,
    pub primitive: Primitive,
    pub requires: Vec<Cond>,
    pub effects: Vec<Effect>,
    pub cost: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Task(usize),
    Operator(usize),
    /// A primitive written in place: no declared effect beyond its own
    /// (`walk_to` puts the NPC at the place).
    Primitive(Primitive),
    Achieve(Vec<Cond>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Method {
    pub when: Vec<Cond>,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Task {
    pub name: String,
    pub methods: Vec<Method>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Consider {
    pub input: String,
    pub curve: Curve,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Goal {
    pub name: String,
    pub weight: f64,
    pub consider: Vec<Consider>,
    pub task: usize,
    pub urgent: bool,
    pub about: Option<String>,
    pub promise: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Need {
    pub name: String,
    pub fact: FactId,
    pub start: f64,
    pub per_hour: f64,
    pub high: Option<String>,
    pub low: Option<String>,
}

/// A mind ready to run.
#[derive(Debug, Clone, PartialEq)]
pub struct Mind {
    /// Fact names, by id.
    pub facts: Vec<String>,
    index: HashMap<String, FactId>,
    pub needs: Vec<Need>,
    pub traits: Vec<Trait>,
    pub goals: Vec<Goal>,
    pub tasks: Vec<Task>,
    pub operators: Vec<Operator>,
    pub dialogues: Vec<String>,
    pub rules: Vec<super::rules::Rule>,
}

/// Inputs given by the senses: their prefix, and whether a name follows.
const INPUTS: [(&str, bool); 12] = [
    ("want", true),
    ("invited", false),
    // From the game's services (`mind::knowledge`).
    ("money", false),
    ("owns", true),
    ("need", true),
    ("trait", true),
    ("shift", true),
    ("at", true),
    ("role", true),
    ("has", true),
    ("nearby", true),
    ("hour", false),
];
const SHIFTS: [&str; 5] = ["work", "transmission", "meal", "mandatory", "off"];
const NEARBY: [&str; 2] = ["npc", "player"];

impl Mind {
    pub fn parse(yaml: &str) -> Result<Self> {
        if yaml.len() > MAX_BYTES {
            return Err(bad(format!("mind larger than {MAX_BYTES} bytes")));
        }
        #[derive(Deserialize)]
        struct Version {
            format_version: u32,
        }
        let v: Version = serde_yaml::from_str(yaml)?;
        if v.format_version != FORMAT_VERSION {
            return Err(bad(format!(
                "format_version {} is not supported (this reads {FORMAT_VERSION})",
                v.format_version
            )));
        }
        Self::compile(serde_yaml::from_str(yaml)?)
    }

    pub fn load(path: &str) -> Result<Self> {
        let text = std::fs::read_to_string(path)?;
        Self::parse(&text).map_err(|e| bad(format!("{path}: {e}")))
    }

    pub fn fact(&self, name: &str) -> Option<FactId> {
        self.index.get(name).copied()
    }

    /// A state with every fact at 0.
    pub fn blank(&self) -> State {
        State(vec![0; self.facts.len()])
    }

    /// One NPC's personality: each trait drawn in its range from `seed` (its
    /// id), always the same for the same NPC; `set` (its definition's) wins.
    pub fn draw_traits(&self, seed: &str, set: &BTreeMap<String, f64>) -> BTreeMap<String, f64> {
        self.traits
            .iter()
            .map(|t| {
                let v = set.get(&t.name).copied().filter(|v| (0.0..=1.0).contains(v)).unwrap_or_else(|| {
                    let u = (stable_hash(&[seed, &t.name]) >> 11) as f64 / (1u64 << 53) as f64;
                    t.min + (t.max - t.min) * u
                });
                (t.name.clone(), v)
            })
            .collect()
    }

    /// How a personality shows: the words of its marked traits.
    pub fn personality(&self, traits: &BTreeMap<String, f64>) -> Vec<String> {
        self.traits
            .iter()
            .filter_map(|t| match traits.get(&t.name).copied()? {
                v if v >= 0.66 => t.high.clone(),
                v if v <= 0.33 => t.low.clone(),
                _ => None,
            })
            .collect()
    }

    pub fn goal(&self, name: &str) -> Option<usize> {
        self.goals.iter().position(|g| g.name == name)
    }

    /// The actions its `action:` steps run, for the caller to check they exist.
    pub fn actions(&self) -> HashSet<&str> {
        let inline = self.tasks.iter().flat_map(|t| &t.methods).flat_map(|m| &m.steps).filter_map(|s| match s {
            Step::Primitive(p) => Some(p),
            _ => None,
        });
        self.operators
            .iter()
            .map(|o| &o.primitive)
            .chain(inline)
            .flat_map(|p| match p {
                Primitive::Action(a) => vec![a.as_str()],
                Primitive::Routine(list, _) => list.iter().map(String::as_str).collect(),
                _ => Vec::new(),
            })
            .collect()
    }

    /// The places its `walk_to:` steps name.
    pub fn places(&self) -> HashSet<&str> {
        self.facts.iter().filter_map(|f| f.strip_prefix("at.")).collect()
    }

    fn compile(file: MindFile) -> Result<Self> {
        let mut c = Compiler::default();
        let task_ix: HashMap<&str, usize> = file.tasks.keys().enumerate().map(|(i, n)| (n.as_str(), i)).collect();
        let op_ix: HashMap<&str, usize> = file.operators.keys().enumerate().map(|(i, n)| (n.as_str(), i)).collect();
        if let Some(n) = file.tasks.keys().find(|n| op_ix.contains_key(n.as_str())) {
            return Err(bad(format!("'{n}' is both a task and an operator")));
        }

        let mut needs = Vec::new();
        for (name, d) in &file.needs {
            if !(0.0..=NEED_MAX).contains(&d.start) || !d.per_hour.is_finite() {
                return Err(bad(format!("need '{name}': start within 0..100, a finite per_hour")));
            }
            needs.push(Need {
                name: name.clone(),
                fact: c.fact(&format!("need.{name}"))?,
                start: d.start,
                per_hour: d.per_hour,
                high: d.high.clone(),
                low: d.low.clone(),
            });
        }
        let mut traits = Vec::new();
        for (name, d) in &file.traits {
            let (min, max, high, low) = match d {
                TraitDef::Fixed(v) => (*v, *v, None, None),
                TraitDef::Ranged(r) => (r.min, r.max, r.high.clone(), r.low.clone()),
            };
            if !((0.0..=1.0).contains(&min) && (0.0..=1.0).contains(&max) && min <= max) {
                return Err(bad(format!("trait '{name}' must be within 0..1 (min ≤ max)")));
            }
            traits.push(Trait { name: name.clone(), min, max, high, low });
        }

        let mut operators = Vec::new();
        for (name, d) in &file.operators {
            let primitive = c
                .primitive(&d.primitive)?
                .ok_or_else(|| bad(format!("operator '{name}': `achieve` is a step, not an operator")))?;
            let requires = d.requires.iter().map(|w| c.cond(w)).collect::<Result<_>>()?;
            let mut effects = Vec::new();
            for (k, v) in &d.effects {
                effects.push(c.effect(k, v).map_err(|e| bad(format!("operator '{name}': {e}")))?);
            }
            operators.push(Operator { name: name.clone(), primitive, requires, effects, cost: d.cost.max(1) });
        }

        let mut tasks = Vec::new();
        for (name, methods) in &file.tasks {
            if methods.is_empty() {
                return Err(bad(format!("task '{name}' has no method")));
            }
            let mut out = Vec::new();
            for m in methods {
                let when = m.when.iter().map(|w| c.cond(w)).collect::<Result<_>>()?;
                if m.steps.is_empty() {
                    return Err(bad(format!("task '{name}': a method without steps")));
                }
                let mut steps = Vec::new();
                for s in &m.steps {
                    steps.push(match s {
                        StepDef::Named(n) => match (task_ix.get(n.as_str()), op_ix.get(n.as_str())) {
                            (Some(t), _) => Step::Task(*t),
                            (_, Some(o)) => Step::Operator(*o),
                            _ => return Err(bad(format!("task '{name}': unknown task or operator '{n}'"))),
                        },
                        StepDef::Inline(PrimitiveDef::Achieve(conds)) => {
                            Step::Achieve(conds.iter().map(|w| c.cond(w)).collect::<Result<_>>()?)
                        }
                        StepDef::Inline(p) => Step::Primitive(c.primitive(p)?.expect("not achieve")),
                    });
                }
                out.push(Method { when, steps });
            }
            tasks.push(Task { name: name.clone(), methods: out });
        }

        let mut goals = Vec::new();
        for (name, g) in &file.goals {
            let task = *task_ix
                .get(g.task.as_str())
                .ok_or_else(|| bad(format!("goal '{name}': unknown task '{}'", g.task)))?;
            if !(g.weight.is_finite() && g.weight >= 0.0) {
                return Err(bad(format!("goal '{name}': weight must be a positive number")));
            }
            let mut consider = Vec::new();
            for k in &g.consider {
                c.input(&k.input).map_err(|e| bad(format!("goal '{name}': {e}")))?;
                check_curve(&k.curve).map_err(|e| bad(format!("goal '{name}': {e}")))?;
                consider.push(Consider { input: k.input.clone(), curve: k.curve });
            }
            if g.promise && g.about.is_none() {
                return Err(bad(format!("goal '{name}': a goal one may promise says what it is (`about`)")));
            }
            goals.push(Goal {
                name: name.clone(),
                weight: g.weight,
                consider,
                task,
                urgent: g.urgent,
                about: g.about.clone(),
                promise: g.promise,
            });
        }
        if goals.is_empty() {
            return Err(bad("a mind needs at least one goal".into()));
        }

        let names: Vec<&str> = goals.iter().map(|g| g.name.as_str()).collect();
        let rules = super::rules::compile(&file.rules, &names, &file.dialogues)?;
        let mind = Mind {
            facts: c.facts,
            index: c.index,
            needs,
            traits,
            goals,
            tasks,
            operators,
            dialogues: file.dialogues,
            rules,
        };
        mind.check_cycles()?;
        Ok(mind)
    }

    /// A task may not lead back to itself: plans stay finite.
    fn check_cycles(&self) -> Result<()> {
        fn visit(m: &Mind, t: usize, path: &mut Vec<usize>, done: &mut HashSet<usize>) -> Result<()> {
            if path.contains(&t) {
                let names: Vec<&str> = path.iter().chain([&t]).map(|i| m.tasks[*i].name.as_str()).collect();
                return Err(bad(format!("tasks call each other in a loop: {}", names.join(" → "))));
            }
            if !done.insert(t) {
                return Ok(());
            }
            path.push(t);
            for method in &m.tasks[t].methods {
                for s in &method.steps {
                    if let Step::Task(u) = s {
                        visit(m, *u, path, done)?;
                    }
                }
            }
            path.pop();
            Ok(())
        }
        let mut done = HashSet::new();
        for t in 0..self.tasks.len() {
            let mut path = Vec::new();
            done.remove(&t);
            visit(self, t, &mut path, &mut done)?;
        }
        Ok(())
    }
}

/// Is `name` an input the senses give (`need.faim`, `has.course`, `hour`…)?
pub fn check_input(name: &str) -> Result<()> {
    Compiler::default().input(name)
}

fn check_curve(c: &Curve) -> std::result::Result<(), String> {
    let finite = |x: f64| x.is_finite();
    let ok = match c {
        Curve::Linear(Some(s)) | Curve::Inverse(Some(s)) => finite(s.from) && finite(s.to) && s.from != s.to,
        Curve::Logistic { mid, steep } => finite(*mid) && finite(*steep) && *steep != 0.0,
        Curve::Threshold(t) => finite(*t),
        _ => true,
    };
    if ok {
        Ok(())
    } else {
        Err(format!("invalid curve {c:?}"))
    }
}

fn bad(m: String) -> NpcError {
    NpcError::BadRequest(m)
}

#[derive(Default)]
struct Compiler {
    facts: Vec<String>,
    index: HashMap<String, FactId>,
}

impl Compiler {
    fn fact(&mut self, name: &str) -> Result<FactId> {
        self.input(name)?;
        if let Some(f) = self.index.get(name) {
            return Ok(*f);
        }
        let id = FactId::try_from(self.facts.len()).map_err(|_| bad("too many facts".into()))?;
        self.facts.push(name.to_string());
        self.index.insert(name.to_string(), id);
        Ok(id)
    }

    /// An input or fact name the senses can give.
    fn input(&self, name: &str) -> std::result::Result<(), NpcError> {
        let (prefix, rest) = match name.split_once('.') {
            Some((p, r)) => (p, Some(r)),
            None => (name, None),
        };
        let Some((_, named)) = INPUTS.iter().find(|(p, _)| *p == prefix) else {
            let known: Vec<&str> = INPUTS.iter().map(|(p, _)| *p).collect();
            return Err(bad(format!("unknown input '{name}' (one of: {})", known.join(", "))));
        };
        let valid_name = |r: &str| !r.is_empty() && r.chars().all(|c| c.is_alphanumeric() || c == '_');
        match (named, rest) {
            (true, Some(r)) if valid_name(r) => {}
            (false, None) => {}
            _ => return Err(bad(format!("malformed input '{name}'"))),
        }
        match (prefix, rest) {
            ("shift", Some(r)) if !SHIFTS.contains(&r) => Err(bad(format!("'{name}': shift is one of {SHIFTS:?}"))),
            ("nearby", Some(r)) if !NEARBY.contains(&r) => Err(bad(format!("'{name}': nearby is one of {NEARBY:?}"))),
            _ => Ok(()),
        }
    }

    /// `fact`, `!fact`, or `fact <op> number`.
    fn cond(&mut self, text: &str) -> Result<Cond> {
        let t = text.trim();
        if let Some(f) = t.strip_prefix('!') {
            return Ok(Cond { fact: self.fact(f.trim())?, cmp: Cmp::Eq, value: 0 });
        }
        for (op, cmp) in
            [(">=", Cmp::Ge), ("<=", Cmp::Le), ("!=", Cmp::Ne), ("==", Cmp::Eq), (">", Cmp::Gt), ("<", Cmp::Lt)]
        {
            if let Some((f, v)) = t.split_once(op) {
                let value: i32 = v.trim().parse().map_err(|_| bad(format!("'{text}': a whole number after {op}")))?;
                return Ok(Cond { fact: self.fact(f.trim())?, cmp, value });
            }
        }
        Ok(Cond { fact: self.fact(t)?, cmp: Cmp::Ne, value: 0 })
    }

    fn effect(&mut self, key: &str, v: &serde_yaml::Value) -> Result<Effect> {
        let fact = self.fact(key)?;
        let change = match (key.starts_with("need."), v) {
            (true, serde_yaml::Value::Number(n)) => Change::Add(n.as_i64().unwrap_or(0).clamp(-100, 100) as i32),
            (false, serde_yaml::Value::Bool(b)) => Change::Set(i32::from(*b)),
            (false, serde_yaml::Value::Number(n)) => Change::Set(n.as_i64().unwrap_or(0) as i32),
            _ => return Err(bad(format!("effect on '{key}': a change for a need, true/false or a number otherwise"))),
        };
        Ok(Effect { fact, change })
    }

    fn primitive(&mut self, p: &PrimitiveDef) -> Result<Option<Primitive>> {
        let place = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || c == '_');
        Ok(Some(match p {
            PrimitiveDef::WalkTo(to) => {
                if !place(to) {
                    return Err(bad(format!("walk_to: malformed place '{to}'")));
                }
                self.fact(&format!("at.{to}"))?;
                Primitive::WalkTo(to.clone())
            }
            PrimitiveDef::Wait(s) => Primitive::Wait((*s).min(24 * 3600)),
            PrimitiveDef::Stroll(r) if r.is_finite() && *r > 0.0 && *r <= 500.0 => Primitive::Stroll(*r),
            PrimitiveDef::Stroll(r) => return Err(bad(format!("stroll: radius {r} out of 0..500 m"))),
            PrimitiveDef::Meet(who) => Primitive::Meet(who.clone()),
            PrimitiveDef::Chat(s) => Primitive::Chat((*s).min(3600)),
            PrimitiveDef::Action(a) => Primitive::Action(a.clone()),
            PrimitiveDef::Routine { actions, .. } if actions.is_empty() => {
                return Err(bad("routine: at least one action".into()));
            }
            PrimitiveDef::Routine { actions, seconds } => {
                Primitive::Routine(actions.clone(), (*seconds).clamp(1, 24 * 3600))
            }
            PrimitiveDef::Achieve(_) => return Ok(None),
        }))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub const VILLAGE: &str = r#"
format_version: 1
needs:
  faim: { start: 30, per_hour: 5 }
  social: { start: 50, per_hour: -4 }
traits: { sociable: 0.6 }
goals:
  manger:
    consider: [{ input: need.faim, curve: { logistic: { mid: 60, steep: 0.15 } } }]
    task: prendre_un_repas
  bavarder:
    consider:
      - { input: need.social, curve: { inverse: { from: 0, to: 100 } } }
      - { input: nearby.npc }
      - { input: trait.sociable, curve: linear }
    task: bavarder
  flaner: { weight: 0.15, task: flaner }
tasks:
  prendre_un_repas:
    - when: [at.cantine]
      do: [manger_sur_place]
    - do: [{ walk_to: cantine }, manger_sur_place]
  bavarder:
    - do: [{ meet: someone }, { chat: 60 }]
  flaner:
    - do: [{ stroll: 15 }, { wait: 20 }]
operators:
  manger_sur_place:
    primitive: { wait: 600 }
    requires: [at.cantine]
    effects: { need.faim: -70 }
"#;

    #[test]
    fn a_mind_is_read_and_its_names_become_numbers() {
        let m = Mind::parse(VILLAGE).unwrap();
        assert_eq!(m.goals.len(), 3);
        let faim = m.fact("need.faim").unwrap();
        assert_eq!(m.needs.iter().find(|n| n.name == "faim").unwrap().fact, faim);
        assert!(m.places().contains("cantine"));
        let eat = &m.operators[0];
        assert_eq!(eat.effects, [Effect { fact: faim, change: Change::Add(-70) }]);
        assert_eq!(eat.requires[0], Cond { fact: m.fact("at.cantine").unwrap(), cmp: Cmp::Ne, value: 0 });
    }

    #[test]
    fn mistakes_are_refused_with_a_reason() {
        for (from, to, why) in [
            ("task: prendre_un_repas", "task: dormir", "unknown task"),
            ("{ input: nearby.npc }", "{ input: nearby.chat }", "nearby is one of"),
            ("{ input: nearby.npc }", "{ input: humeur.joie }", "unknown input"),
            ("[{ stroll: 15 }", "[{ voler: 15 }", "did not match"),
            ("[{ stroll: 15 }", "[{ stroll: 900 }", "out of 0..500"),
            ("[manger_sur_place]", "[manger_ailleurs]", "unknown task or operator"),
            ("{ need.faim: -70 }", "{ need.faim: true }", "effect on"),
            ("format_version: 1", "format_version: 2", "not supported"),
            ("traits: { sociable: 0.6 }", "traits: { sociable: 3 }", "within 0..1"),
            ("traits: { sociable: 0.6 }", "traits: { sociable: { min: 0.8, max: 0.2 } }", "min ≤ max"),
            ("mid: 60, steep: 0.15", "mid: 60, steep: 0", "invalid curve"),
        ] {
            let text = VILLAGE.replace(from, to);
            assert_ne!(text, VILLAGE, "{from}");
            let e = Mind::parse(&text).unwrap_err().to_string();
            assert!(e.contains(why), "{to}: {e}");
        }
    }

    #[test]
    fn each_npc_draws_its_own_personality_and_keeps_it() {
        let m = Mind::parse(&VILLAGE.replace(
            "traits: { sociable: 0.6 }",
            "traits: { sociable: { min: 0.1, max: 0.9, high: bavard, low: taiseux }, fixe: 0.5 }",
        ))
        .unwrap();
        let none = BTreeMap::new();
        let a = m.draw_traits("npc-a", &none);
        assert_eq!(a, m.draw_traits("npc-a", &none), "the same NPC, the same character");
        assert!((0.1..=0.9).contains(&a["sociable"]) && a["fixe"] == 0.5);
        let many: Vec<f64> = (0..50).map(|i| m.draw_traits(&format!("npc-{i}"), &none)["sociable"]).collect();
        assert!(many.iter().any(|v| *v < 0.33) && many.iter().any(|v| *v > 0.66), "they differ");
        let set = BTreeMap::from([("sociable".to_string(), 0.95)]);
        assert_eq!(m.draw_traits("npc-a", &set)["sociable"], 0.95, "its definition wins");
        assert_eq!(m.personality(&m.draw_traits("x", &set)), ["bavard"]);
    }

    #[test]
    fn tasks_calling_each_other_in_a_loop_are_refused() {
        let text = VILLAGE
            .replace("do: [{ stroll: 15 }, { wait: 20 }]", "do: [bavarder]")
            .replace("do: [{ meet: someone }, { chat: 60 }]", "do: [flaner]");
        let e = Mind::parse(&text).unwrap_err().to_string();
        assert!(e.contains("loop"), "{e}");
    }
}

#[cfg(test)]
mod shipped {
    use super::*;

    #[test]
    fn the_shipped_minds_load_and_every_goal_has_a_plan_from_scratch() {
        for name in ["villager", "storekeeper"] {
            let m = Mind::load(&format!("config/minds/{name}.yaml")).unwrap();
            for g in &m.goals {
                assert!(crate::mind::plan::plan(&m, g.task, &m.blank()).is_some(), "{name}: {}", g.name);
            }
        }
    }
}
