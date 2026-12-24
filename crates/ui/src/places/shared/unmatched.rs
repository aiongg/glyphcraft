//! Why two drawings of a glyph don't match, read from the outlines: one rule for every place that names it.
//!
//! The engine compares node by node, so that it says "other kinds of nodes" of a path that only begins elsewhere or runs
//! the other way round. Here the shapes are compared as wholes, and what comes first in [`Cause`] is said first.
//!
//! The way a path runs is read from its area. The check of first nodes (`check.variations.wrongStartPoint`) has a flag
//! `reverse` as well, which says that the nodes would pair up backwards, also of a path that runs the right way.

use glyphcraft_model::{Font, Glyph, Layer, NodeKind, Path, Shape};

/// Most nodes of a path that are turned to find its start, and most paths of a drawing that are looked for in another order.
const MAX_NODES: usize = 2_000;
const MAX_PATHS: usize = 200;

/// What keeps two drawings from matching, in the order in which it is said and repaired.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Cause {
    /// Other components, or another number of them.
    Components,
    /// Another number of paths.
    Paths,
    /// The same shapes in another order.
    Order,
    /// A path with another number of nodes.
    Nodes,
    /// A path runs the other way.
    Direction,
    /// A path begins at another node.
    Start,
    /// As many nodes, some of another kind: a curve here, a line there.
    Kinds,
}

/// A shape as one compares it: a component by its glyph, a path by the number of its nodes.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Piece<'a> {
    Component(&'a str),
    Path(usize),
}

fn pieces(layer: &Layer) -> Vec<Piece<'_>> {
    layer.shapes.iter().filter_map(of_shape).collect()
}

fn of_shape(shape: &Shape) -> Option<Piece<'_>> {
    match shape {
        Shape::Path(path) => Some(Piece::Path(path.nodes.len())),
        Shape::Component(c) => Some(Piece::Component(&c.glyph)),
        _ => None,
    }
}

fn paths(layer: &Layer) -> impl Iterator<Item = &Path> {
    layer.shapes.iter().filter_map(|shape| if let Shape::Path(path) = shape { Some(path) } else { None })
}

/// Whether the path runs counter-clockwise; `None` for an open one, and for one that encloses nothing.
fn counter_clockwise(path: &Path) -> Option<bool> {
    let next = path.nodes.iter().cycle().skip(1);
    let twice: f64 = path.nodes.iter().zip(next).map(|(a, b)| a.x * b.y - b.x * a.y).sum();
    (path.closed && twice.is_finite() && twice.abs() > 1.0).then_some(twice > 0.0)
}

fn kinds(path: &Path) -> Vec<NodeKind> {
    path.from_start().map(|node| node.kind).collect()
}

/// Whether `b` is `a` begun at another place.
fn turned(a: &[NodeKind], b: &[NodeKind]) -> bool {
    a.len() == b.len() && a.len() <= MAX_NODES && (a.is_empty() || (0..a.len()).any(|by| a.iter().cycle().skip(by).zip(b).all(|(a, b)| a == b)))
}

/// Why `a` and `b` don't match; `None` when their shapes and nodes pair up. A path that pairs up and would do so better from
/// another node is no cause: the weights between can be calculated.
pub fn between(a: &Layer, b: &Layer) -> Option<Cause> {
    let (here, there) = (pieces(a), pieces(b));
    let (mut sorted_here, mut sorted_there) = (here.clone(), there.clone());
    sorted_here.sort();
    sorted_there.sort();
    if sorted_here != sorted_there {
        let part = |p: &&Piece<'_>| matches!(p, Piece::Component(_));
        if !sorted_here.iter().filter(part).eq(sorted_there.iter().filter(part)) {
            return Some(Cause::Components);
        }
        return Some(if here.len() == there.len() { Cause::Nodes } else { Cause::Paths });
    }
    if here != there {
        return Some(Cause::Order);
    }
    let pairs = || paths(a).zip(paths(b));
    if pairs().all(|(a, b)| kinds(a) == kinds(b)) {
        return None;
    }
    let ways = |layer: &Layer| paths(layer).filter_map(counter_clockwise).filter(|ccw| *ccw).count();
    let turns = pairs().any(|(a, b)| counter_clockwise(a).zip(counter_clockwise(b)).is_some_and(|(a, b)| a != b));
    if turns {
        // Two paths that changed places run as before, each at the place of the other.
        return Some(if ways(a) == ways(b) { Cause::Order } else { Cause::Direction });
    }
    if pairs().all(|(a, b)| turned(&kinds(a), &kinds(b))) {
        return Some(Cause::Start);
    }
    let mut left: Vec<Vec<NodeKind>> = paths(b).map(kinds).collect();
    let moved =
        left.len() <= MAX_PATHS && paths(a).map(kinds).all(|a| left.iter().position(|b| turned(&a, b)).map(|i| left.swap_remove(i)).is_some());
    Some(if moved { Cause::Order } else { Cause::Kinds })
}

