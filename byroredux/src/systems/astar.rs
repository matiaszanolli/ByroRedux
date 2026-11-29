//! A* for navigation graphs with Euclidean edge costs.

use byroredux_core::math::Vec3;
use rustc_hash::FxHashMap;
use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::hash::Hash;

struct Scored<N> {
    estimate: f32,
    cost: f32,
    node: N,
}

impl<N: Ord> PartialEq for Scored<N> {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl<N: Ord> Eq for Scored<N> {}
impl<N: Ord> PartialOrd for Scored<N> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl<N: Ord> Ord for Scored<N> {
    fn cmp(&self, other: &Self) -> Ordering {
        // Pop the lowest estimate first. Prefer the larger node ID on ties,
        // matching the navmesh corridor ordering.
        other.estimate.total_cmp(&self.estimate).then_with(|| self.node.cmp(&other.node))
    }
}

/// Find a route including both endpoints. Straight-line distance is a lower
/// bound on the remaining cost. Omit neighbours whose position is unavailable.
pub(super) fn astar<N: Copy + Ord + Hash>(
    start: N,
    goal: N,
    position: impl Fn(N) -> Option<Vec3>,
    mut neighbours: impl FnMut(N, &mut Vec<N>),
) -> Option<Vec<N>> {
    if start == goal {
        return Some(vec![start]);
    }
    let goal_at = position(goal)?;
    let mut best = FxHashMap::default();
    best.insert(start, (0.0, None));
    let mut open = BinaryHeap::from([Scored {
        estimate: position(start)?.distance(goal_at),
        cost: 0.0,
        node: start,
    }]);
    let mut next_nodes = Vec::new();

    while let Some(Scored { cost, node, .. }) = open.pop() {
        if cost > best[&node].0 {
            continue;
        }
        if node == goal {
            let mut route = vec![goal];
            let mut cursor = goal;
            while let Some(previous) = best[&cursor].1 {
                route.push(previous);
                cursor = previous;
            }
            route.reverse();
            return Some(route);
        }

        let here = position(node)?;
        next_nodes.clear();
        neighbours(node, &mut next_nodes);
        for &next in &next_nodes {
            let Some(next_at) = position(next) else { continue };
            let next_cost = cost + here.distance(next_at);
            if next_cost < best.get(&next).map_or(f32::INFINITY, |&(cost, _)| cost) {
                best.insert(next, (next_cost, Some(node)));
                open.push(Scored {
                    estimate: next_cost + next_at.distance(goal_at),
                    cost: next_cost,
                    node: next,
                });
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equally_short_routes_break_ties_by_node_id() {
        let points = [Vec3::ZERO, Vec3::new(1.0, 0.0, -1.0), Vec3::new(1.0, 0.0, 1.0), Vec3::X * 2.0];
        for order in [[1, 2], [2, 1]] {
            let route = astar(0, 3, |node| points.get(node).copied(), |node, out| match node {
                0 => out.extend(order),
                1 | 2 => out.push(3),
                _ => {}
            });
            assert_eq!(route, Some(vec![0, 2, 3]));
        }
    }
}
