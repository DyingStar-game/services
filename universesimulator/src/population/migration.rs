//! Migrations between linked villages (the graph of `travel_routes`). Pure: it only says how many adults
//! leave which village for which neighbour.

use super::rng::Rng;
use super::Settings;

#[derive(Debug, Clone, Copy)]
pub struct Place {
    pub id: u128,
    pub adults: i64,
    /// 1.0 = neutral; higher attracts.
    pub prosperity: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct Link {
    pub from: usize,
    pub to: usize,
    pub distance_m: f64,
}

/// (from index, to index, people). Links are directional: pass both ways for a bidirectional route.
pub fn plan(places: &[Place], links: &[Link], s: &Settings, years: f64, seed: i64, step: u64) -> Vec<(usize, usize, i64)> {
    let rate = s.get("migration_rate");
    if rate <= 0.0 {
        return Vec::new();
    }
    let attract = s.get("migration_prosperity_weight");
    let max_d = s.get("migration_max_distance_m");
    let mut moves = Vec::new();
    for (i, p) in places.iter().enumerate() {
        let out: Vec<_> = links.iter().filter(|l| l.from == i && (max_d <= 0.0 || l.distance_m <= max_d)).collect();
        if out.is_empty() || p.adults <= 0 {
            continue;
        }
        let mut rng = Rng::for_step(seed, p.id, step);
        let leaving = rng.binomial(p.adults, 1.0 - (-rate * years).exp());
        let weights: Vec<f64> = out.iter().map(|l| (1.0 + attract * (places[l.to].prosperity - p.prosperity)).max(0.0)).collect();
        let total: f64 = weights.iter().sum();
        for _ in 0..leaving {
            if total <= 0.0 {
                break;
            }
            let mut pick = rng.unit() * total;
            let target = out.iter().zip(&weights).find(|(_, w)| {
                pick -= **w;
                pick < 0.0
            });
            if let Some((l, _)) = target {
                match moves.iter_mut().find(|(f, t, _)| *f == i && *t == l.to) {
                    Some(m) => m.2 += 1,
                    None => moves.push((i, l.to, 1)),
                }
            }
        }
    }
    moves
}

#[cfg(test)]
mod tests {
    use super::*;

    fn places() -> Vec<Place> {
        vec![Place { id: 1, adults: 5000, prosperity: 1.0 }, Place { id: 2, adults: 5000, prosperity: 3.0 }, Place { id: 3, adults: 0, prosperity: 1.0 }]
    }

    fn links() -> Vec<Link> {
        vec![Link { from: 0, to: 1, distance_m: 100.0 }, Link { from: 0, to: 2, distance_m: 100.0 }, Link { from: 1, to: 0, distance_m: 100.0 }]
    }

    fn settings(extra: &[(&str, f64)]) -> Settings {
        Settings::layered(&[&extra.iter().map(|(k, v)| (k.to_string(), *v)).collect()])
    }

    #[test]
    fn off_by_default() {
        assert!(plan(&places(), &links(), &Settings::default(), 1.0, 1, 0).is_empty());
    }

    #[test]
    fn people_are_conserved_and_follow_prosperity() {
        let s = settings(&[("migration_rate", 0.5), ("migration_prosperity_weight", 1.0)]);
        let moves = plan(&places(), &links(), &s, 1.0, 1, 0);
        let from0: i64 = moves.iter().filter(|m| m.0 == 0).map(|m| m.2).sum();
        assert!(from0 > 1000 && from0 <= 5000);
        let to1 = moves.iter().find(|m| m.0 == 0 && m.1 == 1).map(|m| m.2).unwrap_or(0);
        let to2 = moves.iter().find(|m| m.0 == 0 && m.1 == 2).map(|m| m.2).unwrap_or(0);
        assert!(to1 > to2, "{to1} vs {to2}");
    }

    #[test]
    fn distance_cap_blocks_far_links() {
        let s = settings(&[("migration_rate", 0.5), ("migration_max_distance_m", 50.0)]);
        assert!(plan(&places(), &links(), &s, 1.0, 1, 0).is_empty());
    }

    #[test]
    fn same_seed_same_moves() {
        let s = settings(&[("migration_rate", 0.2)]);
        assert_eq!(plan(&places(), &links(), &s, 1.0, 4, 2), plan(&places(), &links(), &s, 1.0, 4, 2));
    }
}
