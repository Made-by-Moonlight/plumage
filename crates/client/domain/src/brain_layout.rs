use std::collections::BTreeMap;
use std::f32::consts::TAU;

use plumage_kernel::EntryName;

use crate::brain_graph::Graph;

const BASE_WIDTH: f32 = 600.0;
const BASE_HEIGHT: f32 = 560.0;
const ROOMY_FOR: f32 = 30.0;
const MARGIN: f32 = 14.0;
const PUSH: f32 = 420.0;
const REACH_SQUARED: f32 = 30_000.0;
const APPROXIMATION: f32 = 0.36;
const DEEPEST: usize = 24;
const LINK_REST: f32 = 60.0;
const LINK_PULL: f32 = 0.03;
const SHARED_REST: f32 = 90.0;
const SHARED_PULL: f32 = 0.01;
const CLUSTER_PULL: f32 = 0.02;
const CENTRE_PULL: f32 = 0.006;
const DRAG: f32 = 0.6;
const COOLING: f32 = 0.985;
const SETTLED_BELOW: f32 = 0.02;
const GOLDEN_ANGLE: f32 = 2.399_963;
const STEP_APART: f32 = 14.0;

#[derive(Debug, Clone, Copy)]
struct Cell {
    x: f32,
    y: f32,
    half: f32,
    mass: f32,
    sum_x: f32,
    sum_y: f32,
    held: Option<(usize, f32, f32)>,
    children: [Option<usize>; 4],
}

impl Cell {
    fn empty(x: f32, y: f32, half: f32) -> Self {
        Self {
            x,
            y,
            half,
            mass: 0.0,
            sum_x: 0.0,
            sum_y: 0.0,
            held: None,
            children: [None; 4],
        }
    }

    fn is_leaf(&self) -> bool {
        self.children.iter().all(Option::is_none)
    }

    fn quadrant(&self, x: f32, y: f32) -> usize {
        usize::from(x >= self.x) + 2 * usize::from(y >= self.y)
    }

    fn corner(&self, quadrant: usize) -> (f32, f32) {
        let quarter = self.half / 2.0;
        let dx = if quadrant % 2 == 1 { quarter } else { -quarter };
        let dy = if quadrant / 2 == 1 { quarter } else { -quarter };
        (self.x + dx, self.y + dy)
    }
}

struct Tree {
    cells: Vec<Cell>,
}

impl Tree {
    fn of(points: &[(f32, f32)], width: f32, height: f32) -> Self {
        let half = width.max(height) / 2.0;
        let mut tree = Self {
            cells: vec![Cell::empty(width / 2.0, height / 2.0, half)],
        };
        for (body, &(x, y)) in points.iter().enumerate() {
            tree.insert(0, body, x, y, 0);
        }
        tree
    }

    fn insert(&mut self, at: usize, body: usize, x: f32, y: f32, depth: usize) {
        let Some(mut cell) = self.cells.get(at).copied() else {
            return;
        };
        let was_empty = cell.mass == 0.0;
        cell.mass += 1.0;
        cell.sum_x += x;
        cell.sum_y += y;
        if was_empty {
            cell.held = Some((body, x, y));
            self.store(at, cell);
            return;
        }
        let pushed_down = if cell.is_leaf() && depth < DEEPEST {
            cell.held.take()
        } else {
            None
        };
        self.store(at, cell);
        if cell.is_leaf() && pushed_down.is_none() {
            return;
        }
        if let Some((held, held_x, held_y)) = pushed_down {
            self.descend(at, held, held_x, held_y, depth);
        }
        self.descend(at, body, x, y, depth);
    }

    fn descend(&mut self, at: usize, body: usize, x: f32, y: f32, depth: usize) {
        let Some(cell) = self.cells.get(at).copied() else {
            return;
        };
        let quadrant = cell.quadrant(x, y);
        let existing = cell.children.get(quadrant).copied().flatten();
        let child = existing.unwrap_or_else(|| {
            let (cx, cy) = cell.corner(quadrant);
            self.cells.push(Cell::empty(cx, cy, cell.half / 2.0));
            let made = self.cells.len() - 1;
            if let Some(parent) = self.cells.get_mut(at)
                && let Some(slot) = parent.children.get_mut(quadrant)
            {
                *slot = Some(made);
            }
            made
        });
        self.insert(child, body, x, y, depth + 1);
    }

    fn store(&mut self, at: usize, cell: Cell) {
        if let Some(slot) = self.cells.get_mut(at) {
            *slot = cell;
        }
    }

