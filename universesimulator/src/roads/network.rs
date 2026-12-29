//! The shortest way by road between places. The game publishes roads in pieces, cut at the edges
//! of its tiles, without saying which ones meet: they do where they come close. They stop at the
//! outskirts of the villages, whose streets join them: a village is a crossroads.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

use uuid::Uuid;

use super::{metres, Direction};

/// A long stretch gets a point at least this often, for others to meet it halfway.
const STEP_M: f64 = 150.0;
/// Roads this close meet.
const MEET_M: f64 = 100.0;
/// A village reaches the roads this far from its middle.
const OUTSKIRTS_M: f64 = 1600.0;
/// Metres off the road count for more: one takes the road as soon as one can.
const OFF_ROAD: f64 = 3.0;
/// Longer than this many times the straight line, no one would call it the road between them.
const MOST_DETOUR: f64 = 3.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Way {
    pub metres: f64,
    pub line: Vec<Direction>,
}

struct Network {
    radius: f64,
    points: Vec<Direction>,
    /// A point that bends the line, not one added along a stretch.
    bends: Vec<bool>,
    next: Vec<Vec<(usize, f64)>>,
}

/// The way from the first to the second village of each pair a road joins.
pub fn ways(roads: &[Vec<Direction>], places: &HashMap<Uuid, Direction>, pairs: &[(Uuid, Uuid)], radius: f64) -> HashMap<(Uuid, Uuid), Way> {
    let mut net = Network { radius, points: Vec::new(), bends: Vec::new(), next: Vec::new() };
    for road in roads {
        net.lay(road);
    }
    let cells = Cells::new(&net.points, OUTSKIRTS_M / radius);
    for i in 0..net.points.len() {
        for j in cells.around(net.points[i]) {
            let gap = net.gap(i, j);
            if j > i && gap <= MEET_M {
                net.join(i, j, gap);
            }
        }
    }
    let mut crossroads: HashMap<Uuid, usize> = HashMap::new();
    for (id, place) in places {
        let middle = net.add(*place, true);
        for j in cells.around(*place) {
            let gap = net.gap(middle, j);
            if gap <= OUTSKIRTS_M {
                net.join(middle, j, gap * OFF_ROAD);
            }
        }
        crossroads.insert(*id, middle);
    }
    pairs
        .iter()
        .filter_map(|(from, to)| Some(((*from, *to), net.way(*crossroads.get(from)?, *crossroads.get(to)?)?)))
        .collect()
}

impl Network {
    fn gap(&self, a: usize, b: usize) -> f64 {
        metres(self.points[a], self.points[b], self.radius)
    }

    fn add(&mut self, point: Direction, bend: bool) -> usize {
        self.points.push(point);
        self.bends.push(bend);
        self.next.push(Vec::new());
        self.points.len() - 1
    }

    fn join(&mut self, a: usize, b: usize, cost: f64) {
        self.next[a].push((b, cost));
        self.next[b].push((a, cost));
    }

    fn lay(&mut self, road: &[Direction]) {
        let Some(first) = road.first() else { return };
        let mut last = self.add(*first, true);
        for point in &road[1..] {
            let before = self.points[last];
            let steps = (metres(before, *point, self.radius) / STEP_M).ceil().max(1.0) as usize;
            for s in 1..=steps {
                let t = s as f64 / steps as f64;
                let i = self.add(std::array::from_fn(|k| before[k] + (point[k] - before[k]) * t), s == steps);
                self.join(last, i, self.gap(last, i));
                last = i;
            }
        }
    }

    fn way(&self, start: usize, end: usize) -> Option<Way> {
        if start == end {
            return None;
        }
        let most = self.gap(start, end) * MOST_DETOUR;
        let path = self.shortest(start, end, most + 2.0 * OUTSKIRTS_M * OFF_ROAD)?;
        let length: f64 = path.windows(2).map(|p| self.gap(p[0], p[1])).sum();
        if length > most {
            return None;
        }
        // Along a stretch the points added every so often say nothing.
        let along = |i: usize| i > 0 && i + 1 < path.len() && path[i].abs_diff(path[i - 1]) == 1 && path[i].abs_diff(path[i + 1]) == 1;
        let line = (0..path.len()).filter(|i| self.bends[path[*i]] || !along(*i)).map(|i| self.points[path[i]]).collect();
        Some(Way { metres: length, line })
    }

