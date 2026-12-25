//! In which order the shapes of a layer, and the nodes of its paths, belong to those of the layer in hand after a step that has
//! worked out on each drawing how many nodes there are ([`super::marks`]).
//!
//! Before the step the nodes of the two layers pair up, so the outline says for each place in the layer in hand where that is in
//! the other one ([`Guide`]). A shape, and the node it begins at, belong where they are nearest to that. It holds for nodes that
//! the step made as well: the counters of a # are made of crossings alone.

use std::collections::HashMap;

use glyphcraft_geom::Point;
use glyphcraft_model::{Layer, Path, Shape};

use super::super::pathops::{NEARER, OF_A_STEP, PAIRING_WORK};
use super::marks::{Places, marks, places};

/// Where the shapes of a layer go: for each place, the shape that comes there and by how many nodes its list is turned.
pub(super) type Order = Vec<(usize, usize)>;

/// How many marks at least have to agree on where a list begins: one can be on a node that is a corner in one layer and left over
/// on a side in the other.
const AGREE: usize = 2;

/// The lines from node to node, handles included, of the paths of a layer before a step, each with the same line of another layer
/// whose nodes pair up with them.
#[derive(Default)]
pub(super) struct Guide(Vec<[Point; 4]>);

impl Guide {
    pub fn new(own: &Layer, other: &Layer) -> Self {
        let mut lines = Vec::new();
        for pair in own.shapes.iter().zip(&other.shapes) {
            let (Shape::Path(own), Shape::Path(other)) = pair else { continue };
            if !own.same_structure(other) {
                continue;
            }
            let nodes = own.from_start().zip(other.from_start()).map(|(a, b)| (a.point(), b.point()));
            // An open path has no line back to its start; one of a single node is that place.
            let next = nodes.clone().skip(1).chain(nodes.clone().take(usize::from(own.closed || own.nodes.len() == 1)));
            lines.extend(nodes.zip(next).map(|((a, b), (to_a, to_b))| [a, to_a, b, to_b]));
        }
        Self(lines)
    }

    /// Where the place `at` of the layer in hand is in the other one: as far along the nearest line, and as far from it.
    pub fn at(&self, at: Point) -> Point {
        let mut nearest = (f64::INFINITY, at);
        for [a, to_a, b, to_b] in &self.0 {
            let (line, from) = (*to_a - *a, at - *a);
            let length = line.hypot2();
            let along = if length > 0.0 { (from.dot(line) / length).clamp(0.0, 1.0) } else { 0.0 };
            let away = at - a.lerp(*to_a, along);
            if away.hypot2() < nearest.0 {
                nearest = (away.hypot2(), b.lerp(*to_b, along) + away);
            }
        }
        nearest.1
    }

    /// Whether it can be asked for so many nodes within `work`.
    fn holds(&self, nodes: usize, work: &mut usize) -> bool {
        take(work, nodes.saturating_mul(self.0.len()))
    }
}

/// Takes `some` of `work`, if there is as much.
fn take(work: &mut usize, some: usize) -> bool {
    let left = work.checked_sub(some);
    *work = left.unwrap_or(*work);
    left.is_some()
}

/// The places of the nodes that [`marks`] lists.
pub(super) fn spots(path: &Path) -> Vec<Point> {
    marks(path).iter().filter_map(|(_, at)| Some(path.nodes.get(*at)?.point())).collect()
}

/// A path of the layer in hand, with where its nodes are in the other layer.
struct Wanted<'a> {
    path: &'a Path,
    nodes: Vec<Point>,
}

/// The order in which the shapes of `other` are those of `own`; `None` when there is none. A shape keeps its place, and a path the
/// node it begins at, unless another is clearly nearer ([`NEARER`]) to where `guide` says, or two marks and more agree on it.
pub(super) fn order_of(own: &Layer, other: &Layer, guide: &Guide) -> Option<Order> {
    let count = own.shapes.len();
    if other.shapes.len() != count {
        return None;
    }
    let as_it_is = || {
        let same = own.shapes.iter().zip(&other.shapes).all(|(own, other)| built_alike(own, other));
        same.then(|| (0..count).map(|at| (at, 0)).collect::<Order>())
    };
    let mut work = PAIRING_WORK;
    let single = (places(own), places(other));
    // The paths that aren't surely in their places.
    let mut open: Vec<(usize, Wanted)> = Vec::new();
    for (at, (shape, there)) in own.shapes.iter().zip(&other.shapes).enumerate() {
        match shape {
            Shape::Path(path) => {
                let there = if let Shape::Path(there) = there { Some(there).filter(|there| path.same_structure(there)) } else { None };
                let begins = there.and_then(|there| agreed((at, path), (at, there), &single));
                if begins == Some(0) {
                    continue;
                }
                if !guide.holds(path.nodes.len(), &mut work) {
                    return as_it_is();
                }
                let wanted = Wanted { path, nodes: spots(path).into_iter().map(|spot| guide.at(spot)).collect() };
                if begins.is_some() || !there.is_some_and(|there| stays(&wanted, there)) {
                    open.push((at, wanted));
                }
            }
            // No step changes the order of these.
            _ if built_alike(shape, there) => {}
            _ => return None,
        }
    }
    let mut out: Order = (0..count).map(|at| (at, 0)).collect();
    if open.is_empty() {
        return Some(out);
    }
    let mut found: Vec<(f64, bool, usize, usize, usize)> = Vec::new();
    for (at, wanted) in &open {
        for (place, _) in &open {
            let Some(Shape::Path(path)) = other.shapes.get(*place) else { return None };
            let like = path.closed == wanted.path.closed && path.nodes.len() == wanted.path.nodes.len();
            let starts = if path.closed { wanted.nodes.len() } else { 1 };
            if !take(&mut work, if like { starts.saturating_mul(path.nodes.len()).max(1) } else { 1 }) {
                return as_it_is();
            }
            if !like {
                continue;
            }
            if let Some((far, by)) = turn_to((*at, wanted), (*place, path), &single) {
                found.push((far, at != place, *at, *place, by));
            }
        }
    }
    // The nearest first; of two that are as near, one that stays.
    found.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let (mut placed, mut used) = (vec![false; count], vec![false; count]);
    let mut left = open.len();
    for (_, _, at, place, by) in found {
        let (Some(placed), Some(used), Some(out)) = (placed.get_mut(at), used.get_mut(place), out.get_mut(at)) else { continue };
        if !*placed && !*used {
            (*placed, *used, *out) = (true, true, (place, by));
            left = left.saturating_sub(1);
        }
    }
    if left == 0 { Some(out) } else { as_it_is() }
}