    fn push_on(&self, body: usize, x: f32, y: f32, strength: f32) -> (f32, f32) {
        let (mut fx, mut fy) = (0.0, 0.0);
        let mut open = vec![0];
        while let Some(at) = open.pop() {
            let Some(cell) = self.cells.get(at) else {
                continue;
            };
            if cell.mass == 0.0 || cell.held.is_some_and(|(held, ..)| held == body) {
                continue;
            }
            let dx = x - cell.sum_x / cell.mass;
            let dy = y - cell.sum_y / cell.mass;
            let squared = dx.mul_add(dx, dy * dy) + 0.01;
            let size = cell.half * 2.0;
            if cell.is_leaf() || size * size < APPROXIMATION * squared {
                if squared <= REACH_SQUARED {
                    let force = PUSH * strength * cell.mass / squared;
                    fx += dx * force;
                    fy += dy * force;
                }
            } else {
                open.extend(cell.children.iter().flatten());
            }
        }
        (fx, fy)
    }
}

#[derive(Debug, Clone, Copy)]
struct Body {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    pinned: bool,
}

#[derive(Debug, Clone, Copy)]
struct Spring {
    from: usize,
    to: usize,
    rest: f32,
    pull: f32,
}

#[derive(Debug, Clone)]
pub struct Layout {
    names: Vec<EntryName>,
    bodies: Vec<Body>,
    springs: Vec<Spring>,
    anchors: Vec<(f32, f32)>,
    pull: Vec<f32>,
    width: f32,
    height: f32,
    heat: f32,
}

fn count_to_f32(count: usize) -> f32 {
    u16::try_from(count).map_or(f32::from(u16::MAX), f32::from)
}

impl Layout {
    pub fn new(graph: &Graph, before: &BTreeMap<EntryName, (f32, f32)>) -> Self {
        let room = (count_to_f32(graph.nodes.len()) / ROOMY_FOR)
            .sqrt()
            .max(1.0);
        let (width, height) = (BASE_WIDTH * room, BASE_HEIGHT * room);
        let groups = count_to_f32(graph.groups.len()).max(1.0);
        let centre = (width / 2.0, height / 2.0);
        let cluster_centre = |group: usize| {
            let angle = count_to_f32(group) / groups * TAU;
            (
                (190.0 * room).mul_add(angle.cos(), centre.0),
                (180.0 * room).mul_add(angle.sin(), centre.1),
            )
        };
        let anchors: Vec<(f32, f32)> = graph
            .nodes
            .iter()
            .map(|node| node.group.map_or(centre, cluster_centre))
            .collect();
        let pull = graph
            .nodes
            .iter()
            .map(|node| {
                if node.group.is_some() {
                    CLUSTER_PULL
                } else {
                    CENTRE_PULL
                }
            })
            .collect();
        let bodies = graph
            .nodes
            .iter()
            .zip(&anchors)
            .enumerate()
            .map(|(at, (node, &(ax, ay)))| {
                let (x, y) = before.get(&node.name).copied().unwrap_or_else(|| {
                    let angle = count_to_f32(at) * GOLDEN_ANGLE;
                    let reach = STEP_APART * (count_to_f32(at) + 1.0).sqrt();
                    (
                        reach.mul_add(angle.cos(), ax),
                        reach.mul_add(angle.sin(), ay),
                    )
                });
                Body {
                    x: x.clamp(MARGIN, width - MARGIN),
                    y: y.clamp(MARGIN, height - MARGIN),
                    vx: 0.0,
                    vy: 0.0,
                    pinned: false,
                }
            })
            .collect();
        let springs = graph
            .edges
            .iter()
            .map(|edge| Spring {
                from: edge.from,
                to: edge.to,
                rest: if edge.shared { SHARED_REST } else { LINK_REST },
                pull: if edge.shared { SHARED_PULL } else { LINK_PULL },
            })
            .collect();
        Self {
            names: graph.nodes.iter().map(|node| node.name.clone()).collect(),
            bodies,
            springs,
            anchors,
            pull,
            width,
            height,
            heat: 1.0,
        }
    }

    pub fn size(&self) -> (f32, f32) {
        (self.width, self.height)
    }

    pub fn positions(&self) -> Vec<(f32, f32)> {
        self.bodies.iter().map(|body| (body.x, body.y)).collect()
    }

    pub fn placed(&self) -> BTreeMap<EntryName, (f32, f32)> {
        self.names.iter().cloned().zip(self.positions()).collect()
    }

    pub fn is_settled(&self) -> bool {
        self.heat <= SETTLED_BELOW
    }

    pub fn reheat(&mut self) {
        self.heat = 1.0;
    }

