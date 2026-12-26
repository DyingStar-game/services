//! One NPC's mind at work (`docs/NPC_CERVEAU.md` §1, étage 4): needs drifting,
//! the goal chosen, the plan unrolled one step at a time. Pure: the caller runs
//! the steps in game and says how they went.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::Arc,
    time::{Duration, Instant},
};

use super::{
    model::{Change, FactId, Mind, State},
    needs::Needs,
    plan::{plan, Planned},
    utility::{Inputs, Selector},
};

/// A goal that fails this many times in a row rests.
pub const MAX_FAILURES: u32 = 3;
pub const REST: Duration = Duration::from_secs(60);

/// What to do now.
#[derive(Debug, Clone, PartialEq)]
pub enum Next {
    /// Nothing to start (a step runs, or nothing to do).
    Wait,
    /// Start this step.
    Run(Planned),
    /// The goal changed: stop the step under way, then start this one (if any).
    Switch(Option<Planned>),
}

pub struct Agent {
    pub mind: Arc<Mind>,
    pub needs: Needs,
    /// Its personality (`trait.*`), drawn once.
    pub traits: std::collections::BTreeMap<String, f64>,
    selector: Selector,
    goal: Option<usize>,
    plan: VecDeque<Planned>,
    /// Facts its own steps set (`has.*`…), the senses saying nothing of them.
    known: HashMap<FactId, i32>,
    failures: u32,
    resting: HashMap<usize, Instant>,
}

impl Agent {
    pub fn new(mind: Arc<Mind>) -> Self {
        let needs = Needs::new(&mind);
        let traits = mind.draw_traits("", &Default::default());
        Self {
            mind,
            needs,
            traits,
            selector: Selector::default(),
            goal: None,
            plan: VecDeque::new(),
            known: HashMap::new(),
            failures: 0,
            resting: HashMap::new(),
        }
    }

    /// Its needs by name, to keep.
    pub fn snapshot(&self) -> HashMap<String, f64> {
        self.mind.needs.iter().zip(&self.needs.0).map(|(n, v)| (n.name.clone(), *v)).collect()
    }

    /// Needs kept from before; those the mind no longer has are let go.
    pub fn restore(&mut self, kept: &HashMap<String, f64>) {
        for (i, n) in self.mind.needs.iter().enumerate() {
            if let Some(v) = kept.get(&n.name).filter(|v| v.is_finite()) {
                self.needs.0[i] = v.clamp(0.0, super::model::NEED_MAX);
            }
        }
    }

    /// Its own personality: drawn from `seed` (its id), its definition's traits winning.
    pub fn with_traits(mut self, seed: &str, set: &std::collections::BTreeMap<String, f64>) -> Self {
        self.traits = self.mind.draw_traits(seed, set);
        self
    }

    pub fn goal(&self) -> Option<&str> {
        self.goal.map(|g| self.mind.goals[g].name.as_str())
    }

    /// Why it has the goal it has: what weighed on it, what came close.
    pub fn why(&self, senses: &Inputs) -> Option<super::utility::Why> {
        Some(super::utility::why(&self.mind, &self.inputs(senses), self.goal?))
    }

    /// Everything the mind decides on: the senses, its needs, its traits and
    /// what its own steps did.
    pub fn inputs(&self, senses: &Inputs) -> Inputs {
        let mut i = senses.clone();
        for (k, v) in &self.traits {
            i.entry(format!("trait.{k}")).or_insert(*v);
        }
        i.extend(self.needs.inputs(&self.mind));
        for (f, v) in &self.known {
            i.insert(self.mind.facts[*f as usize].clone(), f64::from(*v));
        }
        i
    }

    fn state(&self, inputs: &Inputs) -> State {
        let mut s = self.mind.blank();
        for (i, name) in self.mind.facts.iter().enumerate() {
            s.0[i] = inputs.get(name).map_or(0, |v| v.round() as i32);
        }
        s
    }

    /// `hours` of planetary time went by; `busy`: a step is under way.
    pub fn tick(&mut self, senses: &Inputs, hours: f64, busy: bool, now: Instant) -> Next {
        self.needs.drift(&self.mind, hours);
        self.resting.retain(|_, until| *until > now);
        let inputs = self.inputs(senses);
        let resting: HashSet<usize> = self.resting.keys().copied().collect();
        let chosen = self.selector.choose_among(&self.mind, &inputs, |g| !resting.contains(&g));
        if chosen != self.goal {
            self.goal = chosen;
            self.plan.clear();
            self.failures = 0;
            let first = self.next(&inputs, now);
            return if busy || first.is_some() { Next::Switch(first) } else { Next::Wait };
        }
        if busy {
            return Next::Wait;
        }
        self.next(&inputs, now).map_or(Next::Wait, Next::Run)
    }

