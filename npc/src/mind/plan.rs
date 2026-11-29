//! From a goal's task to the primitives to run (`docs/NPC_CERVEAU.md` §1, étage 3).
//!
//! HTN first: a task's methods are tried in order, each step simulated on a copy
//! of the state. GOAP for what the author did not write out: an operator whose
//! requirements do not hold, or an `achieve:` step, is reached by a bounded
//! search over the operators and the walks to known places.

use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap},
};

use super::model::{Change, Cond, Effect, FactId, Mind, Primitive, State, Step, MAX_DEPTH};

/// States the search may visit before it gives up.
pub const GOAP_BUDGET: usize = 2_000;
/// A walk costs this (operators declare their own).
const WALK_COST: u32 = 3;

/// One thing to do, and what it is expected to change.
#[derive(Debug, Clone, PartialEq)]
pub struct Planned {
    /// For the logs: the operator's name, or the primitive's.
    pub label: String,
    pub primitive: Primitive,
    pub effects: Vec<Effect>,
}

/// The primitives that carry out `task` from `state`. `None`: no method works.
pub fn plan(mind: &Mind, task: usize, state: &State) -> Option<Vec<Planned>> {
    let mut out = Vec::new();
    let mut s = state.clone();
    let p = Planner { mind, places: places(mind) };
    p.task(task, &mut s, &mut out, 0).then_some(out)
}

/// Every fact `at.<place>`, with its place.
fn places(mind: &Mind) -> Vec<(FactId, String)> {
    mind.facts.iter().enumerate().filter_map(|(i, f)| Some((i as FactId, f.strip_prefix("at.")?.to_string()))).collect()
}

/// What a walk to `place` changes: there, and nowhere else.
pub fn walk_effects(places: &[(FactId, String)], place: &str) -> Vec<Effect> {
    places.iter().map(|(f, p)| Effect { fact: *f, change: Change::Set(i32::from(p == place)) }).collect()
}

struct Planner<'a> {
    mind: &'a Mind,
    places: Vec<(FactId, String)>,
}

impl Planner<'_> {
    fn task(&self, t: usize, s: &mut State, out: &mut Vec<Planned>, depth: usize) -> bool {
        if depth > MAX_DEPTH || out.len() > MAX_DEPTH {
            return false;
        }
        for m in &self.mind.tasks[t].methods {
            if !m.when.iter().all(|c| c.holds(s)) {
                continue;
            }
            let (mut s2, mut out2) = (s.clone(), out.clone());
            if m.steps.iter().all(|step| self.step(step, &mut s2, &mut out2, depth + 1)) {
                *s = s2;
                *out = out2;
                return true;
            }
        }
        false
    }

    fn step(&self, step: &Step, s: &mut State, out: &mut Vec<Planned>, depth: usize) -> bool {
        match step {
            Step::Task(t) => self.task(*t, s, out, depth),
            Step::Operator(o) => {
                let op = &self.mind.operators[*o];
                // Whatever it needs and was not written: found by the search.
                if !op.requires.iter().all(|c| c.holds(s)) && !self.achieve(&op.requires, s, out) {
                    return false;
                }
                self.push(op.name.clone(), op.primitive.clone(), op.effects.clone(), s, out);
                true
            }
            Step::Primitive(p) => {
                let effects = match p {
                    Primitive::WalkTo(place) => walk_effects(&self.places, place),
                    _ => Vec::new(),
                };
                self.push(label(p), p.clone(), effects, s, out);
                true
            }
            Step::Achieve(conds) => self.achieve(conds, s, out),
        }
    }

    fn push(&self, label: String, primitive: Primitive, effects: Vec<Effect>, s: &mut State, out: &mut Vec<Planned>) {
        for e in &effects {
            e.apply(s);
        }
        out.push(Planned { label, primitive, effects });
    }

    /// The cheapest steps to make `conds` hold (bounded search).
    fn achieve(&self, conds: &[Cond], s: &mut State, out: &mut Vec<Planned>) -> bool {
        if conds.iter().all(|c| c.holds(s)) {
            return true;
        }
        let moves = self.moves();
        let mut best: HashMap<State, u32> = HashMap::from([(s.clone(), 0)]);
        let mut came: HashMap<State, (State, usize)> = HashMap::new();
        let mut open = BinaryHeap::from([(Reverse(0u32), 0u64, s.clone())]);
        let mut seen = 0usize;
        let mut order = 0u64;
        while let Some((Reverse(_), _, here)) = open.pop() {
            seen += 1;
            if seen > GOAP_BUDGET {
                return false;
            }
            if conds.iter().all(|c| c.holds(&here)) {
                let mut path = Vec::new();
                let mut cur = here.clone();
                while let Some((prev, m)) = came.get(&cur) {
                    path.push(*m);
                    cur = prev.clone();
                }
                path.reverse();
                for m in path {
                    let mv = &moves[m];
                    self.push(mv.label.clone(), mv.primitive.clone(), mv.effects.clone(), s, out);
                }
                return true;
            }
            let g = best[&here];
            for (i, mv) in moves.iter().enumerate() {
                if !mv.requires.iter().all(|c| c.holds(&here)) {
                    continue;
                }
                let mut next = here.clone();
                for e in &mv.effects {
                    e.apply(&mut next);
                }
                if next == here {
                    continue;
                }
                let c = g + mv.cost;
                if best.get(&next).is_none_or(|b| c < *b) {
                    best.insert(next.clone(), c);
                    came.insert(next.clone(), (here.clone(), i));
                    // Fewer conditions left to meet first, at equal cost.
                    let h = conds.iter().filter(|k| !k.holds(&next)).count() as u32;
                    order += 1;
                    open.push((Reverse(c + h), order, next));
                }
            }
        }
        false
    }

    /// What the search may use: the operators, and a walk to each known place.
    fn moves(&self) -> Vec<Move> {
        let ops = self.mind.operators.iter().map(|o| Move {
            label: o.name.clone(),
            primitive: o.primitive.clone(),
            requires: o.requires.clone(),
            effects: o.effects.clone(),
            cost: o.cost,
        });
        let walks = self.places.iter().map(|(_, p)| Move {
            label: format!("walk_to {p}"),
            primitive: Primitive::WalkTo(p.clone()),
            requires: Vec::new(),
            effects: walk_effects(&self.places, p),
            cost: WALK_COST,
        });
        ops.chain(walks).collect()
    }
}

