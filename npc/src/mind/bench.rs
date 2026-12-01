//! The studio's test bench for a mind (`docs/NPC_CERVEAU.md`): in a situation
//! its author sets (hunger at 70, a friend near, evening…), how each goal
//! scores and why, which one wins, and the plan the planner finds for it.
//! Pure: the same functions the NPCs run, on no NPC.

use serde::Serialize;

use super::{
    model::{Mind, Primitive},
    plan::plan,
    utility::{curve, score, Inputs},
};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Considered {
    pub input: String,
    /// The input's value in the situation.
    pub value: f64,
    /// What its curve makes of it, 0..1.
    pub score: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Scored {
    pub goal: String,
    pub about: Option<String>,
    pub weight: f64,
    pub urgent: bool,
    pub score: f64,
    pub considered: Vec<Considered>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Step {
    /// For the author: `marcher jusqu'à cantine`.
    pub text: String,
    /// The operator or primitive behind it.
    pub label: String,
}

/// What happens, for the rules: a player says something, someone comes near.
#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    #[serde(default)]
    pub hears: Option<String>,
    /// `player` or `npc`.
    #[serde(default)]
    pub meets: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RuleFired {
    pub rule: String,
    pub about: Option<String>,
    /// What it does, in words.
    pub effects: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Bench {
    /// The rules that fired (their urges and facts count in the scores below).
    pub rules: Vec<RuleFired>,
    /// Best first.
    pub goals: Vec<Scored>,
    pub winner: Option<String>,
    /// The winner's plan; `None` with `winner`: no method works from here.
    pub plan: Option<Vec<Step>>,
    /// The situation as the mind saw it (defaults filled in).
    pub inputs: Inputs,
}

/// The situation, completed: needs where they start, traits halfway in their
/// range, unless the author set them.
pub fn situation(mind: &Mind, set: &Inputs) -> Inputs {
    let mut i = set.clone();
    for n in &mind.needs {
        i.entry(format!("need.{}", n.name)).or_insert(n.start);
    }
    for t in &mind.traits {
        i.entry(format!("trait.{}", t.name)).or_insert((t.min + t.max) / 2.0);
    }
    i
}

/// A step in words.
pub fn describe(p: &Primitive) -> String {
    match p {
        Primitive::WalkTo(place) => format!("marcher jusqu'à {place}"),
        Primitive::Wait(s) => format!("attendre {} min", s.div_ceil(60)),
        Primitive::Stroll(r) => format!("flâner (rayon {r:.0} m)"),
        Primitive::Meet(who) => format!("aller trouver {who}"),
        Primitive::Chat(s) => format!("discuter {} min", s.div_ceil(60)),
        Primitive::Action(a) => format!("faire « {a} »"),
        Primitive::Routine(actions, seconds) => {
            format!("travailler ({}) {} min", actions.join(", "), seconds.div_ceil(60))
        }
    }
}

/// An effect of a rule, in words.
pub fn describe_effect(e: &super::rules::Effect) -> String {
    use super::rules::Effect;
    match e {
        Effect::Say(t) => format!("dit « {t} »"),
        Effect::Dialogue(d) => format!("ouvre le dialogue « {d} »"),
        Effect::Want { goal, strength, duration } => {
            format!("a envie de « {goal} » ({:.0} %, {} min)", strength * 100.0, duration.as_secs().div_ceil(60))
        }
        Effect::Set(f) => {
            format!("retient {}", f.iter().map(|(k, v)| format!("{k} = {v}")).collect::<Vec<_>>().join(", "))
        }
    }
}

pub fn run(mind: &Mind, set: &Inputs) -> Bench {
    run_with(mind, set, &Event::default())
}

/// As [`run`], after `event`: the rules it fires change the situation first.
pub fn run_with(mind: &Mind, set: &Inputs, event: &Event) -> Bench {
    let mut inputs = situation(mind, set);
    let events = super::rules::Events {
        heard: event.hears.iter().map(|t| ("joueur".to_string(), t.clone())).collect(),
        players: (event.meets.as_deref() == Some("player")).then(|| "joueur".to_string()).into_iter().collect(),
        npcs: (event.meets.as_deref() == Some("npc")).then(|| "pnj".to_string()).into_iter().collect(),
    };
    let now = std::time::Instant::now();
    let fired = super::rules::Watch::default().look(&mind.rules, &inputs, &events, now);
    let mut urges = super::rules::Urges::default();
    for f in &fired {
        for e in &f.then {
            match e {
                super::rules::Effect::Want { goal, strength, duration } => urges.give(goal, *strength, *duration, now),
                super::rules::Effect::Set(facts) => inputs.extend(facts.iter().cloned()),
                _ => {}
            }
        }
    }
    urges.into_inputs(&mut inputs, now);
    let rules = fired
        .iter()
        .map(|f| RuleFired {
            rule: f.rule.clone(),
            about: mind.rules.iter().find(|r| r.name == f.rule).and_then(|r| r.about.clone()),
            effects: f.then.iter().map(describe_effect).collect(),
        })
        .collect();
    let mut goals: Vec<(usize, Scored)> = mind
        .goals
        .iter()
        .enumerate()
        .map(|(i, g)| {
            let considered = g
                .consider
                .iter()
                .map(|k| {
                    let value = inputs.get(&k.input).copied().unwrap_or(0.0);
                    Considered { input: k.input.clone(), value, score: curve(k.curve, value, &k.input) }
                })
                .collect();
            (
                i,
                Scored {
                    goal: g.name.clone(),
                    about: g.about.clone(),
                    weight: g.weight,
                    urgent: g.urgent,
                    score: score(g, &inputs),
                    considered,
                },
            )
        })
        .collect();
    goals.sort_by(|a, b| b.1.score.total_cmp(&a.1.score));
    let best = goals.first().filter(|(_, s)| s.score > 0.0).map(|(i, _)| *i);
    let plan = best.and_then(|g| {
        let mut state = mind.blank();
        for (i, name) in mind.facts.iter().enumerate() {
            state.0[i] = inputs.get(name).map_or(0, |v| v.round() as i32);
        }
        plan(mind, mind.goals[g].task, &state)
            .map(|steps| steps.iter().map(|p| Step { text: describe(&p.primitive), label: p.label.clone() }).collect())
    });
    Bench {
        rules,
        winner: best.map(|g| mind.goals[g].name.clone()),
        goals: goals.into_iter().map(|(_, s)| s).collect(),
        plan,
        inputs,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn villager() -> Mind {
        Mind::parse(&std::fs::read_to_string("src/mind/testdata/hungry_villager.yaml").unwrap()).unwrap()
    }

    #[test]
    fn a_hungry_villager_goes_to_eat_and_the_bench_says_why() {
        let m = villager();
        let b = run(&m, &[("need.hunger".to_string(), 90.0)].into());
        assert_eq!(b.winner.as_deref(), Some("eat"));
        let manger = &b.goals[0];
        assert_eq!(manger.considered[0].input, "need.hunger");
        assert!(manger.considered[0].score > 0.9, "{manger:?}");
        let plan = b.plan.expect("a way to eat");
        assert!(plan.iter().any(|s| s.text.starts_with("marcher jusqu'à")), "the walk is planned: {plan:?}");
        assert_eq!(b.inputs["trait.sociable"], (0.15 + 0.95) / 2.0, "a trait halfway in its range");
    }

    #[test]
    fn lonely_with_someone_near_it_goes_to_chat() {
        let m = villager();
        let set: Inputs = [("need.social", 5.0), ("nearby.npc", 1.0), ("trait.sociable", 0.9), ("need.hunger", 10.0)]
            .map(|(k, v)| (k.to_string(), v))
            .into();
        assert_eq!(run(&m, &set).winner.as_deref(), Some("chat"));
        let alone: Inputs =
            [("need.social", 5.0), ("nearby.npc", 0.0), ("need.hunger", 10.0)].map(|(k, v)| (k.to_string(), v)).into();
        assert_ne!(run(&m, &alone).winner.as_deref(), Some("chat"), "nobody near: no chat");
    }

    #[test]
    fn a_rule_changes_the_choice_on_the_bench() {
        let yaml = std::fs::read_to_string("src/mind/testdata/hungry_villager.yaml").unwrap()
            + "rules:\n  hunger_word:\n    about: un joueur parle de manger\n    on: { hears: [manger] }\n    then:\n      - want: { goal: eat, strength: 0.95 }\n      - say: \"J'ai une de ces faims !\"\n";
        let m = Mind::parse(&yaml).unwrap();
        let calm: Inputs = [("need.hunger".to_string(), 10.0)].into();
        assert_ne!(run(&m, &calm).winner.as_deref(), Some("eat"));
        let b = run_with(&m, &calm, &Event { hears: Some("On va manger ?".into()), meets: None });
        assert_eq!(b.rules.len(), 1);
        assert_eq!(b.rules[0].effects[1], "dit « J'ai une de ces faims ! »");
        assert_eq!(b.winner.as_deref(), Some("eat"), "the urge wins");
    }
}
