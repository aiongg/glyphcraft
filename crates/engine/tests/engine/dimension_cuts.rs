//! Dimension cuts: they stay on their strokes through edits and files, and measure across the stroke.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::plist::{Dict, Str, Value as PValue};
use glyphcraft_engine::model::{NodeId, Shape, metric};
use glyphcraft_testkit::{rect, temp_dir};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// A session with an `H` of these contours.
fn with_h(contours: &[Value]) -> Session {
    let mut s = Session::with_document();
    for nodes in contours {
        run(&mut s, "path.addPath", json!({"glyph": "H", "nodes": nodes}));
    }
    s
}

/// The cut of `H` with the field `key`.
fn cut(s: &mut Session, key: &str) -> Value {
    let out = run(s, "dimensions.getCuts", json!({}));
    let glyph = out["glyphs"].as_array().unwrap().iter().find(|g| g["glyph"] == "H").unwrap();
    glyph["cuts"].as_array().unwrap().iter().find(|c| c["key"] == key).unwrap_or_else(|| panic!("no {key} in {out}")).clone()
}

/// An `H` in one contour: stems 100 wide, a crossbar 80 thick.
fn one_contour() -> Value {
    let at = [[100, 0], [200, 0], [200, 300], [400, 300], [400, 0], [500, 0], [500, 700], [400, 700], [400, 380], [200, 380], [200, 700], [100, 700]];
    Value::Array(at.iter().map(|[x, y]| json!({"x": x, "y": y})).collect())
}

#[test]
fn a_cut_stays_on_its_stroke_through_edits_and_a_file() {
    let mut s = with_h(&[one_contour()]);
    run(&mut s, "dimensions.fillTargets", json!({}));
    // A node comes into an edge, the path is turned round, and then the stem gets wider than the cut's own thickness reaches.
    s.edit("node", |font| {
        let mut glyph = font.glyph_mut("H")?;
        let Some(Shape::Path(path)) = glyph.layers[0].shapes.get_mut(0) else { panic!("no path") };
        let mut node = path.nodes[1].clone();
        (node.y, node.id) = (100.0, NodeId::default());
        path.nodes.insert(2, node);
        path.nodes.reverse();
        Ok(())
    })
    .unwrap();
    s.edit("wider", |font| {
        let mut glyph = font.glyph_mut("H")?;
        let Some(Shape::Path(path)) = glyph.layers[0].shapes.get_mut(0) else { panic!("no path") };
        path.nodes.iter_mut().filter(|n| n.x == 200.0).for_each(|n| n.x = 290.0);
        Ok(())
    })
    .unwrap();
    assert_eq!(cut(&mut s, "HV")["thickness"], 190.0);
    let file = temp_dir("dimension-cuts").join("h.glyphs");
    run(&mut s, "file.saveAs", json!({"path": file}));
    let mut opened = Session::default();
    run(&mut opened, "file.open", json!({"path": file}));
    let (stem, bar) = (cut(&mut opened, "HV"), cut(&mut opened, "HH"));
    assert_eq!((&stem["thickness"], &stem["target"], &bar["thickness"]), (&json!(190.0), &json!(100.0), &json!(80.0)), "{stem} {bar}");
}

#[test]
fn a_deleted_stroke_gives_no_number_and_keeps_its_target() {
    let mut s = with_h(&[rect(100.0, 0.0, 200.0, 700.0), rect(400.0, 0.0, 500.0, 700.0), rect(150.0, 300.0, 450.0, 380.0)]);
    run(&mut s, "dimensions.fillTargets", json!({}));
    s.edit("crossbar", |font| {
        font.glyph_mut("H")?.layers[0].shapes.remove(2);
        Ok(())
    })
    .unwrap();
    let bar = cut(&mut s, "HH");
    assert_eq!((&bar["why"], bar.get("thickness"), &bar["target"]), (&json!("gone"), None, &json!(80.0)), "{bar}");
    assert!(bar["from"].is_array(), "the last place: {bar}");
}

