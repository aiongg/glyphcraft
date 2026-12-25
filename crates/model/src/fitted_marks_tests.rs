#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use glyphcraft_geom::{BezPath, PathEl};

use super::*;
use crate::attach::{Attachment, CapHint, SegmentHint, decompose_attachments};
use crate::corner::{CornerHint, decompose_corners};
use crate::{Font, Hint, Node, NodeKind};

/// Two curves that meet at the marked node 3, then lines through `corners`.
fn joint(closed: bool, points: [(f64, f64); 7], corners: &[(f64, f64)]) -> Path {
    let mut nodes: Vec<Node> =
        points.iter().enumerate().map(|(i, &(x, y))| Node::new(x, y, if i % 3 == 0 { NodeKind::Curve } else { NodeKind::OffCurve })).collect();
    nodes[0].kind = NodeKind::Line;
    nodes[3].smooth = true;
    nodes[3].set_super_smooth(true);
    nodes.extend(corners.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)));
    Path::new(closed, nodes)
}

/// A path from (0, 0) to (100, 0), for a cap, a segment component or a brush.
fn dip(closed: bool) -> Path {
    joint(closed, [(0.0, 0.0), (0.0, -50.0), (20.0, -80.0), (40.0, -80.0), (90.0, -80.0), (100.0, -50.0), (100.0, 0.0)], &[])
}

fn corner() -> Path {
    joint(false, [(0.0, 80.0), (-30.0, 80.0), (-60.0, 50.0), (-60.0, 40.0), (-60.0, 0.0), (-30.0, -20.0), (40.0, 0.0)], &[])
}

fn host() -> Path {
    let curves = [(-300.0, 300.0), (-300.0, 250.0), (-40.0, 0.0), (0.0, 0.0), (300.0, 0.0), (400.0, 60.0), (400.0, 400.0)];
    joint(true, curves, &[(600.0, 600.0), (-500.0, 600.0), (-500.0, -200.0)])
}

/// The hint of the `kind` that puts the glyph `_part` on file-order node `node` of the first path.
fn hint(kind: &str, node: usize) -> Hint {
    match kind {
        "corner" => CornerHint::new("_part", 0, node).to_hint(),
        "cap" => Attachment::Cap(CapHint::new("_part", 0, node)).to_hint(),
        "segment" => Attachment::Segment(SegmentHint::new("_part", 0, node)).to_hint(),
        _ => Attachment::Brush(SegmentHint::new("_part", 0, node)).to_hint(),
    }
}

/// `host` in the glyph `a` with `_part`, drawn as `part`, on file-order node `node`.
fn font(host: Path, part: Path, kind: &str, node: usize) -> Font {
    let mut font = Font::new("Marks");
    for (name, path) in [("a", host), ("_part", part)] {
        if font.glyph(name).is_none() {
            font.add_glyph(name, Vec::new(), 100.0).unwrap();
        }
        let mut g = font.glyph_mut(name).unwrap();
        let l = g.layer_mut("m01").unwrap();
        l.shapes = vec![Shape::Path(path)];
        l.info.hints = if name == "a" { vec![hint(kind, node)] } else { Vec::new() };
    }
    font
}

fn unmarked(path: &Path) -> Path {
    let mut out = path.clone();
    out.nodes.iter_mut().for_each(|n| n.set_super_smooth(false));
    out
}

fn close(a: &BezPath, b: &BezPath) -> bool {
    let points = |p: &BezPath| -> Vec<Point> {
        p.elements()
            .iter()
            .flat_map(|e| match *e {
                PathEl::MoveTo(p) | PathEl::LineTo(p) => vec![p],
                PathEl::QuadTo(a, p) => vec![a, p],
                PathEl::CurveTo(a, b, p) => vec![a, b, p],
                PathEl::ClosePath => Vec::new(),
            })
            .collect()
    };
    let (a, b) = (points(a), points(b));
    a.len() == b.len() && a.iter().zip(&b).all(|(p, q)| p.distance(*q) < 1e-6)
}