fn built_alike(own: &Shape, other: &Shape) -> bool {
    match (own, other) {
        (Shape::Path(own), Shape::Path(other)) => own.same_structure(other),
        (Shape::Component(own), Shape::Component(other)) => own.glyph == other.glyph,
        (Shape::Image(_) | Shape::Raw(_), Shape::Image(_) | Shape::Raw(_)) => true,
        _ => false,
    }
}

/// How far the nodes of a path, from the one at `by` on, are from where they are `wanted`: the mean of the squares.
fn far(wanted: &[Point], have: &[Point], by: usize) -> f64 {
    let pairs = wanted.iter().zip(have.iter().cycle().skip(by));
    pairs.map(|(a, b)| (*a - *b).hypot2()).sum::<f64>() / wanted.len().max(1) as f64
}

/// Whether `there`, which is built like the path that is `wanted`, is surely the one that belongs there, as it is listed.
fn stays(wanted: &Wanted, there: &Path) -> bool {
    let next = wanted.nodes.iter().cycle().skip(1);
    let steps = wanted.nodes.iter().zip(next).map(|(a, b)| (*a - *b).hypot2()).sum::<f64>() / wanted.nodes.len().max(1) as f64;
    far(&wanted.nodes, &spots(there), 0) <= steps * OF_A_STEP * OF_A_STEP
}

/// By how many of the nodes that are marked the list of `other` begins later than that of `own`, when marks that stand once in both layers
/// say so: at least [`AGREE`], and more than half of them.
fn agreed((nth, own): (usize, &Path), (place, other): (usize, &Path), (here, there): &(Places, Places)) -> Option<usize> {
    let count = marks(own).len();
    if count != marks(other).len() {
        return None;
    }
    let at = |places: &Places, mark: i64, shape: usize| places.get(&mark).copied().flatten().filter(|(nth, _)| *nth == shape).map(|(_, at)| at);
    let mut votes: HashMap<usize, usize> = HashMap::new();
    for mark in marks(own).iter().filter_map(|(mark, _)| *mark) {
        if let Some((from, to)) = at(here, mark, nth).zip(at(there, mark, place)) {
            let by = to.saturating_add(count).checked_sub(from)?.checked_rem(count)?;
            let some = votes.entry(by).or_default();
            *some = some.saturating_add(1);
        }
    }
    let all = votes.values().fold(0usize, |all, some| all.saturating_add(*some));
    votes.into_iter().find(|(_, some)| *some >= AGREE && some.saturating_mul(2) > all).map(|(by, _)| by)
}

/// How far `other` is from the path that is `wanted`, each given with its place among the shapes, and by how many nodes its list has to
/// be turned to be as near as that. `None` when it is another shape.
fn turn_to((nth, wanted): (usize, &Wanted), (place, other): (usize, &Path), single: &(Places, Places)) -> Option<(f64, usize)> {
    let own = wanted.path;
    let (have, listed) = (marks(other), spots(other));
    if have.len() != wanted.nodes.len() {
        return None;
    }
    // By how many nodes, handles included, for a list that begins at the one at `by`.
    let turned = |by: usize| {
        if by == 0 && own.same_structure(other) {
            return Some(0);
        }
        let (_, start) = have.get(by)?;
        let turn = start.saturating_add(own.nodes.len()).checked_sub(own.start())?.checked_rem(own.nodes.len())?;
        let mut turned = other.clone();
        turned.nodes.rotate_left(turn);
        turned.same_structure(own).then_some(turn)
    };
    if let Some(by) = agreed((nth, own), (place, other), single)
        && (own.closed || by == 0)
        && let Some(turn) = turned(by)
    {
        return Some((0.0, turn));
    }
    let own_list = nth == place && own.same_structure(other);
    let starts = if own.closed { have.len() } else { 1 };
    let far = |by: usize| far(&wanted.nodes, &listed, by) * if own_list && by == 0 { NEARER } else { 1.0 };
    let mut found: Vec<(f64, usize)> = (0..starts).map(|by| (far(by), by)).collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found.into_iter().find_map(|(far, by)| Some((far, turned(by)?)))
}

pub(super) fn put_in_order(shapes: &mut Vec<Shape>, order: &Order) {
    let mut from: Vec<Option<Shape>> = std::mem::take(shapes).into_iter().map(Some).collect();
    for (place, by) in order {
        let Some(mut shape) = from.get_mut(*place).and_then(Option::take) else { continue };
        if let Shape::Path(path) = &mut shape {
            let by = by.checked_rem(path.nodes.len()).unwrap_or(0);
            path.nodes.rotate_left(by);
        }
        shapes.push(shape);
    }
    shapes.extend(from.into_iter().flatten());
}

/// Whether `order` leaves everything where it is.
pub(super) fn is_as_listed(order: &Order) -> bool {
    order.iter().enumerate().all(|(at, (place, by))| at == *place && *by == 0)
}
