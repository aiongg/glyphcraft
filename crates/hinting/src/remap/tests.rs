use std::collections::BTreeSet;

use glyphcraft_geom::{CubicBez, ParamCurve, Point};
use glyphcraft_model::{Component, Family, Layer, Node, NodeKind, Path, Shape};

use super::{RemapMode, RemapReport, certain_nodes, node_moves, remap_layer};
use crate::{Edge, NodeOrder, NodeRef, PsHint};

type Places = &'static [(f64, f64)];

const A: Places = &[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)];
const B: Places = &[(300.0, 0.0), (400.0, 0.0), (400.0, 100.0), (300.0, 100.0)];
/// Touches `A` at its second node.
const C: Places = &[(100.0, 0.0), (200.0, 0.0), (150.0, -80.0)];

fn path(places: &[(f64, f64)]) -> Shape {
    Shape::Path(Path::new(true, places.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect()))
}

fn without(places: &[(f64, f64)], node: usize) -> Vec<(f64, f64)> {
    places.iter().enumerate().filter(|(i, _)| *i != node).map(|(_, at)| *at).collect()
}

/// Each node that is found is the one that was meant; where that can't be told, none is.
#[test]
fn a_node_is_found_again_only_when_no_other_can_be_meant() {
    let moved: Vec<(f64, f64)> = A.iter().map(|(x, y)| (x + 7.0, *y)).collect();
    let reversed: Vec<(f64, f64)> = A.iter().rev().copied().collect();
    let turned = [A[2], A[3], A[0], A[1]];
    let double = [(0.0, 0.0), (100.0, 0.0), (100.0, 0.0), (0.0, 100.0)];
    let component = || Shape::Component(Component::new("dot", 0.0, 0.0));
    type Case = (&'static str, Vec<Shape>, Vec<Shape>, (usize, usize), Option<(usize, usize)>);
    let cases: Vec<Case> = vec![
        ("nothing changed", vec![path(A)], vec![path(A)], (0, 2), Some((0, 2))),
        ("an earlier node went", vec![path(A)], vec![path(&without(A, 0))], (0, 2), Some((0, 1))),
        ("the node itself went", vec![path(A)], vec![path(&without(A, 2))], (0, 2), None),
        ("a later node went", vec![path(A)], vec![path(&without(A, 3))], (0, 2), Some((0, 2))),
        ("a node of another path stands there", vec![path(A), path(C)], vec![path(&without(A, 0)), path(C)], (0, 1), Some((0, 0))),
        ("it went, another path's stands there", vec![path(A), path(C)], vec![path(&without(A, 1)), path(C)], (0, 1), None),
        ("the first of two at one place went", vec![path(&double)], vec![path(&without(&double, 1))], (0, 1), None),
        ("the path moved", vec![path(A), path(B)], vec![path(&moved), path(B)], (0, 2), Some((0, 2))),
        ("the path was reversed", vec![path(A)], vec![path(&reversed)], (0, 0), Some((0, 3))),
        ("the path starts elsewhere", vec![path(A)], vec![path(&turned)], (0, 0), Some((0, 2))),
        ("an earlier path went", vec![path(A), path(B)], vec![path(B)], (1, 2), Some((0, 2))),
        ("the path went, the next took its number", vec![path(A), path(B)], vec![path(B)], (0, 2), None),
        ("the paths changed places", vec![path(A), path(B)], vec![path(B), path(A)], (0, 2), Some((1, 2))),
        ("one of two paths alike went", vec![path(A), path(A)], vec![path(A)], (0, 2), None),
        ("one of two paths alike is left alone", vec![path(A), path(A)], vec![path(A), path(&moved)], (0, 2), Some((0, 2))),
        ("a path came before it", vec![path(A)], vec![path(B), path(A)], (0, 2), Some((1, 2))),
        ("a component before it went", vec![component(), path(A)], vec![path(A)], (1, 2), Some((0, 2))),
        ("the layer is empty", vec![path(A)], vec![], (0, 2), None),
        ("the node was not there", vec![path(A)], vec![path(A)], (0, 9), None),
    ];
    for (name, old, new, wanted, expected) in cases {
        let found = certain_nodes(&old, &new, &BTreeSet::from([wanted]));
        assert_eq!(found.get(&wanted).copied(), expected, "{name}");
    }
}

/// A closed bowl whose node 3 is super-smooth and drawn at (0, 0); the outline passes it further right.
fn bowl() -> Path {
    let points = [(-300.0, 300.0), (-300.0, 250.0), (-40.0, 0.0), (0.0, 0.0), (300.0, 0.0), (400.0, 60.0), (400.0, 400.0)];
    let kinds = [NodeKind::Line, NodeKind::OffCurve, NodeKind::OffCurve, NodeKind::Curve, NodeKind::OffCurve, NodeKind::OffCurve, NodeKind::Curve];
    let mut nodes: Vec<Node> = points.iter().zip(kinds).map(|(&(x, y), kind)| Node::new(x, y, kind)).collect();
    nodes[3].set_super_smooth(true);
    Path::new(true, nodes)
}

/// `path` with its closing line split, so that later nodes are counted one on.
fn with_a_node_before(path: &Path) -> Path {
    let mut out = path.clone();
    out.nodes.insert(1, Node::new(-300.0, 290.0, NodeKind::Line));
    out
}

/// `path` with the curve from node 3 to node 6 split in the middle.
fn split_after(path: &Path) -> Path {
    let at = |i: usize| path.nodes[i].point();
    let (a, b) = CubicBez::new(at(3), at(4), at(5), at(6)).subdivide();
    let mut out = path.clone();
    let node = |p: Point, kind| Node::new(p.x, p.y, kind);
    let (off, on) = (NodeKind::OffCurve, NodeKind::Curve);
    drop(out.nodes.splice(4..6, [node(a.p1, off), node(a.p2, off), node(a.p3, on), node(b.p1, off), node(b.p2, off)]));
    out
}

/// Hints, guide links and selections stay on a super-smooth node when an edit writes it where the outline passes it.
#[test]
fn a_super_smooth_node_is_found_where_the_outline_passes_it() {
    let drawn = bowl();
    let place = drawn.effective_place(3).unwrap();
    assert!(place.x > 100.0, "far from where it is drawn");
    let rounded = |mut p: Path| {
        p.nodes.iter_mut().for_each(|n| (n.x, n.y) = (n.x.round(), n.y.round()));
        p
    };
    let settled = split_after(&drawn.settled());
    let mut elsewhere = split_after(&drawn);
    elsewhere.nodes[3].x = 40.0;
    // What the edit made, and where the node is in it.
    let table = [
        ("a node inserted beside it", settled.clone(), Some(3)),
        ("rounded to the grid", rounded(settled.clone()), Some(3)),
        ("nodes inserted on both sides", with_a_node_before(&settled), Some(4)),
        ("the drawing kept", with_a_node_before(&drawn), Some(4)),
        ("replaced by the outline", with_a_node_before(&drawn.resolved()), Some(4)),
        ("at neither place", elsewhere, None),
    ];
    for (what, path, expected) in table {
        let mut old = Layer::new("m01", 600.0);
        old.shapes = vec![Shape::Path(drawn.clone())];
        let hint = PsHint::stem(true, Edge::Node(NodeRef::new(0, 3)), Edge::Value(50.0));
        old.info.hints = vec![hint.to_hint(Family::Glyphs, &NodeOrder::of(&old))];
        let mut new = old.clone();
        new.shapes = vec![Shape::Path(path)];

        let mut report = RemapReport::default();
        let after = remap_layer(&old, &new, "a", RemapMode::Edit, &mut report);
        let hints = crate::ps_hints(after.as_ref().unwrap_or(&new)).unwrap();
        assert_eq!(hints[0].1.origin, expected.map_or(Edge::Value(place.y), |n| Edge::Node(NodeRef::new(0, n))), "{what}: a hint");
        assert_eq!(report.unlinked, usize::from(expected.is_none()), "{what}");

        let wanted = BTreeSet::from([(0, 3)]);
        let moves = node_moves(&old.shapes, &new.shapes, &wanted);
        let linked = moves.get(&(0, 3)).copied().unwrap_or(Some((0, 3)));
        assert_eq!(linked, expected.map(|n| (0, n)), "{what}: a guide link");
        // A selection follows only to the very place.
        if what != "rounded to the grid" {
            let found = certain_nodes(&old.shapes, &new.shapes, &wanted);
            assert_eq!(found.get(&(0, 3)).copied(), expected.map(|n| (0, n)), "{what}: a selection");
        }
    }
}