#[test]
fn a_fitted_glyph_and_its_host_are_read_where_their_outlines_pass() {
    for (kind, part) in [("corner", corner()), ("cap", dip(false)), ("segment", dip(false)), ("brush", dip(true))] {
        // On a line of the host, and for a corner, segment or brush on the marked node and its curve too.
        for node in [6, 2] {
            if kind == "cap" && node == 2 {
                continue;
            }
            let outline = |host: Path, part: Path| font(host, part, kind, node).outline("a", "m01").unwrap();
            let drawn = outline(host(), part.clone());
            assert!(close(&drawn, &outline(host().resolved().into_owned(), part.resolved().into_owned())), "{kind} on {node}");
            assert!(!close(&drawn, &outline(host(), unmarked(&part))), "{kind} on {node}: the used glyph counts");
            assert!(!close(&drawn, &outline(unmarked(&host()), part.clone())), "{kind} on {node}: the host counts");
        }
    }
}

/// Decomposing changes no outline. A mark stays where the fit left the handles of its node alone.
#[test]
fn decomposing_keeps_the_outline_and_the_marks_it_can() {
    // The kind, the file-order node it sits on, and whether the host's node is still marked.
    let table = [
        ("corner", 7, true),
        ("corner", 2, false),
        ("corner", 5, false),
        ("cap", 6, true),
        ("segment", 7, true),
        ("segment", 5, false),
        ("brush", 5, true),
    ];
    for (kind, node, stays) in table {
        let part = if kind == "corner" { corner() } else { dip(kind == "brush") };
        let mut font = font(host(), part, kind, node);
        let before = font.outline("a", "m01").unwrap();
        let layer = font.glyph("a").unwrap().layer("m01").unwrap().clone();
        let out =
            if kind == "corner" { decompose_corners(&font, &layer, &[0]).unwrap() } else { decompose_attachments(&font, &layer, &[0]).unwrap() };
        assert!(out.info.hints.is_empty(), "{kind} on {node}");
        let Shape::Path(path) = &out.shapes[0] else { panic!("a path") };
        let marked: Vec<Point> = path.nodes.iter().filter(|n| n.is_super_smooth()).map(Node::point).collect();
        // A brush leaves its host as it was drawn.
        let place = if kind == "brush" { Point::ZERO } else { host().effective_place(3).unwrap() };
        assert_eq!(marked, if stays { vec![place] } else { Vec::new() }, "{kind} on {node}");
        assert!(!out.shapes[1..].iter().any(|s| matches!(s, Shape::Path(p) if p.has_super_smooth())), "{kind} on {node}");
        *font.glyph_mut("a").unwrap().layer_mut("m01").unwrap() = out;
        assert!(close(&before, &font.outline("a", "m01").unwrap()), "{kind} on {node}: the outline stays");
    }
}

/// A mark that waits beside a line comes back to its own node, not to another one at the same place.
#[test]
fn a_waiting_mark_comes_back_to_its_own_node() {
    let node = |(x, y, kind): (f64, f64, NodeKind)| Node::new(x, y, kind);
    let (off, on, line) = (NodeKind::OffCurve, NodeKind::Curve, NodeKind::Line);
    let mut waiting = Path::new(true, [(0.0, 0.0, line), (100.0, 0.0, off), (200.0, 100.0, off), (200.0, 200.0, on)].map(node).to_vec());
    waiting.nodes[3].set_super_smooth(true);
    let other = Path::new(true, [(200.0, 200.0, line), (300.0, 200.0, line), (300.0, 300.0, line)].map(node).to_vec());
    let handle = Path::new(true, [(500.0, 0.0, line), (200.0, 200.0, off), (600.0, 100.0, off), (600.0, 0.0, on)].map(node).to_vec());
    let mut layer = Layer::new("m01", 600.0);
    layer.shapes = [&waiting, &other, &handle].map(|p| Shape::Path(p.clone())).to_vec();
    let before = layer.shapes.clone();
    let marks = Marks::take(&mut layer, BTreeSet::from([0, 1, 2]));
    assert!(!layer.shapes.iter().any(|s| matches!(s, Shape::Path(p) if p.has_super_smooth())));
    marks.put_back(&mut layer.shapes, &[0, 1, 2]);
    assert_eq!(layer.shapes, before);
}