    pub fn pin(&mut self, at: usize, x: f32, y: f32) {
        let (width, height) = (self.width, self.height);
        if let Some(body) = self.bodies.get_mut(at) {
            body.x = x.clamp(MARGIN, width - MARGIN);
            body.y = y.clamp(MARGIN, height - MARGIN);
            body.pinned = true;
            self.heat = self.heat.max(0.3);
        }
    }

    pub fn release_all(&mut self) {
        for body in &mut self.bodies {
            body.pinned = false;
        }
        self.reheat();
    }

    pub fn step(&mut self) {
        if self.is_settled() && self.bodies.iter().all(|body| !body.pinned) {
            return;
        }
        let points = self.positions();
        let tree = Tree::of(&points, self.width, self.height);
        let mut forces: Vec<(f32, f32)> = self
            .bodies
            .iter()
            .enumerate()
            .map(|(at, body)| tree.push_on(at, body.x, body.y, self.heat))
            .collect();
        for spring in &self.springs {
            let (Some(a), Some(b)) = (self.bodies.get(spring.from), self.bodies.get(spring.to))
            else {
                continue;
            };
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let distance = dx.hypot(dy).max(1.0);
            let force = (distance - spring.rest) * spring.pull * self.heat / distance;
            if let Some(first) = forces.get_mut(spring.from) {
                first.0 += dx * force;
                first.1 += dy * force;
            }
            if let Some(second) = forces.get_mut(spring.to) {
                second.0 -= dx * force;
                second.1 -= dy * force;
            }
        }
        let (width, height, heat) = (self.width, self.height, self.heat);
        for (((body, force), anchor), pull) in self
            .bodies
            .iter_mut()
            .zip(forces)
            .zip(&self.anchors)
            .zip(&self.pull)
        {
            if body.pinned {
                body.vx = 0.0;
                body.vy = 0.0;
                continue;
            }
            body.vx = (body.vx + force.0 + (anchor.0 - body.x) * pull * heat) * DRAG;
            body.vy = (body.vy + force.1 + (anchor.1 - body.y) * pull * heat) * DRAG;
            body.x = (body.x + body.vx).clamp(MARGIN, width - MARGIN);
            body.y = (body.y + body.vy).clamp(MARGIN, height - MARGIN);
        }
        self.heat *= COOLING;
    }

    pub fn run(&mut self, ticks: usize) -> bool {
        for _ in 0..ticks {
            if self.is_settled() {
                break;
            }
            self.step();
        }
        self.is_settled()
    }

