#![allow(dead_code)] // Pure rules, wired to the tick with the notables tables (next step).
//! Succession of a notable's wealth (rules validated 2026-12-10): one parent is enough to be a notable, the
//! estate is split equally among the living heirs, the share of a dead heir is redistributed, an estate with
//! no heir goes to the commune. A post is **not** inherited (see `posts`).

use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NotableId(pub u128);

#[derive(Debug, Clone)]
pub struct Notable {
    pub id: NotableId,
    pub alive: bool,
    pub parents: [Option<NotableId>; 2],
    pub wealth: i64,
}

/// Where an estate goes. Amounts always add up to the estate: money is moved, never created or lost.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Estate {
    pub to_heirs: Vec<(NotableId, i64)>,
    /// Treasury of the commune (no heir, or the commune's setting share).
    pub to_commune: i64,
    /// Back to the anonymous share of the village fund (heirs that are not notables: the non-notable children).
    pub to_anonymous: i64,
}

/// Living children of `dead` among notables. `anonymous_children` are children who are not notables: their
/// share stays in the village fund (anonymous share) rather than leaving the village.
pub fn distribute(dead: &Notable, all: &[Notable], anonymous_children: i64, heirs_share: f64, commune_share: f64) -> Estate {
    let mut estate = Estate::default();
    let wealth = dead.wealth.max(0);
    let commune = ((wealth as f64) * commune_share.clamp(0.0, 1.0)).round() as i64;
    let heirs_total = wealth - commune.min(wealth);
    let heirs_total = ((heirs_total as f64) * heirs_share.clamp(0.0, 1.0)).round() as i64;
    estate.to_commune = wealth - heirs_total; // what the heirs do not take, whatever the rounding
    let mut heirs: Vec<NotableId> = all.iter().filter(|n| n.alive && n.parents.contains(&Some(dead.id))).map(|n| n.id).collect();
    heirs.sort();
    let parts = heirs.len() as i64 + anonymous_children.max(0);
    if parts == 0 {
        estate.to_commune += heirs_total;
        return estate;
    }
    let each = heirs_total / parts;
    let mut left = heirs_total - each * parts;
    for h in heirs {
        // The remainder goes one unit at a time to the first heirs: deterministic, nothing lost.
        let extra = i64::from(left > 0);
        left -= extra;
        estate.to_heirs.push((h, each + extra));
    }
    estate.to_anonymous = each * anonymous_children.max(0) + left;
    estate
}

/// Applies an estate to the wealth map and returns what left the village (to the commune).
pub fn apply(wealth: &mut HashMap<NotableId, i64>, anonymous: &mut i64, dead: NotableId, estate: &Estate) -> i64 {
    wealth.remove(&dead);
    for (id, amount) in &estate.to_heirs {
        *wealth.entry(*id).or_insert(0) += amount;
    }
    *anonymous += estate.to_anonymous;
    estate.to_commune
}

/// Whether a newborn is a notable: a parent that is one passes the status with `inherit_probability`.
pub fn newborn_is_notable(parents_notable: usize, inherit_probability: f64, draw: f64) -> bool {
    parents_notable > 0 && draw < inherit_probability.clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(id: u128, alive: bool, parent: Option<u128>, wealth: i64) -> Notable {
        Notable { id: NotableId(id), alive, parents: [parent.map(NotableId), None], wealth }
    }

    fn total(e: &Estate) -> i64 {
        e.to_heirs.iter().map(|h| h.1).sum::<i64>() + e.to_commune + e.to_anonymous
    }

    #[test]
    fn equal_split_among_living_children_and_nothing_lost() {
        let all = vec![n(1, false, None, 100), n(2, true, Some(1), 0), n(3, true, Some(1), 0), n(4, true, Some(1), 0)];
        let e = distribute(&all[0], &all, 0, 1.0, 0.0);
        assert_eq!(total(&e), 100);
        assert_eq!(e.to_heirs.iter().map(|h| h.1).collect::<Vec<_>>(), vec![34, 33, 33]);
        assert_eq!(e.to_commune, 0);
    }

    #[test]
    fn a_dead_child_takes_nothing_so_its_share_goes_to_the_others() {
        let all = vec![n(1, false, None, 90), n(2, true, Some(1), 0), n(3, false, Some(1), 0)];
        let e = distribute(&all[0], &all, 0, 1.0, 0.0);
        assert_eq!(e.to_heirs, vec![(NotableId(2), 90)]);
    }

    #[test]
    fn no_heir_goes_to_the_commune() {
        let all = vec![n(1, false, None, 77)];
        let e = distribute(&all[0], &all, 0, 1.0, 0.0);
        assert_eq!((e.to_commune, e.to_heirs.len(), total(&e)), (77, 0, 77));
    }

    #[test]
    fn non_notable_children_keep_their_share_in_the_village() {
        let all = vec![n(1, false, None, 100), n(2, true, Some(1), 0)];
        let e = distribute(&all[0], &all, 3, 1.0, 0.0);
        assert_eq!(total(&e), 100);
        assert_eq!(e.to_heirs[0].1, 25);
        assert_eq!(e.to_anonymous, 75);
    }

    #[test]
    fn the_commune_setting_takes_its_share_first() {
        let all = vec![n(1, false, None, 100), n(2, true, Some(1), 0)];
        let e = distribute(&all[0], &all, 0, 1.0, 0.25);
        assert_eq!((e.to_commune, e.to_heirs[0].1, total(&e)), (25, 75, 100));
        let e = distribute(&all[0], &all, 0, 0.5, 0.0);
        assert_eq!((e.to_commune, e.to_heirs[0].1, total(&e)), (50, 50, 100));
    }

    #[test]
    fn applying_moves_money_without_creating_any() {
        let all = vec![n(1, false, None, 100), n(2, true, Some(1), 10)];
        let mut w: HashMap<_, _> = all.iter().map(|x| (x.id, x.wealth)).collect();
        let mut anon = 5;
        let before: i64 = w.values().sum::<i64>() + anon;
        let e = distribute(&all[0], &all, 2, 1.0, 0.1);
        let commune = apply(&mut w, &mut anon, NotableId(1), &e);
        assert_eq!(w.values().sum::<i64>() + anon + commune, before);
    }

    #[test]
    fn status_is_inherited_by_setting() {
        assert!(newborn_is_notable(1, 1.0, 0.999));
        assert!(!newborn_is_notable(0, 1.0, 0.0));
        assert!(!newborn_is_notable(2, 0.0, 0.0));
        assert!(newborn_is_notable(1, 0.5, 0.4) && !newborn_is_notable(1, 0.5, 0.6));
    }
}
