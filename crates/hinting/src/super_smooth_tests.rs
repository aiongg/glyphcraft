//! A super-smooth node is drawn at one place and passed by the outline at another: what names it stays on it at both.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_geom::{CubicBez, ParamCurve, Point};
use glyphcraft_model::{Family, Kept, Layer, LayerSide, Node, NodeKind, Path, Shape};

use crate::remap::{RemapMode, RemapReport, remap_layer};
use crate::{Edge, NodeOrder, NodeRef, PsHint};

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

/// Hints and guide links stay on a super-smooth node when an edit writes it where the outline passes it.
#[test]
fn a_super_smooth_node_is_found_where_the_outline_passes_it() {
    let drawn = bowl();
    let place = drawn.effective_place(3).unwrap();
    assert!(place.x > 100.0, "far from where it is drawn");
    let settled = split_after(&drawn.settled());
    let mut elsewhere = split_after(&drawn);
    elsewhere.nodes[3].x = 40.0;
    let mut rounded = settled.clone();
    rounded.nodes.iter_mut().for_each(|n| (n.x, n.y) = (n.x.round(), n.y.round()));
    let (both, replaced) = (with_a_node_before(&settled), with_a_node_before(&drawn.resolved()));
    let at = |x: f64, y: f64| {
        Path::new(true, [(x, y), (x + 50.0, y - 500.0), (x - 50.0, y - 500.0)].map(|(x, y)| Node::new(x, y, NodeKind::Line)).to_vec())
    };
    let (at_drawn, at_place) = (at(0.0, 0.0), at(place.x, place.y));
    let kept = with_a_node_before(&drawn);
    let mut plain = kept.clone();
    plain.nodes[4].set_super_smooth(false);
    // The path after the drawn one before the edit, the paths the edit made, and where the node is in them.
    type Row<'a> = (&'a str, Option<&'a Path>, Vec<&'a Path>, Option<(usize, usize)>);
    let table: Vec<Row> = vec![
        ("a node inserted beside it", None, vec![&settled], Some((0, 3))),
        ("rounded to the grid", None, vec![&rounded], Some((0, 3))),
        ("nodes inserted on both sides", None, vec![&both], Some((0, 4))),
        ("the drawing kept", None, vec![&kept], Some((0, 4))),
        ("replaced by the outline", None, vec![&replaced], Some((0, 4))),
        ("at neither place", None, vec![&elsewhere], None),
        ("inserted, another path at the drawn place", Some(&at_drawn), vec![&settled, &at_drawn], Some((0, 3))),
        ("inserted, the same path below it", Some(&drawn), vec![&settled, &drawn], Some((0, 3))),
        ("replaced, another path at the drawn place", Some(&at_drawn), vec![&replaced, &at_drawn], Some((0, 4))),
        ("at neither place, another path at the drawn one", Some(&at_drawn), vec![&elsewhere, &at_drawn], None),
        ("kept, another path where the outline passes", Some(&at_place), vec![&kept, &at_place], Some((0, 4))),
        ("made ordinary, another path where the outline passes", Some(&at_place), vec![&plain, &at_place], Some((0, 4))),
        ("inserted, a path came before it", None, vec![&at_drawn, &settled], Some((1, 3))),
        ("kept, a path came before it", None, vec![&at_place, &kept], Some((1, 4))),
    ];
    for (what, beside, made, expected) in table {
        let mut old = Layer::new("m01", 600.0);
        old.shapes = std::iter::once(&drawn).chain(beside).map(|p| Shape::Path(p.clone())).collect();
        // A vertical stem: the two places differ in x.
        let hint = PsHint::stem(false, Edge::Node(NodeRef::new(0, 3)), Edge::Value(50.0));
        old.info.hints = vec![hint.to_hint(Family::Glyphs, &NodeOrder::of(&old))];
        let mut new = old.clone();
        new.shapes = made.into_iter().map(|p| Shape::Path(p.clone())).collect();

        let mut report = RemapReport::default();
        let after = remap_layer(&old, &new, "a", RemapMode::Edit, &mut report);
        let hints = crate::ps_hints(after.as_ref().unwrap_or(&new)).unwrap();
        let origin = hints[0].1.origin;
        let right = match (origin, expected) {
            (Edge::Node(at), Some((path, node))) => at == NodeRef::new(path, node),
            (Edge::Value(v), None) => (v - place.x).abs() < 0.01,
            _ => false,
        };
        assert!(right, "{what}: a hint at {origin:?}");
        assert_eq!(report.unlinked, usize::from(expected.is_none()), "{what}");

        let kept = Kept::worked_out(&old, &new).node(LayerSide::Foreground, 0, 3);
        assert_eq!(kept.map(|(_, path, node)| (path, node)), expected, "{what}: a guide link");
    }
}