    #[cfg(test)]
    fn brute_force_push(&self, at: usize) -> (f32, f32) {
        let Some(me) = self.bodies.get(at) else {
            return (0.0, 0.0);
        };
        let (mut fx, mut fy) = (0.0, 0.0);
        for (other_at, other) in self.bodies.iter().enumerate() {
            let (dx, dy) = (me.x - other.x, me.y - other.y);
            let squared = dx.mul_add(dx, dy * dy) + 0.01;
            if other_at != at && squared <= REACH_SQUARED {
                let force = PUSH * self.heat / squared;
                fx += dx * force;
                fy += dy * force;
            }
        }
        (fx, fy)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use plumage_kernel::EntryName;

    use super::{Layout, count_to_f32};
    use crate::brain::EntryKind;
    use crate::brain::tests::{entry, view};
    use crate::brain_graph::{ClusterBy, Scope, build_graph};

    fn lessons(count: usize, linked: bool) -> crate::BrainView {
        view(
            (0..count)
                .map(|at| {
                    let next = format!("entry-{}", (at + 1) % count);
                    let links: Vec<&str> = if linked { vec![next.as_str()] } else { vec![] };
                    entry(&format!("entry-{at}"), EntryKind::Lesson, &links)
                })
                .collect(),
        )
    }

    fn layout(count: usize, scope: &Scope) -> Layout {
        Layout::new(&build_graph(&lessons(count, true), scope), &BTreeMap::new())
    }

    fn spread(positions: &[(f32, f32)]) -> f32 {
        let mut least = f32::MAX;
        for (at, (x, y)) in positions.iter().enumerate() {
            for (u, v) in positions.iter().skip(at + 1) {
                least = least.min((x - u).hypot(y - v));
            }
        }
        least
    }

    #[test]
    fn the_same_entries_always_start_and_settle_the_same_way() {
        let mut first = layout(20, &Scope::Everything);
        let mut second = layout(20, &Scope::Everything);
        assert_eq!(first.positions(), second.positions());
        first.run(1000);
        second.run(1000);
        assert_eq!(first.positions(), second.positions());
    }

    #[test]
    fn it_runs_until_it_settles_and_then_stops_moving() {
        let mut layout = layout(20, &Scope::Everything);
        assert!(!layout.is_settled());
        assert!(layout.run(1000));
        let at_rest = layout.positions();
        layout.step();
        assert_eq!(layout.positions(), at_rest);
    }

    #[test]
    fn entries_push_apart_and_stay_inside_the_room() {
        let mut layout = layout(40, &Scope::Everything);
        layout.run(1000);
        let (width, height) = layout.size();
        let positions = layout.positions();
        assert!(spread(&positions) > 8.0);
        assert!(
            positions
                .iter()
                .all(|&(x, y)| (0.0..=width).contains(&x) && (0.0..=height).contains(&y))
        );
    }

    #[test]
    fn linked_entries_end_up_nearer_than_unlinked_ones() {
        let graph = build_graph(&lessons(12, true), &Scope::Everything);
        let mut layout = Layout::new(&graph, &BTreeMap::new());
        layout.run(1000);
        let positions = layout.positions();
        let gap = |a: usize, b: usize| {
            let ((x, y), (u, v)) = (positions[a], positions[b]);
            (x - u).hypot(y - v)
        };
        let linked: f32 = (0..12).map(|at| gap(at, (at + 1) % 12)).sum::<f32>() / 12.0;
        let across: f32 = (0..6).map(|at| gap(at, at + 6)).sum::<f32>() / 6.0;
        assert!(linked < across, "{linked} vs {across}");
    }

    #[test]
    fn a_cluster_pulls_its_entries_together() {
        let mut brain = lessons(24, false);
        for (at, held) in brain.entries.iter_mut().enumerate() {
            held.repos = vec![
                plumage_kernel::RepoName::parse(if at % 2 == 0 { "infra" } else { "plumage" })
                    .unwrap(),
            ];
        }
        let graph = build_graph(&brain, &Scope::Clusters(ClusterBy::Repo));
        let mut layout = Layout::new(&graph, &BTreeMap::new());
        layout.run(1000);
        let positions = layout.positions();
        let centre = |parity: usize| {
            let own: Vec<_> = positions.iter().skip(parity).step_by(2).collect();
            let n = count_to_f32(own.len());
            (
                own.iter().map(|p| p.0).sum::<f32>() / n,
                own.iter().map(|p| p.1).sum::<f32>() / n,
            )
        };
        let (a, b) = (centre(0), centre(1));
        assert!((a.0 - b.0).hypot(a.1 - b.1) > 100.0);
    }

    #[test]
    fn a_pinned_entry_stays_where_it_is_put_and_the_rest_make_room() {
        let mut layout = layout(20, &Scope::Everything);
        layout.run(1000);
        layout.pin(3, 100.0, 120.0);
        assert!(!layout.is_settled());
        layout.run(1000);
        assert_eq!(layout.positions().get(3), Some(&(100.0, 120.0)));
        layout.release_all();
        layout.run(1000);
        assert_ne!(layout.positions().get(3), Some(&(100.0, 120.0)));
    }

    #[test]
    fn entries_that_were_there_before_start_where_they_were() {
        let mut first = layout(10, &Scope::Everything);
        first.run(1000);
        let graph = build_graph(&lessons(11, true), &Scope::Everything);
        let second = Layout::new(&graph, &first.placed());
        let before = first.placed();
        let name = EntryName::parse("entry-4").unwrap();
        assert_eq!(second.placed().get(&name), before.get(&name));
        assert_eq!(second.positions().len(), 11);
    }

    #[test]
    fn the_room_grows_with_the_entries() {
        let small = layout(10, &Scope::Everything).size();
        let large = layout(900, &Scope::Everything).size();
        assert!(large.0 > 4.0 * small.0);
    }

    #[test]
    fn grouped_pushing_stays_close_to_pushing_every_pair() {
        let layout = layout(300, &Scope::Everything);
        let points = layout.positions();
        let tree = super::Tree::of(&points, layout.width, layout.height);
        let (mut off, mut whole) = (0.0_f32, 0.0_f32);
        for (at, &(x, y)) in points.iter().enumerate() {
            let near = tree.push_on(at, x, y, layout.heat);
            let exact = layout.brute_force_push(at);
            off += (near.0 - exact.0).hypot(near.1 - exact.1);
            whole += exact.0.hypot(exact.1);
        }
        let worst = off / whole;
        assert!(worst < 0.15, "{worst}");
    }

    #[test]
    fn nine_hundred_entries_settle() {
        let mut layout = layout(900, &Scope::Everything);
        assert!(layout.run(2000));
        assert!(
            layout
                .positions()
                .iter()
                .all(|(x, y)| x.is_finite() && y.is_finite())
        );
    }
}
