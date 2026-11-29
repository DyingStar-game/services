//! Which goal now (`docs/NPC_CERVEAU.md` §1, étage 2): every goal is scored from
//! the NPC's inputs, the best one wins, and the one under way keeps the hand
//! unless another clearly beats it.

use std::collections::HashMap;

use super::model::{Curve, Goal, Mind, NEED_MAX};

/// What the senses say, by input name (`need.faim`, `nearby.npc`…). Absent = 0.
pub type Inputs = HashMap<String, f64>;

/// Another goal takes over only if it beats the current one by this much.
pub const MARGIN: f64 = 0.15;

/// The natural scale of an input, for the curves written without one.
fn scale(input: &str) -> f64 {
    if input.starts_with("need.") {
        NEED_MAX
    } else {
        1.0
    }
}

pub fn curve(c: Curve, x: f64, input: &str) -> f64 {
    let lin = |from: f64, to: f64| ((x - from) / (to - from)).clamp(0.0, 1.0);
    let y = match c {
        Curve::Bool => f64::from(u8::from(x > 0.0)),
        Curve::Not => f64::from(u8::from(x <= 0.0)),
        Curve::Linear(s) => s.map_or_else(|| lin(0.0, scale(input)), |s| lin(s.from, s.to)),
        Curve::Inverse(s) => 1.0 - s.map_or_else(|| lin(0.0, scale(input)), |s| lin(s.from, s.to)),
        Curve::Logistic { mid, steep } => 1.0 / (1.0 + (-steep * (x - mid)).exp()),
        Curve::Threshold(t) => f64::from(u8::from(x >= t)),
    };
    if y.is_finite() {
        y.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// A goal's score: the product of its considerations, made up for their number
/// (a goal is not punished for being finely described), times its weight; at
/// least the urge for it (`want.<goal>`: a promise, a rule).
pub fn score(goal: &Goal, inputs: &Inputs) -> f64 {
    let base = considered(goal, inputs);
    let want = inputs.get(&format!("want.{}", goal.name)).copied().unwrap_or(0.0).clamp(0.0, 1.0);
    base.max(want)
}

fn considered(goal: &Goal, inputs: &Inputs) -> f64 {
    let n = goal.consider.len();
    let mut s = 1.0;
    for k in &goal.consider {
        let x = inputs.get(&k.input).copied().unwrap_or(0.0);
        s *= curve(k.curve, x, &k.input);
        if s == 0.0 {
            return 0.0;
        }
    }
    if n > 1 {
        let make_up = (1.0 - s) * (1.0 - 1.0 / n as f64);
        s += make_up * s;
    }
    s * goal.weight
}

/// The goal kept from one choice to the next.
#[derive(Debug, Default, Clone)]
pub struct Selector {
    pub current: Option<usize>,
}

impl Selector {
    /// Score every goal and keep or change the current one. `None`: every goal
    /// scores 0.
    pub fn choose(&mut self, mind: &Mind, inputs: &Inputs) -> Option<usize> {
        self.choose_among(mind, inputs, |_| true)
    }

    /// As [`Self::choose`], among the goals `open` lets through (a resting one
    /// is left out, the current one too if it is).
    pub fn choose_among(&mut self, mind: &Mind, inputs: &Inputs, open: impl Fn(usize) -> bool) -> Option<usize> {
        let scores: Vec<f64> =
            mind.goals.iter().enumerate().map(|(i, g)| if open(i) { score(g, inputs) } else { 0.0 }).collect();
        let Some(best) =
            (0..scores.len()).filter(|i| scores[*i] > 0.0).max_by(|a, b| scores[*a].total_cmp(&scores[*b]))
        else {
            self.current = None;
            return None;
        };
        let keep = match self.current {
            Some(c) if c == best => true,
            Some(c) => {
                let cur = scores[c];
                // An urgent goal takes over at once; any other must clearly beat it.
                cur > 0.0 && !mind.goals[best].urgent && scores[best] <= cur * (1.0 + MARGIN)
            }
            None => false,
        };
        if !keep {
            self.current = Some(best);
        }
        self.current
    }

    /// The current goal is over (done or failed): choose again freely.
    pub fn release(&mut self) {
        self.current = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mind::model::{tests::VILLAGE, Mind, Span};

    fn inputs(pairs: &[(&str, f64)]) -> Inputs {
        pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
    }

    #[test]
    fn curves_shape_their_input_into_zero_to_one() {
        assert_eq!(curve(Curve::Bool, 2.0, "nearby.npc"), 1.0);
        assert_eq!(curve(Curve::Not, 2.0, "nearby.npc"), 0.0);
        assert_eq!(curve(Curve::Linear(None), 50.0, "need.faim"), 0.5, "a need's own scale");
        assert_eq!(curve(Curve::Linear(None), 0.6, "trait.sociable"), 0.6);
        assert_eq!(curve(Curve::Inverse(Some(Span { from: 0.0, to: 100.0 })), 25.0, "need.social"), 0.75);
        assert!((curve(Curve::Logistic { mid: 60.0, steep: 0.15 }, 60.0, "need.faim") - 0.5).abs() < 1e-9);
        assert!(curve(Curve::Logistic { mid: 60.0, steep: 0.15 }, 95.0, "need.faim") > 0.99);
        assert_eq!(curve(Curve::Threshold(60.0), 59.0, "need.faim"), 0.0);
    }

    #[test]
    fn the_most_pressing_goal_wins_and_keeps_the_hand_until_clearly_beaten() {
        let m = Mind::parse(VILLAGE).unwrap();
        let (manger, bavarder, flaner) =
            (m.goal("manger").unwrap(), m.goal("bavarder").unwrap(), m.goal("flaner").unwrap());
        let mut sel = Selector::default();
        // Not hungry, nobody around: a stroll.
        assert_eq!(
            sel.choose(&m, &inputs(&[("need.faim", 20.0), ("need.social", 60.0), ("trait.sociable", 0.6)])),
            Some(flaner)
        );
        // Lonely with someone near: a chat.
        let lonely = [("need.faim", 20.0), ("need.social", 10.0), ("nearby.npc", 1.0), ("trait.sociable", 0.6)];
        assert_eq!(sel.choose(&m, &inputs(&lonely)), Some(bavarder));
        // Getting hungry, but not clearly more pressing than the chat under way.
        let s_chat = score(&m.goals[bavarder], &inputs(&lonely));
        let mut close = lonely.to_vec();
        close[0].1 = 60.0 + (s_chat * 1.05 / (1.0 - s_chat * 1.05)).ln() / 0.15;
        assert_eq!(sel.choose(&m, &inputs(&close)), Some(bavarder), "hysteresis");
        // Starving: the meal.
        close[0].1 = 95.0;
        assert_eq!(sel.choose(&m, &inputs(&close)), Some(manger));
        sel.release();
        assert_eq!(sel.current, None);
    }

    #[test]
    fn many_considerations_are_not_a_handicap() {
        let m = Mind::parse(VILLAGE).unwrap();
        let g = &m.goals[m.goal("bavarder").unwrap()];
        let all_half = inputs(&[("need.social", 50.0), ("nearby.npc", 1.0), ("trait.sociable", 0.5)]);
        let raw = 0.5 * 1.0 * 0.5;
        assert!(score(g, &all_half) > raw, "made up for the number of considerations");
        assert!(score(g, &all_half) <= 1.0);
    }
}
