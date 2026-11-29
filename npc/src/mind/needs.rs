//! Needs drift with planetary time and change by what the NPC does
//! (`docs/NPC_CERVEAU.md` §1, étage 1).

use super::model::{Change, Effect, Mind, NEED_MAX};

/// One NPC's needs, by the mind's order.
#[derive(Debug, Clone, PartialEq)]
pub struct Needs(pub Vec<f64>);

impl Needs {
    pub fn new(mind: &Mind) -> Self {
        Self(mind.needs.iter().map(|n| n.start).collect())
    }

    /// `hours` of planetary time went by.
    pub fn drift(&mut self, mind: &Mind, hours: f64) {
        if !(hours.is_finite() && hours > 0.0) {
            return;
        }
        for (v, n) in self.0.iter_mut().zip(&mind.needs) {
            *v = (*v + n.per_hour * hours).clamp(0.0, NEED_MAX);
        }
    }

    /// The needs a step changes, once it is done.
    pub fn apply(&mut self, mind: &Mind, effects: &[Effect]) {
        for e in effects {
            let Some(i) = mind.needs.iter().position(|n| n.fact == e.fact) else { continue };
            self.0[i] = match e.change {
                Change::Add(d) => self.0[i] + f64::from(d),
                Change::Set(v) => f64::from(v),
            }
            .clamp(0.0, NEED_MAX);
        }
    }

    /// As inputs: `need.<name>`.
    pub fn inputs<'a>(&'a self, mind: &'a Mind) -> impl Iterator<Item = (String, f64)> + 'a {
        mind.needs.iter().zip(&self.0).map(|(n, v)| (format!("need.{}", n.name), *v))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mind::model::tests::VILLAGE;

    #[test]
    fn needs_drift_within_bounds_and_are_met_by_what_is_done() {
        let m = Mind::parse(VILLAGE).unwrap();
        let mut n = Needs::new(&m);
        let get = |n: &Needs, name: &str| n.0[m.needs.iter().position(|x| x.name == name).unwrap()];
        n.drift(&m, 2.0);
        assert_eq!(get(&n, "hunger"), 40.0);
        assert_eq!(get(&n, "social"), 42.0);
        n.drift(&m, 100.0);
        assert_eq!((get(&n, "hunger"), get(&n, "social")), (100.0, 0.0));
        n.apply(&m, &m.operators[0].effects);
        assert_eq!(get(&n, "hunger"), 30.0);
        n.drift(&m, f64::NAN);
        assert_eq!(get(&n, "hunger"), 30.0);
        assert!(n.inputs(&m).any(|(k, v)| k == "need.hunger" && v == 30.0));
    }
}