/// The first cause for which a drawing of `glyph` doesn't match that of the font's first master. An empty drawing is left out.
pub fn of(font: &Font, glyph: &Glyph) -> Option<Cause> {
    let first = glyph.layer(&font.default_master().ok()?.id)?;
    let others = glyph.layers.iter().filter(|l| l.id != first.id && l.is_source_layer() && !l.shapes.is_empty());
    others.filter_map(|other| between(first, other)).min()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use glyphcraft_model::{Component, Node};

    use super::*;

    /// A box with a curve at its right side, counter-clockwise from the lower left corner.
    fn path(x: f64, size: f64) -> Shape {
        use NodeKind::{Curve, Line, OffCurve};
        let at = [(0.0, 0.0, Line), (1.0, 0.0, Line), (1.5, 0.0, OffCurve), (1.5, 1.0, OffCurve), (1.0, 1.0, Curve), (0.0, 1.0, Line)];
        Shape::Path(Path::new(true, at.map(|(dx, dy, kind)| Node::new(x + dx * size, dy * size, kind)).to_vec()))
    }

    fn square(x: f64) -> Shape {
        let at = [(0.0, 0.0), (90.0, 0.0), (90.0, 90.0), (0.0, 90.0)];
        Shape::Path(Path::new(true, at.map(|(dx, dy)| Node::new(x + dx, dy, NodeKind::Line)).to_vec()))
    }

    fn layer(shapes: Vec<Shape>) -> Layer {
        Layer { shapes, ..Layer::new("m", 500.0) }
    }

    fn change(mut shape: Shape, change: impl FnOnce(&mut Path)) -> Shape {
        if let Shape::Path(path) = &mut shape {
            change(path);
        }
        shape
    }

    #[test]
    fn every_way_not_to_match_has_its_own_name() {
        // Listed backwards, a curve still ends at its on-curve node.
        let back = |shape| {
            change(shape, |p| {
                p.nodes.reverse();
                let kinds = [NodeKind::Line, NodeKind::Line, NodeKind::OffCurve, NodeKind::OffCurve, NodeKind::Curve, NodeKind::Line];
                p.nodes.iter_mut().zip(kinds).for_each(|(node, kind)| node.kind = kind);
            })
        };
        let (big, small) = (|| path(0.0, 400.0), || path(100.0, 200.0));
        let hole = || back(small());
        let later = |shape| change(shape, |p| p.nodes.rotate_left(1));
        let straight = change(big(), |p| p.nodes[2].kind = NodeKind::Line);
        let part = || Shape::Component(Component::new("acutecomb", 0.0, 0.0));
        let cases = [
            (vec![big(), hole()], vec![big(), hole()], None),
            (vec![big(), part()], vec![big()], Some(Cause::Components)),
            (vec![big(), hole()], vec![big()], Some(Cause::Paths)),
            (vec![big(), square(0.0)], vec![square(0.0), big()], Some(Cause::Order)),
            (vec![big(), part()], vec![part(), big()], Some(Cause::Order)),
            (vec![big()], vec![square(0.0)], Some(Cause::Nodes)),
            (vec![big()], vec![later(back(big()))], Some(Cause::Direction)),
            (vec![big()], vec![later(big())], Some(Cause::Start)),
            (vec![big(), hole()], vec![later(hole()), big()], Some(Cause::Order)),
            (vec![big()], vec![straight], Some(Cause::Kinds)),
        ];
        for (i, (a, b, cause)) in cases.into_iter().enumerate() {
            assert_eq!(between(&layer(a), &layer(b)), cause, "case {i}");
        }
    }
}
