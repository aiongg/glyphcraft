//! Behaviour tests of the display aids as data.

use glyphcraft_geom::BezPath;
use glyphcraft_model::{Anchor, Layer, Node, NodeKind, Path, Shape};

use super::*;

const K: f64 = 0.552_284_749_8 * 100.0;

fn on(x: f64, y: f64) -> Node {
    Node::new(x, y, NodeKind::Line)
}

fn off(x: f64, y: f64) -> Node {
    Node::new(x, y, NodeKind::OffCurve)
}

fn curve(x: f64, y: f64) -> Node {
    Node::new(x, y, NodeKind::Curve)
}

/// An open quarter circle of radius 100 from (100,0) to (0,100).
fn quarter() -> Path {
    Path::new(false, vec![on(100.0, 0.0), off(100.0, K), off(K, 100.0), curve(0.0, 100.0)])
}

fn layer_of(paths: Vec<Path>) -> Layer {
    let mut layer = Layer::new("m01", 600.0);
    layer.shapes = paths.into_iter().map(Shape::Path).collect();
    layer
}

fn aids(layer: &Layer, set: &AidSet) -> Vec<Aid> {
    layer_aids(layer, &[], &BezPath::new(), layer.width, set)
}

#[test]
fn the_tunni_point_of_a_symmetric_quarter_circle_is_the_corner_of_its_box() {
    let found = aids(&layer_of(vec![quarter()]), &AidSet { tunni: true, ..AidSet::default() });
    let [Aid::Tunni { from, to, point: Some(p), .. }] = found.as_slice() else { panic!("{found:?}") };
    assert_eq!((from.x, to.y), (100.0, 100.0));
    assert!((p.x - 100.0).abs() < 1e-9 && (p.y - 100.0).abs() < 1e-9, "{p:?}");
}

#[test]
fn curvature_is_constant_on_a_circle_arc_and_steps_where_a_line_joins_it() {
    let arc = quarter();
    // The arc continues into a line along its end tangent (the circle's tangent at (0,100) is horizontal).
    let mut nodes = arc.nodes.clone();
    nodes.push(on(-50.0, 100.0));
    let layer = layer_of(vec![Path::new(false, nodes)]);
    let found = aids(&layer, &AidSet { comb: Some(None), ..AidSet::default() });
    let [Aid::Comb { teeth, steps, .. }] = found.as_slice() else { panic!("{found:?}") };
    assert_eq!(teeth.len(), COMB_SAMPLES + 1, "the line has no teeth");
    for t in teeth {
        assert!((t.curvature - 0.01).abs() < 3e-4, "{t:?}");
        // The tooth's length is curvature times the scale, and it points away from the centre (the origin).
        let len = (t.tip - t.on).hypot();
        assert!((len - t.curvature.abs() * DEFAULT_COMB_SCALE).abs() < 1e-6);
        assert!(t.tip.to_vec2().hypot() > t.on.to_vec2().hypot());
    }
    let [step] = steps.as_slice() else { panic!("{steps:?}") };
    assert!((step.before - 0.01).abs() < 3e-4 && step.after == 0.0, "{step:?}");
}

#[test]
fn a_corner_has_no_curvature_step() {
    let nodes = vec![on(100.0, 0.0), off(100.0, K), off(K, 100.0), curve(0.0, 100.0), on(0.0, 0.0)];
    let found = aids(&layer_of(vec![Path::new(false, nodes)]), &AidSet { comb: Some(Some(100.0)), ..AidSet::default() });
    let [Aid::Comb { steps, .. }] = found.as_slice() else { panic!("{found:?}") };
    assert!(steps.is_empty(), "{steps:?}");
}

#[test]
fn the_beam_measures_the_sidebearings_where_it_meets_the_outline() {
    let mut outline = BezPath::new();
    outline.move_to((50.0, 0.0));
    outline.line_to((50.0, 200.0));
    outline.line_to((450.0, 200.0));
    outline.line_to((450.0, 0.0));
    outline.close_path();
    assert_eq!(sidebearings_at(&outline, 500.0, 100.0), Some((50.0, 50.0)));
    assert_eq!(sidebearings_at(&outline, 500.0, 300.0), None);
}
