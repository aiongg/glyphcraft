#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use glyphcraft_model::AxisRule;

use super::*;
use crate::compat::{MasterPairs, check_glyph};
use crate::sources::tests::{glyph, layer, two_masters};

use NodeKind::{Curve, Line, OffCurve, QCurve};

fn path(closed: bool, nodes: &[(f64, f64, NodeKind)]) -> Shape {
    Shape::Path(Path::new(closed, nodes.iter().map(|&(x, y, kind)| Node::new(x, y, kind)).collect()))
}

/// The nodes of the first shape of layer `l` of glyph `g`.
fn nodes(font: &Font, l: usize) -> Vec<(f64, f64, NodeKind)> {
    let Shape::Path(p) = &font.glyph("a").unwrap().layers[l].shapes[0] else { return Vec::new() };
    p.nodes.iter().map(|n| (n.x, n.y, n.kind)).collect()
}

fn repaired(font: &Font) -> Option<(Font, Vec<Repair>)> {
    lines_to_curves(font, &Designspace::new(font).unwrap())
}

fn compatible(font: &Font) -> bool {
    let designspace = Designspace::new(font).unwrap();
    let scope = MasterPairs { masters: vec!["thin".into(), "black".into()], indicators: true };
    check_glyph(font, &GlyphSources::of(font, &designspace, "a").unwrap(), &scope).ok
}

fn pair(thin: Shape, black: Shape) -> Font {
    two_masters(vec![glyph("a", vec![layer("thin", "thin", vec![thin]), layer("black", "black", vec![black])])])
}

const SQUARE: [(f64, f64, NodeKind); 3] = [(0.0, 0.0, Line), (300.0, 0.0, Line), (300.0, 600.0, Line)];

