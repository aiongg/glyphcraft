//! Kinks between the drawings: `interpolation.kinks` and `interpolation.repairKinks`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::{EngineError, Session};
use glyphcraft_model::{Axis, Font, Glyph, GlyphTable, Layer, Master, Node, NodeKind, Path, PerAxis, Shape};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn refused(s: &mut Session, id: &str, p: Value) -> String {
    match s.execute(id, &p) {
        Err(EngineError::BadParams { message, .. }) => message,
        other => panic!("{id} {p}: expected a refusal, got {other:?}"),
    }
}

/// A bow with its top at (200, 300), node 3, with the handles `before` and `after` it.
fn bow(foot: [(f64, f64); 2], before: (f64, f64), after: (f64, f64), end: [(f64, f64); 2]) -> Shape {
    use NodeKind::{Curve, Line, OffCurve};
    let list = [
        (foot[0], Line),
        (foot[1], OffCurve),
        (before, OffCurve),
        ((200.0, 300.0), Curve),
        (after, OffCurve),
        (end[0], OffCurve),
        (end[1], Curve),
        ((200.0, 0.0), Line),
    ];
    let mut nodes: Vec<Node> = list.into_iter().map(|((x, y), kind)| Node::new(x, y, kind)).collect();
    nodes[3].smooth = true;
    Shape::Path(Path::new(true, nodes))
}

/// Light (100) and Bold (900). The top of each bow lies flat in Light and climbs by 40 degrees in Bold. In `even` it
/// divides its handles alike in both, in `slight` it turns by 5 degrees in between, in `kinked` by 7, in `far` by 21.
fn session() -> Session {
    let mut f = Font::new("Kinks");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    let template = f.masters[0].clone();
    f.masters = Arc::new(vec![
        Master { id: "light".into(), name: "Light".into(), location: PerAxis::as_read(vec![100.0]), ..template.clone() },
        Master { id: "bold".into(), name: "Bold".into(), location: PerAxis::as_read(vec![900.0]), ..template },
    ]);
    let glyph = |name: &str, light: [(f64, f64); 2], bold: [(f64, f64); 2]| {
        let mut g = Glyph::new(name);
        let shapes = [
            ("light", bow([(0.0, 100.0), (0.0, 220.0)], light[0], light[1], [(400.0, 220.0), (400.0, 100.0)])),
            ("bold", bow([(100.0, 100.0), (110.0, 200.0)], bold[0], bold[1], [(340.0, 380.0), (420.0, 250.0)])),
        ];
        for (id, shape) in shapes {
            let mut layer = Layer::new(id, 500.0);
            layer.shapes = vec![shape];
            g.layers.push(layer);
        }
        Arc::new(g)
    };
    f.glyphs = GlyphTable::from_glyphs(vec![
        glyph("even", [(140.0, 300.0), (260.0, 300.0)], [(154.0, 261.0), (246.0, 339.0)]),
        glyph("slight", [(134.0, 300.0), (254.0, 300.0)], [(160.0, 267.0), (252.0, 343.0)]),
        glyph("kinked", [(130.0, 300.0), (250.0, 300.0)], [(162.0, 268.0), (253.0, 345.0)]),
        glyph("far", [(110.0, 300.0), (230.0, 300.0)], [(177.0, 281.0), (269.0, 358.0)]),
    ]);
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    s
}

fn found(s: &mut Session, p: Value) -> Vec<(String, Value)> {
    let out = run(s, "interpolation.kinks", p);
    let glyphs = out["glyphs"].as_array().unwrap().iter();
    glyphs.map(|g| (g["glyph"].as_str().unwrap().to_string(), g["kinks"].clone())).collect()
}

#[test]
fn a_point_smooth_in_every_drawing_is_found_where_it_breaks() {
    let mut s = session();
    let all = found(&mut s, json!({}));
    assert_eq!(all.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(), ["kinked", "far"]);
    let kink = &all[0].1[0];
    assert_eq!((all[0].1.as_array().unwrap().len(), &kink["shape"], &kink["node"]), (1, &json!(0), &json!(3)));
    assert_eq!(kink["layers"], json!(["light", "bold"]));
    let (angle, at) = (kink["angle"].as_f64().unwrap(), kink["location"]["wght"].as_f64().unwrap());
    assert!((6.0..8.0).contains(&angle) && (400.0..600.0).contains(&at), "{kink}");
    assert!(kink.get("repair").is_none(), "nobody asked");
}

#[test]
fn a_small_kink_is_repaired_in_every_drawing_and_a_large_one_only_shown() {
    let mut s = session();
    let told = found(&mut s, json!({"repair": true}));
    let moved = told[0].1[0]["repair"]["moved"].as_f64().unwrap();
    assert!(moved > 0.0 && moved <= 2.0, "{moved}");
    assert_eq!(told[1].1[0]["repair"], Value::Null);

    let undo = s.active().unwrap().history.undo.len();
    let out = run(&mut s, "interpolation.repairKinks", json!({"glyph": "kinked"}));
    assert_eq!((&out["repaired"][0]["node"], &out["repaired"][0]["moved"], &out["left"]), (&json!(3), &json!(moved), &json!([])));
    assert_eq!(s.active().unwrap().history.undo.len(), undo + 1);
    assert!(found(&mut s, json!({"glyphs": ["kinked"]})).is_empty());

    assert!(refused(&mut s, "interpolation.repairKinks", json!({"glyph": "far", "point": [0, 3]})).contains("without moving"));
    let left = run(&mut s, "interpolation.repairKinks", json!({"glyph": "far"}));
    assert_eq!((&left["repaired"], &left["left"]), (&json!([]), &json!([{"shape": 0, "node": 3}])));
    assert_eq!(s.active().unwrap().history.undo.len(), undo + 1, "nothing changed");
    // Whoever allows more gets it.
    run(&mut s, "interpolation.repairKinks", json!({"glyph": "far", "point": [0, 3], "limit": 10}));
    assert!(found(&mut s, json!({})).is_empty());
}

#[test]
fn what_cannot_be_repaired_is_said_and_changes_nothing() {
    let mut s = session();
    let before = s.font().unwrap().clone();
    let mut no = |p: Value| refused(&mut s, "interpolation.repairKinks", p);
    assert!(no(json!({"glyph": "even", "point": [0, 3]})).contains("does not kink"));
    assert!(no(json!({"glyph": "kinked", "point": [7, 99]})).contains("does not kink"));
    assert!(no(json!({"glyph": "kinked", "point": [0]})).contains("two indices"));
    assert!(no(json!({"glyph": "kinked", "limit": 500})).contains("`limit`"));
    assert!(s.font().unwrap().same_as(&before));
    // A locked node and locked handles leave nothing to change.
    s.edit("lock", |font| {
        for layer in &mut font.glyph_mut("kinked")?.layers {
            let Some(Shape::Path(path)) = layer.shapes.first_mut() else { continue };
            path.nodes.iter_mut().for_each(|n| n.locked = true);
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(found(&mut s, json!({"glyphs": ["kinked"], "repair": true}))[0].1[0]["repair"], Value::Null);
    // Drawings that do not match have no kinks to tell of.
    s.edit("other points", |font| {
        if let Some(layer) = font.glyph_mut("far")?.layers.last_mut() {
            layer.shapes.clear();
        }
        Ok(())
    })
    .unwrap();
    assert!(found(&mut s, json!({"glyphs": ["far"]})).is_empty());
    assert!(refused(&mut s, "interpolation.repairKinks", json!({"glyph": "far"})).contains("do not match"));
}
