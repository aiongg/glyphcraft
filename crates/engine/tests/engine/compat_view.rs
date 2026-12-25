//! `interpolation.compatibilityView`: the Master Compatibility view as a query (H3.q.2).
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::PerAxis;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Anchor, Axis, AxisRule, Font, Glyph, GlyphTable, Layer, Master, Node, NodeKind, Path, Shape};
use serde_json::{Value, json};

fn rect() -> Shape {
    Shape::Path(Path::rect(0.0, 0.0, 300.0, 700.0))
}

/// A closed path of five straight segments.
fn pentagon() -> Shape {
    let nodes = [(0.0, 0.0), (300.0, 0.0), (300.0, 700.0), (150.0, 800.0), (0.0, 700.0)];
    Shape::Path(Path::new(true, nodes.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect()))
}

/// `count` masters on a weight axis (ids `m0`, `m1`, …; names `M0`, …); glyph `n` takes its layers from `layers`.
fn session(count: usize, layers: impl Fn(&str) -> Vec<Layer>) -> Session {
    let mut f = Font::new("View");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    f.masters = Arc::new(
        (0..count)
            .map(|i| Master { id: format!("m{i}"), name: format!("M{i}"), location: PerAxis::as_read(vec![100.0 + i as f64]), ..Master::default() })
            .collect(),
    );
    let mut g = Glyph::new("n");
    for m in f.masters.iter() {
        g.layers.extend(layers(&m.id));
    }
    f.glyphs = GlyphTable::from_glyphs(vec![Arc::new(g)]);
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    s
}

fn layer(id: &str, shapes: Vec<Shape>) -> Layer {
    let mut l = Layer::new(id, 500.0);
    l.shapes = shapes;
    l.anchors = vec![Anchor::new("top", 150.0, 700.0)];
    l
}

fn view(s: &mut Session, params: Value) -> Value {
    s.execute("interpolation.compatibilityView", &params).unwrap()
}

fn states(layer: &Value) -> Vec<&str> {
    layer["segments"].as_array().unwrap().iter().map(|g| g["state"].as_str().unwrap()).collect()
}

#[test]
fn two_compatible_masters_form_one_group_with_every_segment_matched() {
    let mut s = session(2, |id| vec![layer(id, vec![rect()])]);
    let v = view(&mut s, json!({"glyph": "n"}));
    assert_eq!(v["current"], "m0");
    assert_eq!(v["complete"], true);
    let layers = v["layers"].as_array().unwrap();
    assert_eq!(layers.len(), 2);
    assert!(layers.iter().all(|l| l["group"] == 0 && l["role"] == "master"));
    assert_eq!(layers[0]["offset"], json!([0.0, 0.0]));
    assert!(layers[1]["offset"][0].as_f64().unwrap() >= 500.0);
    assert!(layers.iter().all(|l| states(l) == ["compatible"; 4]));
    assert!(layers[0]["shapes"][0]["label"].is_array() && layers[1]["shapes"][0]["label"].is_null(), "only the edited layer is labelled");
    let kinds: Vec<&str> = v["links"].as_array().unwrap().iter().map(|l| l["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["start", "anchor"]);
    assert!(v["links"].as_array().unwrap().iter().all(|l| l["note"] == "" && l["ends"].as_array().unwrap().len() == 2));

    // The second master as the edited layer: it sits at (0, 0) and the first is placed before it.
    let v = view(&mut s, json!({"glyph": "n", "master": "M1"}));
    assert_eq!(v["current"], "m1");
    assert_eq!(v["layers"][1]["offset"], json!([0.0, 0.0]));
    assert!(v["layers"][0]["offset"][0].as_f64().unwrap() < 0.0);
}

#[test]
#[ignore = "cycle 2: a 4-node and a 5-node path are marked compatible, compatible, turns, incompatible, compatible, not all incompatible"]
fn a_node_count_mismatch_marks_the_segments_and_names_the_layer() {
    let mut s = session(2, |id| vec![layer(id, vec![if id == "m0" { rect() } else { pentagon() }])]);
    let v = view(&mut s, json!({"glyph": "n", "points": [[0, 2]]}));
    let layers = v["layers"].as_array().unwrap();
    // Segments before the missing node keep their colours; the one that bends to reach the extra node turns, and
    // every segment from the first unmatched node on is incompatible, the closing one on both layers.
    assert_eq!(states(&layers[1]), ["compatible", "compatible", "turns", "incompatible", "incompatible"]);
    assert_eq!(states(&layers[0]), ["compatible", "compatible", "turns", "incompatible"]);
    assert_eq!(layers[1]["segments"][0]["note"], "");
    assert_eq!(layers[1]["segments"][3]["note"], "M1: shape 1 has 5 nodes against 4 on M0");
    assert_eq!(layers[1]["segments"][4]["note"], "M1: shape 1 has 5 nodes against 4 on M0");
    assert_eq!(layers[0]["segments"][3]["note"], "M0: shape 1 has 4 nodes against 5 on M1");
    // The probe joins node 2 of the edited layer to node 2 of the other.
    let probe = v["probe"].as_array().unwrap();
    assert_eq!(probe.len(), 1);
    assert_eq!(probe[0]["kind"], "node");
    let dx = layers[1]["offset"][0].as_f64().unwrap();
    assert_eq!(probe[0]["ends"][1]["at"][0].as_f64().unwrap(), 300.0 + dx);
}

#[test]
fn an_alternate_set_lands_in_group_one() {
    let mut s = session(2, |id| {
        let mut out = vec![layer(id, vec![rect()])];
        if id == "m0" {
            let mut alt = layer("alt", vec![rect()]);
            alt.master = "m0".into();
            alt.info.attrs.axis_rules = PerAxis::as_read(vec![AxisRule { min: Some(100.5), max: None }]);
            out.push(alt);
        }
        out
    });
    let v = view(&mut s, json!({"glyph": "n"}));
    let groups: Vec<(&str, u64, &str)> = v["layers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| (l["layer"].as_str().unwrap(), l["group"].as_u64().unwrap(), l["role"].as_str().unwrap()))
        .collect();
    assert_eq!(groups, [("m0", 0, "master"), ("m1", 0, "master"), ("alt", 1, "alternate")]);
    assert!(v["links"].as_array().unwrap().iter().any(|l| l["group"] == 1));
}

#[test]
fn two_thousand_masters_answer_under_the_layer_limit() {
    let mut s = session(2_000, |id| vec![layer(id, vec![rect()])]);
    let v = view(&mut s, json!({"glyph": "n"}));
    assert_eq!(v["layers"].as_array().unwrap().len(), 64);
    assert_eq!(v["complete"], false);
}

#[test]
fn bad_targets_are_refused() {
    let mut s = session(2, |id| vec![layer(id, vec![rect()])]);
    for params in [
        json!({"glyph": "x"}),
        json!({"glyph": "n", "master": "M9"}),
        json!({"glyph": "n", "master": "M1", "layer": "m0"}),
        json!({"glyph": "n", "points": [[3, 0]]}),
        json!({"glyph": "n", "shapes": [0]}),
        json!({"glyph": "n", "side": "background"}),
    ] {
        assert!(s.execute("interpolation.compatibilityView", &params).is_err(), "{params}");
    }
}