/// A closed path of four curves whose node 0 is super-smooth and drawn at (`x`, 0); the outline passes it at (`x` + `gap`, 0).
fn loop_at(x: f64, gap: f64) -> Path {
    let points = [
        (0.0, 0.0),
        (110.0 + 2.0 * gap, 0.0),
        (400.0, 110.0),
        (400.0, 200.0),
        (400.0, 300.0),
        (111.0, 420.0),
        (0.0, 420.0),
        (-110.0, 420.0),
        (-200.0, 300.0),
        (-200.0, 200.0),
        (-200.0, 110.0),
        (-110.0, 0.0),
    ];
    let kind = |i: usize| if i.is_multiple_of(3) { NodeKind::Curve } else { NodeKind::OffCurve };
    let mut nodes: Vec<Node> = points.iter().enumerate().map(|(i, &(px, y))| Node::new(px + x, y, kind(i))).collect();
    nodes[0].set_super_smooth(true);
    Path::new(true, nodes)
}

/// `path`, a [`loop_at`], with a node on the curve between its nodes 3 and 6.
fn with_a_node_between(path: &Path) -> Path {
    let at = |i: usize| path.nodes[i].point();
    let (a, b) = CubicBez::new(at(3), at(4), at(5), at(6)).subdivide();
    let mut out = path.clone();
    let node = |p: Point, kind| Node::new(p.x, p.y, kind);
    let (off, on) = (NodeKind::OffCurve, NodeKind::Curve);
    drop(out.nodes.splice(4..6, [node(a.p1, off), node(a.p2, off), node(a.p3, on), node(b.p1, off), node(b.p2, off)]));
    out
}

/// However close the two places of a super-smooth node are, an edit that turns, reverses, reorders or splits paths leaves every
/// reference on its own node, in the marked path and in the others.
#[test]
fn every_node_is_found_again_beside_a_super_smooth_one() {
    for gap in [0.0, 1e-4, 0.2, 0.5, 0.7, 60.0] {
        let p = loop_at(0.0, gap);
        let place = p.effective_place(0).unwrap();
        assert!((place.x - gap).abs() < 1e-6 && place.y.abs() < 1e-6, "{gap}: {place:?}");
        let marked = loop_at(1000.0, gap);
        let mut ordinary = marked.clone();
        ordinary.nodes[0].set_super_smooth(false);
        let turned = |path: &Path| {
            let mut out = path.clone();
            out.nodes.rotate_left(3);
            out
        };
        let reversed = |path: &Path| {
            let mut out = path.clone();
            out.nodes.reverse();
            out
        };
        let mut rounded = with_a_node_between(&p.settled());
        rounded.nodes.iter_mut().for_each(|n| (n.x, n.y) = (n.x.round(), n.y.round()));
        for q in [&marked, &ordinary] {
            // Where a node of the two paths is after the edit.
            type Row = (&'static str, Vec<Path>, fn((usize, usize)) -> (usize, usize));
            let table: Vec<Row> = vec![
                ("turned", vec![turned(&p), q.clone()], |(path, i)| (path, if path == 0 { (i + 9) % 12 } else { i })),
                ("reversed", vec![reversed(&p), q.clone()], |(path, i)| (path, if path == 0 { 11 - i } else { i })),
                ("the outline, turned", vec![turned(&p.resolved()), q.clone()], |(path, i)| (path, if path == 0 { (i + 9) % 12 } else { i })),
                ("another path turned", vec![p.clone(), turned(q)], |(path, i)| (path, if path == 1 { (i + 9) % 12 } else { i })),
                ("changed places", vec![q.clone(), p.clone()], |(path, i)| (1 - path, i)),
                ("a path before them", vec![loop_at(3000.0, gap), p.clone(), q.clone()], |(path, i)| (path + 1, i)),
                ("split as drawn", vec![with_a_node_between(&p), q.clone()], |(path, i)| (path, if path == 0 && i >= 6 { i + 3 } else { i })),
                ("split as settled", vec![with_a_node_between(&p.settled()), q.clone()], |(path, i)| {
                    (path, if path == 0 && i >= 6 { i + 3 } else { i })
                }),
                ("split and rounded", vec![rounded.clone(), q.clone()], |(path, i)| (path, if path == 0 && i >= 6 { i + 3 } else { i })),
                ("left alone", vec![p.clone(), q.clone()], |at| at),
            ];
            for (what, made, now) in table {
                let (mut was, mut is) = (Layer::new("m01", 600.0), Layer::new("m01", 600.0));
                was.shapes = [&p, q].into_iter().map(|p| Shape::Path(p.clone())).collect();
                is.shapes = made.into_iter().map(Shape::Path).collect();
                let wanted: Vec<(usize, usize)> = (0..2).flat_map(|path| (0..12).step_by(3).map(move |i| (path, i))).collect();
                let kept = Kept::worked_out(&was, &is);
                for &at in &wanted {
                    let to = now(at);
                    let there = kept.node(LayerSide::Foreground, at.0, at.1).map(|(_, path, node)| (path, node));
                    assert_eq!(there, Some(to), "{what}, gap {gap}, node {at:?}");
                }
            }
        }
    }
}
