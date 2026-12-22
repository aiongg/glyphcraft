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

#[test]
fn display_aids_report_each_nodes_status_for_a_move() {
    let mut s = Session::with_document();
    let nodes = json!([
        {"x": 0, "y": 0},
        {"x": 40, "y": 40, "type": "offcurve"}, {"x": 80, "y": 80, "type": "offcurve"}, {"x": 120, "y": 120, "type": "curve", "smooth": true},
        {"x": 160, "y": 160, "type": "offcurve"}, {"x": 200, "y": 200, "type": "offcurve"}, {"x": 240, "y": 240, "type": "curve"},
    ]);
    s.execute("path.addPath", &json!({"glyph": "A", "closed": false, "nodes": nodes})).unwrap();
    let ask = |s: &mut Session, roles: Value| s.execute("layer.displayAids", &json!({"glyph": "A", "aids": [], "nudgeRoles": roles}));
    let status = |s: &mut Session| {
        let r = ask(s, json!({"points": [[0, 6]]})).unwrap();
        let list = r["aids"].as_array().unwrap().clone();
        assert!(list.iter().all(|a| a["kind"] == "nudgeRole"), "{r}");
        list.iter().map(|a| (a["node"].as_u64().unwrap(), a["role"].clone(), a["declared"].clone())).collect::<Vec<_>>()
    };
    let row = |node: u64, role: &str, declared: Value| (node, json!(role), declared);

    let plain = [row(0, "static", Value::Null), row(3, "static", Value::Null), row(6, "moved", Value::Null)];
    assert_eq!(status(&mut s), plain);
    s.execute("path.togglePowerNudge", &json!({"on": true})).unwrap();
    assert_eq!(status(&mut s)[1], row(3, "both", Value::Null));
    s.execute("path.setServantNode", &json!({"glyph": "A", "points": [[0, 3]], "axis": "x"})).unwrap();
    assert_eq!(status(&mut s)[1], row(3, "xServant", json!("x")));

    for bad in
        [json!({"points": [[0, 7]]}), json!({"points": [[1, 0]]}), json!({"points": [[0]]}), json!({"points": 1}), json!({"point": []}), json!(true)]
    {
        assert!(ask(&mut s, bad.clone()).is_err(), "{bad}");
    }
}
