//! `layer.displayAids` (H.draw.3): the aids of a layer as data.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Glyph, Layer, Node, NodeKind, Path, Shape};
use serde_json::{Value, json};

const K: f64 = 55.228_474_98;

fn quarter_glyph() -> Glyph {
    let mut g = Glyph::new("quarter");
    let mut l = Layer::new("m01", 300.0);
    l.id = "m01".into();
    let nodes = vec![
        Node::new(100.0, 0.0, NodeKind::Line),
        Node::new(100.0, K, NodeKind::OffCurve),
        Node::new(K, 100.0, NodeKind::OffCurve),
        Node::new(0.0, 100.0, NodeKind::Curve),
    ];
    l.shapes.push(Shape::Path(Path::new(false, nodes)));
    g.layers.push(l);
    g
}

fn aids(s: &mut Session, names: Value) -> Vec<Value> {
    let r = s.execute("layer.displayAids", &json!({"glyph": "quarter", "aids": names})).unwrap();
    r["aids"].as_array().unwrap().clone()
}

#[test]
fn display_aids_report_the_tunni_point_comb_and_indexes() {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        font.glyphs.push(quarter_glyph());
        Ok(())
    })
    .unwrap();

    let found = aids(&mut s, json!(["tunni", "curvature", "indexes.points"]));
    let tunni = found.iter().find(|a| a["kind"] == "tunni").unwrap();
    assert_eq!(tunni["point"], json!([100.0, 100.0]));
    let comb = found.iter().find(|a| a["kind"] == "comb").unwrap();
    assert_eq!(comb["teeth"].as_array().unwrap().len(), 17);
    assert!(comb["steps"].as_array().unwrap().is_empty());
    let points = found.iter().filter(|a| a["kind"] == "index").count();
    assert_eq!(points, 4);
}

#[test]
fn display_aids_refuse_an_unknown_aid_and_answer_nothing_unasked() {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        font.glyphs.push(quarter_glyph());
        Ok(())
    })
    .unwrap();
    assert!(s.execute("layer.displayAids", &json!({"glyph": "quarter", "aids": ["sparkle"]})).is_err());
    assert!(aids(&mut s, json!([])).is_empty());
}