    /// The next step of the plan, planning it if needed.
    fn next(&mut self, inputs: &Inputs, now: Instant) -> Option<Planned> {
        let g = self.goal?;
        if self.plan.is_empty() {
            match plan(&self.mind, self.mind.goals[g].task, &self.state(inputs)) {
                Some(p) if !p.is_empty() => self.plan = p.into(),
                _ => {
                    // No way to it from here: let it rest, choose another.
                    self.rest(g, now);
                    return None;
                }
            }
        }
        self.plan.pop_front()
    }

    /// Something else took the NPC over (a reflex): the plan is dropped, and it chooses afresh when it is back.
    pub fn interrupt(&mut self) {
        self.selector.release();
        self.goal = None;
        self.plan.clear();
    }

    /// How the step went. The goal it achieved, if it was its last step.
    pub fn done(&mut self, step: &Planned, ok: bool, now: Instant) -> Option<String> {
        if ok {
            self.failures = 0;
            self.needs.apply(&self.mind, &step.effects);
            for e in step.effects.iter().filter(|e| !self.mind.facts[e.fact as usize].starts_with("need.")) {
                // Places are the senses' to say.
                if self.mind.facts[e.fact as usize].starts_with("at.") {
                    continue;
                }
                if let Change::Set(v) = e.change {
                    self.known.insert(e.fact, v);
                }
            }
            if self.plan.is_empty() {
                // Achieved: choose afresh.
                let achieved = self.goal().map(str::to_string);
                self.selector.release();
                self.goal = None;
                return achieved;
            }
            return None;
        }
        self.plan.clear();
        self.failures += 1;
        if self.failures >= MAX_FAILURES {
            if let Some(g) = self.goal {
                self.rest(g, now);
            }
        }
        None
    }

    /// What the NPC feels, as its mind says it (`high` / `low` of its needs).
    pub fn feelings(&self) -> Vec<String> {
        self.mind
            .needs
            .iter()
            .zip(&self.needs.0)
            .filter_map(|(n, v)| match (*v >= 60.0, *v <= 30.0) {
                (true, _) => n.high.clone(),
                (_, true) => n.low.clone(),
                _ => None,
            })
            .collect()
    }

    #[cfg(test)]
    fn release_for_test(&mut self) {
        self.selector.release();
        self.goal = None;
        self.plan.clear();
    }