struct Move {
    label: String,
    primitive: Primitive,
    requires: Vec<Cond>,
    effects: Vec<Effect>,
    cost: u32,
}

fn label(p: &Primitive) -> String {
    match p {
        Primitive::WalkTo(to) => format!("walk_to {to}"),
        Primitive::Wait(s) => format!("wait {s}s"),
        Primitive::Stroll(r) => format!("stroll {r}m"),
        Primitive::Meet(w) => format!("meet {w}"),
        Primitive::Chat(s) => format!("chat {s}s"),
        Primitive::Action(a) => format!("action {a}"),
        Primitive::Routine(list, s) => format!("routine {} for {s}s", list.join("+")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mind::model::tests::VILLAGE;

    fn labels(p: &[Planned]) -> Vec<&str> {
        p.iter().map(|x| x.label.as_str()).collect()
    }

    #[test]
    fn the_first_method_that_fits_is_used() {
        let m = Mind::parse(VILLAGE).unwrap();
        let t = m.goals[m.goal("manger").unwrap()].task;
        let mut s = m.blank();
        assert_eq!(labels(&plan(&m, t, &s).unwrap()), ["walk_to cantine", "manger_sur_place"]);
        s.set(m.fact("at.cantine").unwrap(), 1);
        assert_eq!(labels(&plan(&m, t, &s).unwrap()), ["manger_sur_place"]);
    }

    #[test]
    fn what_an_operator_needs_and_nobody_wrote_is_found() {
        // The meal written without its walk: the search adds it.
        let text = VILLAGE.replace("    - do: [{ walk_to: cantine }, manger_sur_place]\n", "");
        let text =
            text.replace("    - when: [at.cantine]\n      do: [manger_sur_place]", "    - do: [manger_sur_place]");
        let m = Mind::parse(&text).unwrap();
        let t = m.goals[m.goal("manger").unwrap()].task;
        let p = plan(&m, t, &m.blank()).unwrap();
        assert_eq!(labels(&p), ["walk_to cantine", "manger_sur_place"]);
        let faim = m.fact("need.faim").unwrap();
        assert_eq!(p[1].effects[0].fact, faim);
    }

    #[test]
    fn achieve_chains_operators_towards_a_condition() {
        let extra = r#"
  prendre_caisse:
    primitive: { action: depot_store_reception_to_temp_area }
    requires: [at.depot]
    effects: { has.caisse: true }
  ranger_caisse:
    primitive: { action: depot_store_item }
    requires: [has.caisse, at.depot]
    effects: { has.caisse: false, has.range: true }
"#;
        let text = format!("{}{extra}", VILLAGE.trim_end()).replace(
            "  flaner:\n    - do: [{ stroll: 15 }, { wait: 20 }]",
            "  flaner:\n    - do: [{ achieve: [has.range] }]",
        );
        let m = Mind::parse(&text).unwrap();
        let t = m.goals[m.goal("flaner").unwrap()].task;
        let p = plan(&m, t, &m.blank()).unwrap();
        assert_eq!(labels(&p), ["walk_to depot", "prendre_caisse", "ranger_caisse"]);
        assert!(m.actions().contains("depot_store_item"));
    }

    #[test]
    fn an_impossible_task_has_no_plan() {
        let extra = r#"
  voler:
    primitive: { wait: 1 }
    requires: [has.ailes]
    effects: { at.ciel: true }
"#;
        let text = format!("{}{extra}", VILLAGE.trim_end()).replace(
            "  flaner:\n    - do: [{ stroll: 15 }, { wait: 20 }]",
            "  flaner:\n    - do: [{ achieve: [has.ailes] }]",
        );
        let m = Mind::parse(&text).unwrap();
        let t = m.goals[m.goal("flaner").unwrap()].task;
        assert!(plan(&m, t, &m.blank()).is_none());
    }

    /// Property: for every goal and any start among the facts' corners, a plan
    /// found, replayed on the state, meets every requirement on the way.
    #[test]
    fn every_plan_replays() {
        let m = Mind::parse(VILLAGE).unwrap();
        for bits in 0..(1u32 << m.facts.len().min(8)) {
            let mut s = m.blank();
            for i in 0..m.facts.len().min(8) {
                s.set(i as FactId, if bits & (1 << i) != 0 { 1 } else { 0 });
            }
            for g in &m.goals {
                let Some(p) = plan(&m, g.task, &s) else { continue };
                let mut r = s.clone();
                for step in &p {
                    if let Some(op) = m.operators.iter().find(|o| o.name == step.label) {
                        assert!(op.requires.iter().all(|c| c.holds(&r)), "{} from {bits:b}", op.name);
                    }
                    for e in &step.effects {
                        e.apply(&mut r);
                    }
                }
            }
        }
    }
}