    /// A*: the straight line left to go is never more than the road.
    fn shortest(&self, start: usize, end: usize, most: f64) -> Option<Vec<usize>> {
        let mut best: HashMap<usize, (f64, usize)> = HashMap::from([(start, (0.0, start))]);
        let mut open = BinaryHeap::from([Step { whole: 0.0, cost: 0.0, at: start }]);
        while let Some(Step { cost, at, .. }) = open.pop() {
            if at == end {
                let mut path = vec![end];
                while path[path.len() - 1] != start {
                    path.push(best[&path[path.len() - 1]].1);
                }
                path.reverse();
                return Some(path);
            }
            if cost > best[&at].0 {
                continue;
            }
            for (to, step) in &self.next[at] {
                let total = cost + step;
                let whole = total + self.gap(*to, end);
                if whole <= most && best.get(to).is_none_or(|(known, _)| total < *known) {
                    best.insert(*to, (total, at));
                    open.push(Step { whole, cost: total, at: *to });
                }
            }
        }
        None
    }
}

/// The lowest `whole` comes first out of the heap.
struct Step {
    whole: f64,
    cost: f64,
    at: usize,
}

impl Ord for Step {
    fn cmp(&self, other: &Self) -> Ordering {
        other.whole.total_cmp(&self.whole)
    }
}
impl PartialOrd for Step {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl PartialEq for Step {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for Step {}

/// Points by the cell they are in, to find those near a place.
struct Cells {
    reach: f64,
    held: HashMap<[i64; 3], Vec<usize>>,
}

impl Cells {
    fn new(points: &[Direction], reach: f64) -> Self {
        let mut held: HashMap<[i64; 3], Vec<usize>> = HashMap::new();
        for (i, p) in points.iter().enumerate() {
            held.entry(Self::cell(*p, reach)).or_default().push(i);
        }
        Self { reach, held }
    }

    fn cell(p: Direction, reach: f64) -> [i64; 3] {
        p.map(|n| (n / reach).floor() as i64)
    }

    /// All the points within reach of a place, and some more.
    fn around(&self, place: Direction) -> Vec<usize> {
        let [x, y, z] = Self::cell(place, self.reach);
        let mut found = Vec::new();
        for a in -1..=1 {
            for b in -1..=1 {
                for c in -1..=1 {
                    found.extend(self.held.get(&[x + a, y + b, z + c]).into_iter().flatten());
                }
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RADIUS: f64 = 6_000_000.0;
    const A: Uuid = Uuid::from_u128(1);
    const B: Uuid = Uuid::from_u128(2);
    const C: Uuid = Uuid::from_u128(3);
    const FAR: Uuid = Uuid::from_u128(4);

    /// Kilometres east and north of a place on the equator.
    fn km(east: f64, north: f64) -> Direction {
        super::super::direction((north * 1000.0 / RADIUS).to_degrees(), (east * 1000.0 / RADIUS).to_degrees())
    }

    fn found(roads: &[Vec<Direction>], pairs: &[(Uuid, Uuid)]) -> HashMap<(Uuid, Uuid), Way> {
        let places = HashMap::from([(A, km(0.0, 0.0)), (B, km(20.0, 0.0)), (C, km(40.0, 0.0)), (FAR, km(20.0, 60.0))]);
        ways(roads, &places, pairs, RADIUS)
    }

    #[test]
    fn it_follows_the_pieces_of_a_road_that_touch_and_keeps_its_bends_only() {
        // Cut in the middle by the edge of a tile, the second piece written the other way round.
        let roads = [vec![km(0.4, 0.0), km(10.0, 5.0)], vec![km(19.6, 0.0), km(10.0, 5.02)]];
        let ways = found(&roads, &[(A, B)]);
        let way = &ways[&(A, B)];
        assert!((21_500.0..22_500.0).contains(&way.metres), "{}", way.metres);
        assert_eq!(way.line.len(), 6);
        assert_eq!((way.line[0], way.line[5]), (km(0.0, 0.0), km(20.0, 0.0)));
    }

    #[test]
    fn a_village_joins_the_roads_that_stop_at_its_outskirts() {
        let roads = [vec![km(0.4, 0.0), km(19.0, 0.0)], vec![km(21.0, 0.0), km(39.5, 0.0)]];
        assert_eq!(found(&roads, &[(A, C), (A, B)]).len(), 2);
    }

    #[test]
    fn a_road_is_met_halfway_along_a_stretch() {
        let roads = [vec![km(0.4, 0.0), km(39.5, 0.0)], vec![km(20.0, 0.03), km(20.0, 59.5)]];
        assert_eq!(found(&roads, &[(A, FAR)]).len(), 1);
    }

    #[test]
    fn no_road_or_a_long_way_round_is_no_way() {
        let round = [vec![km(0.0, 0.4), km(0.0, 60.0), km(20.0, 60.0), km(20.0, 0.4)]];
        assert!(found(&round, &[(A, B), (A, C), (A, Uuid::from_u128(9))]).is_empty());
        assert!(found(&[], &[(A, B)]).is_empty());
    }
}