    fn rest(&mut self, g: usize, now: Instant) {
        self.resting.insert(g, now + REST);
        self.selector.release();
        self.goal = None;
        self.failures = 0;
        self.plan.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mind::{model::tests::VILLAGE, model::Primitive};

    fn senses(pairs: &[(&str, f64)]) -> Inputs {
        pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
    }

    #[test]
    fn hunger_grows_until_the_npc_goes_to_eat_then_strolls_again() {
        let m = Arc::new(Mind::parse(VILLAGE).unwrap());
        let mut a = Agent::new(Arc::clone(&m));
        let now = Instant::now();
        let away = senses(&[]);
        // Fed and alone: a stroll.
        let Next::Switch(Some(step)) = a.tick(&away, 0.0, false, now) else { panic!() };
        assert_eq!(step.primitive, Primitive::Stroll(15.0));
        a.done(&step, true, now);
        let Next::Run(step) = a.tick(&away, 0.0, false, now) else { panic!() };
        assert_eq!(step.primitive, Primitive::Wait(20));
        a.done(&step, true, now);
        // Ten hours later, starving: the canteen.
        let Next::Switch(Some(step)) = a.tick(&away, 10.0, false, now) else { panic!() };
        assert_eq!(a.goal(), Some("eat"));
        assert_eq!(step.primitive, Primitive::WalkTo("canteen".into()));
        a.done(&step, true, now);
        let there = senses(&[("at.canteen", 1.0)]);
        let Next::Run(step) = a.tick(&there, 0.0, false, now) else { panic!() };
        assert_eq!(step.label, "eat_on_site");
        assert_eq!(a.done(&step, true, now).as_deref(), Some("eat"), "the meal is over");
        assert!(a.inputs(&there)["need.hunger"] < 20.0, "fed");
        assert!(matches!(a.tick(&there, 0.0, false, now), Next::Switch(_)));
        assert_eq!(a.goal(), Some("wander"));
    }

    #[test]
    fn a_goal_that_keeps_failing_rests_and_another_is_chosen() {
        let m = Arc::new(Mind::parse(VILLAGE).unwrap());
        let mut a = Agent::new(Arc::clone(&m));
        let now = Instant::now();
        a.needs.0[m.needs.iter().position(|n| n.name == "hunger").unwrap()] = 100.0;
        let mut seen = Vec::new();
        for _ in 0..MAX_FAILURES {
            let step = match a.tick(&senses(&[]), 0.0, false, now) {
                Next::Run(s) | Next::Switch(Some(s)) => s,
                other => panic!("{other:?}"),
            };
            seen.push(a.goal().unwrap().to_string());
            a.done(&step, false, now);
        }
        assert!(seen.iter().all(|g| g == "eat"));
        a.tick(&senses(&[]), 0.0, false, now);
        assert_eq!(a.goal(), Some("wander"), "the meal rests");
        a.tick(&senses(&[]), 0.0, false, now + REST + Duration::from_secs(1));
        assert_eq!(a.goal(), Some("eat"), "and comes back");
    }

    #[test]
    fn needs_kept_come_back() {
        let m = Arc::new(Mind::parse(VILLAGE).unwrap());
        let mut a = Agent::new(Arc::clone(&m));
        a.needs.0[0] = 88.0;
        let kept = a.snapshot();
        let mut b = Agent::new(Arc::clone(&m));
        b.restore(&HashMap::from([("ancien".to_string(), 3.0)]));
        assert_eq!(b.needs, Agent::new(Arc::clone(&m)).needs, "unknown needs are let go");
        b.restore(&kept);
        assert_eq!(b.needs, a.needs);
    }

    #[test]
    fn a_promise_waits_for_hunger_then_is_kept() {
        let m = Arc::new(Mind::load("src/mind/testdata/hungry_villager.yaml").unwrap());
        let mut a = Agent::new(Arc::clone(&m));
        let now = Instant::now();
        let faim = m.needs.iter().position(|n| n.name == "hunger").unwrap();
        a.needs.0[faim] = 98.0;
        let promised = senses(&[("want.join", crate::mind::promise::STRENGTH)]);
        a.tick(&promised, 0.0, false, now);
        assert_eq!(a.goal(), Some("eat"), "starving: the meal first");
        assert!(a.feelings().contains(&"tu as faim".to_string()));
        a.needs.0[faim] = 10.0;
        a.release_for_test();
        a.tick(&promised, 0.0, false, now);
        assert_eq!(a.goal(), Some("join"), "fed: the promise");
    }

    #[test]
    fn invited_it_stops_to_answer_unless_it_is_starving() {
        let m = Arc::new(Mind::load("src/mind/testdata/hungry_villager.yaml").unwrap());
        let mut a = Agent::new(Arc::clone(&m));
        let now = Instant::now();
        let Next::Switch(Some(_)) = a.tick(&senses(&[]), 0.0, false, now) else { panic!() };
        assert_eq!(a.goal(), Some("wander"));
        let next = a.tick(&senses(&[("invited", 1.0)]), 0.0, true, now);
        assert_eq!(a.goal(), Some("answer"), "urgent: the stroll is cut");
        assert!(
            matches!(next, Next::Switch(Some(Planned { primitive: Primitive::Meet(ref w), .. })) if w == "inviter")
        );
        let mut b = Agent::new(Arc::clone(&m));
        b.needs.0[m.needs.iter().position(|n| n.name == "hunger").unwrap()] = 100.0;
        b.tick(&senses(&[("invited", 1.0)]), 0.0, false, now);
        assert_eq!(b.goal(), Some("eat"), "starving: the meal first");
    }

    #[test]
    fn a_goal_change_stops_the_step_under_way() {
        let m = Arc::new(Mind::parse(VILLAGE).unwrap());
        let mut a = Agent::new(Arc::clone(&m));
        let now = Instant::now();
        let Next::Switch(Some(_)) = a.tick(&senses(&[]), 0.0, false, now) else { panic!() };
        // Busy strolling when a friend shows up and loneliness bites.
        a.needs.0[m.needs.iter().position(|n| n.name == "social").unwrap()] = 0.0;
        let next = a.tick(&senses(&[("nearby.npc", 1.0)]), 0.0, true, now);
        assert!(matches!(next, Next::Switch(Some(Planned { primitive: Primitive::Meet(_), .. }))), "{next:?}");
    }
}