#[test]
fn a_slanted_stroke_is_measured_at_right_angles() {
    let mut s = Session::with_document();
    let nodes = json!([{"x": 0, "y": 0}, {"x": 100, "y": 0}, {"x": 400, "y": 700}, {"x": 300, "y": 700}]);
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": nodes}));
    let out = run(&mut s, "dimensions.addCut", json!({"glyph": "A", "from": [-50, 350], "to": [500, 350]}));
    // 100 along the baseline, times the sine of the stem's angle: 700 / √(300² + 700²).
    let expected = 100.0 * 700.0 / 300.0f64.hypot(700.0);
    assert!((out["thickness"].as_f64().unwrap() - expected).abs() < 0.01, "{out}");
}

/// The first cuts of a sans n, t and v at 20°: the v starts with a thin stroke that comes to a point beside its stem.
#[test]
fn the_first_cuts_of_an_italic_are_on_its_strokes() {
    let lean = 20f64.to_radians().tan();
    let mut s = Session::with_document();
    s.edit("angle", |font| {
        let master = font.masters[0].id.clone();
        font.set_metric_pos(&master, metric::ITALIC_ANGLE, 20.0)?;
        Ok(())
    })
    .unwrap();
    let letters: [(&str, &[&[[f64; 2]]]); 3] = [
        (
            "n",
            &[
                &[[100.0, 0.0], [200.0, 0.0], [200.0, 500.0], [100.0, 500.0]],
                &[[200.0, 200.0], [320.0, 420.0], [400.0, 420.0], [400.0, 0.0], [500.0, 0.0], [500.0, 500.0], [300.0, 500.0], [200.0, 300.0]],
            ],
        ),
        ("t", &[&[[100.0, 0.0], [200.0, 0.0], [200.0, 700.0], [100.0, 700.0]], &[[0.0, 420.0], [400.0, 420.0], [400.0, 500.0], [0.0, 500.0]]]),
        (
            "v",
            &[&[
                [0.0, 295.0],
                [12.0, 290.0],
                [100.0, 450.0],
                [100.0, 0.0],
                [480.0, 0.0],
                [480.0, 500.0],
                [400.0, 500.0],
                [400.0, 80.0],
                [200.0, 80.0],
                [200.0, 500.0],
                [0.0, 500.0],
            ]],
        ),
    ];
    for (glyph, contours) in letters {
        for contour in contours {
            let nodes: Vec<Value> = contour.iter().map(|[x, y]| json!({"x": x + y * lean, "y": y})).collect();
            run(&mut s, "path.addPath", json!({"glyph": glyph, "nodes": nodes}));
        }
    }
    let out = run(&mut s, "dimensions.getCuts", json!({}));
    let upright = 20f64.to_radians().cos();
    for (glyph, expected) in [("n", [100.0 * upright, 80.0]), ("t", [100.0 * upright, 80.0]), ("v", [100.0 * upright, 80.0 * upright])] {
        let cuts = out["glyphs"].as_array().unwrap().iter().find(|g| g["glyph"] == glyph).unwrap()["cuts"].as_array().unwrap();
        // The nodes stand on whole units, so the slanted strokes are not quite as thick as they are given above.
        let found: Vec<f64> = cuts.iter().filter_map(|c| c["thickness"].as_f64()).collect();
        assert!(found.len() == 2 && found.iter().zip(expected).all(|(a, b)| (a - b).abs() < 0.5), "{glyph}: {found:?}, not {expected:?}");
    }
}

#[test]
fn numbers_of_the_reference_apps_file_stay() {
    let mut s = with_h(&[one_contour()]);
    s.edit("as the file has them", |font| {
        let mut values = Dict::new();
        values.insert("HV", PValue::String(Str::new("96")));
        values.insert("zz", PValue::String(Str::new("7")));
        let mut all = Dict::new();
        all.insert("m01", PValue::Dict(values));
        Arc::make_mut(&mut font.info).user_data.0.insert("GSDimensionPlugin.Dimensions", PValue::Dict(all));
        Ok(())
    })
    .unwrap();
    assert_eq!(cut(&mut s, "HV")["target"], 96.0);
    let id = cut(&mut s, "HH")["id"].clone();
    run(&mut s, "dimensions.setTarget", json!({"glyph": "H", "cut": id, "value": 84}));
    let values = run(&mut s, "dimensions.getValues", json!({}))["values"].clone();
    assert_eq!(values, json!({"HV": 96.0, "zz": 7.0, "HH": 84.0}));
}