#[test]
fn a_line_takes_the_kind_and_the_node_places_of_the_other_curve() {
    // Each curve in Black, and where Thin's line gets its handles. The first on-curve node's
    // curve can have its handles at the end of the list, at its start, or on both sides.
    type Nodes = Vec<(f64, f64, NodeKind)>;
    let off = |x: f64, y: f64| (x, y, OffCurve);
    let cases: Vec<(Nodes, Nodes)> = vec![
        (
            vec![(0.0, 0.0, Line), off(100.0, -50.0), off(200.0, -50.0), (400.0, 0.0, Curve), (400.0, 600.0, Line)],
            vec![(0.0, 0.0, Line), off(100.0, 0.0), off(200.0, 0.0), (300.0, 0.0, Curve), (300.0, 600.0, Line)],
        ),
        (
            vec![(0.0, 0.0, Curve), (400.0, 0.0, Line), (400.0, 600.0, Line), off(300.0, 500.0), off(50.0, 100.0)],
            vec![(0.0, 0.0, Curve), (300.0, 0.0, Line), (300.0, 600.0, Line), off(200.0, 400.0), off(100.0, 200.0)],
        ),
        (
            vec![off(300.0, 500.0), off(50.0, 100.0), (0.0, 0.0, Curve), (400.0, 0.0, Line), (400.0, 600.0, Line)],
            vec![off(200.0, 400.0), off(100.0, 200.0), (0.0, 0.0, Curve), (300.0, 0.0, Line), (300.0, 600.0, Line)],
        ),
        (
            vec![off(50.0, 100.0), (0.0, 0.0, Curve), (400.0, 0.0, Line), (400.0, 600.0, Line), off(300.0, 500.0)],
            vec![off(100.0, 200.0), (0.0, 0.0, Curve), (300.0, 0.0, Line), (300.0, 600.0, Line), off(200.0, 400.0)],
        ),
        (
            vec![(0.0, 0.0, Line), off(100.0, -50.0), (400.0, 0.0, QCurve), (400.0, 600.0, Line)],
            vec![(0.0, 0.0, Line), off(150.0, 0.0), (300.0, 0.0, QCurve), (300.0, 600.0, Line)],
        ),
        (
            vec![(0.0, 0.0, Line), (400.0, 0.0, Line), off(450.0, 100.0), off(450.0, 300.0), off(420.0, 500.0), (400.0, 600.0, QCurve)],
            vec![(0.0, 0.0, Line), (300.0, 0.0, Line), off(300.0, 100.0), off(300.0, 300.0), off(300.0, 500.0), (300.0, 600.0, QCurve)],
        ),
    ];
    for (black, want) in cases {
        let font = pair(path(true, &SQUARE), path(true, &black));
        assert!(!compatible(&font), "{black:?}");
        let (fixed, repairs) = repaired(&font).unwrap();
        let got = nodes(&fixed, 0);
        let near = got.len() == want.len() && got.iter().zip(&want).all(|(a, b)| (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9 && a.2 == b.2);
        assert!(near, "{black:?}: {got:?}");
        assert!(compatible(&fixed), "{black:?}");
        assert_eq!(nodes(&fixed, 1), black, "the curve is left as it is");
        assert_eq!(repairs, [Repair { glyph: "a".into(), layer: "thin".into(), shape: 0, lines: 1 }]);
    }
}

#[test]
fn both_masters_can_have_lines_to_repair() {
    let off = |x: f64, y: f64| (x, y, OffCurve);
    let thin = [(0.0, 0.0, Line), off(90.0, 9.0), off(210.0, 9.0), (300.0, 0.0, Curve), (300.0, 600.0, Line)];
    let black = [(0.0, 0.0, Line), (300.0, 0.0, Line), off(330.0, 200.0), off(330.0, 400.0), (300.0, 600.0, Curve)];
    let font = pair(path(true, &thin), path(true, &black));
    let (fixed, repairs) = repaired(&font).unwrap();
    assert!(compatible(&fixed));
    assert_eq!(repairs.iter().map(|r| (r.layer.as_str(), r.lines)).collect::<Vec<_>>(), [("thin", 1), ("black", 1)]);
    assert_eq!(repairs[0].describe(&font), "glyph `a`, layer Thin: 1 line of shape 0 became curves, as other layers have them");
}

#[test]
fn differences_a_line_cannot_explain_are_left() {
    let off = |x: f64, y: f64| (x, y, OffCurve);
    let curved = [(0.0, 0.0, Line), off(100.0, -50.0), off(200.0, -50.0), (300.0, 0.0, Curve), (300.0, 600.0, Line)];
    let quadratic = [(0.0, 0.0, Line), off(100.0, -50.0), (300.0, 0.0, QCurve), (300.0, 600.0, Line)];
    // A curve node without its handles is no curve to copy.
    let broken = [(0.0, 0.0, Line), (300.0, 0.0, Curve), (300.0, 600.0, Line)];
    for (thin, black) in [
        (path(true, &SQUARE), path(true, &curved[..4])),
        (path(true, &SQUARE), path(false, &curved)),
        (path(true, &curved), path(true, &quadratic)),
        (path(true, &SQUARE), path(true, &broken)),
        (path(true, &SQUARE), path(true, &SQUARE)),
    ] {
        assert!(repaired(&pair(thin.clone(), black.clone())).is_none(), "{thin:?} {black:?}");
    }
    // The first node of an open path ends no segment.
    let open = pair(path(false, &SQUARE), path(false, &curved));
    let (fixed, _) = repaired(&open).unwrap();
    assert!(compatible(&fixed));
}

/// The alternate set has its own layer for Black only and takes Thin's main layer, so the curve in
/// it reaches Thin, and from there Black's main layer.
#[test]
fn a_repair_reaches_every_set_a_master_layer_stands_in() {
    let off = |x: f64, y: f64| (x, y, OffCurve);
    let curved = [(0.0, 0.0, Line), off(100.0, -50.0), off(200.0, -50.0), (400.0, 0.0, Curve), (400.0, 600.0, Line)];
    let mut alternate = layer("black", "alt", vec![path(true, &curved)]);
    alternate.info.attrs.axis_rules = glyphcraft_model::PerAxis::as_read(vec![AxisRule { min: Some(600.0), max: None }]);
    let layers = vec![layer("thin", "thin", vec![path(true, &SQUARE)]), layer("black", "black", vec![path(true, &SQUARE)]), alternate];
    let font = two_masters(vec![glyph("a", layers)]);
    let (fixed, repairs) = repaired(&font).unwrap();
    assert!(compatible(&fixed));
    assert_eq!(repairs.iter().map(|r| r.layer.as_str()).collect::<Vec<_>>(), ["thin", "black"]);
}

/// A mark that did nothing beside a line does nothing beside the curve made of it; other layers keep theirs.
#[test]
fn a_super_smooth_node_beside_a_line_stays_where_it_was() {
    let joint = |line: bool| {
        let handles = if line { Vec::new() } else { vec![(-300.0, 250.0, OffCurve), (-40.0, 0.0, OffCurve)] };
        let end = [(300.0, 0.0, OffCurve), (400.0, 60.0, OffCurve), (400.0, 400.0, Curve), (0.0, 600.0, Line)];
        let mut nodes = vec![(-300.0, 300.0, Line)];
        nodes.extend(handles);
        nodes.push((0.0, 0.0, if line { Line } else { Curve }));
        nodes.extend(end);
        let Shape::Path(mut p) = path(true, &nodes) else { panic!("a path") };
        let node = p.nodes.iter().position(|n| (n.x, n.y) == (0.0, 0.0)).unwrap();
        p.nodes[node].set_super_smooth(true);
        Shape::Path(p)
    };
    let font = pair(joint(true), joint(false));
    let (fixed, _) = repaired(&font).unwrap();
    assert!(compatible(&fixed));
    let of = |font: &Font, l: usize| {
        let Shape::Path(p) = &font.glyph("a").unwrap().layers[l].shapes[0] else { panic!("a path") };
        p.clone()
    };
    let thin = of(&fixed, 0);
    assert_eq!((thin.nodes[3].point(), thin.has_super_smooth()), (Point::new(0.0, 0.0), false));
    // As before, the outline passes the node there.
    assert_eq!(thin.to_bez().unwrap(), thin.to_drawn_bez().unwrap());
    assert_eq!(of(&fixed, 1), of(&font, 1));
}
