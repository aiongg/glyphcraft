//! `matchLayers` of the attachment commands, mirroring corners and caps in place, and Select All
//! reaching the attachments.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::selection_targets::selection_targets;
use glyphcraft_engine::{Session, find_command};
use glyphcraft_model::attach::{Attachment, CapHint, attachment};
use glyphcraft_model::corner::{CornerAlignment, corner_hint};
use glyphcraft_model::{Anchor, Axis, Font, Glyph, GlyphTable, Hint, Layer, Master, Node, NodeKind, Path, PerAxis, Shape};
use glyphcraft_testkit::snapshot;
use glyphcraft_tools::selection::select_all;
use glyphcraft_tools::{Scene, Selection};
use serde_json::{Map, Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn run_err(s: &mut Session, id: &str, p: Value) -> String {
    let before = snapshot(s);
    let e = s.execute(id, &p).err().unwrap_or_else(|| panic!("{id} {p} succeeded")).to_string();
    assert_eq!(snapshot(s), before, "{id} {p} failed but changed the session");
    e
}

fn lines(closed: bool, points: &[(f64, f64)]) -> Shape {
    Shape::Path(Path::new(closed, points.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect()))
}

const MASTERS: [&str; 3] = ["thin", "regular", "black"];

fn glyph(name: &str, width: f64, anchors: &[(&str, f64)], shapes: impl Fn(&str) -> Vec<Shape>) -> Arc<Glyph> {
    let mut g = Glyph::new(name);
    g.layers = MASTERS
        .iter()
        .map(|&m| {
            let mut l = Layer::new(m, width);
            l.id = m.into();
            l.shapes = shapes(m);
            l.anchors = anchors.iter().map(|&(a, x)| Anchor::new(a, x, 0.0)).collect();
            l
        })
        .collect();
    Arc::new(g)
}

/// Thin, Regular and Black. `h` is a rectangle, 80 units wide on Thin and 200 on Black, and a
/// pentagon on Regular, so Regular never matches.
fn session() -> Session {
    let mut f = Font::new("Attached");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    let master = |id: &str, w: f64| Master { id: id.into(), name: id.to_uppercase(), location: PerAxis::as_read(vec![w]), ..Master::default() };
    f.masters = Arc::new(vec![master("thin", 100.0), master("regular", 400.0), master("black", 900.0)]);
    let cap = |_: &str| vec![lines(false, &[(0.0, 20.0), (-40.0, -30.0), (100.0, -30.0), (100.0, 20.0)])];
    let wave = |_: &str| vec![lines(false, &[(0.0, 0.0), (100.0, 30.0), (200.0, 0.0)])];
    let bar = |_: &str| vec![lines(true, &[(0.0, -10.0), (100.0, -10.0), (100.0, 10.0), (0.0, 10.0)])];
    let corner = |_: &str| vec![lines(false, &[(0.0, 50.0), (-50.0, 50.0), (-50.0, 0.0), (25.0, 0.0)])];
    let host = |m: &str| match m {
        "thin" => vec![lines(true, &[(0.0, 0.0), (80.0, 0.0), (80.0, 500.0), (0.0, 500.0)])],
        "black" => vec![lines(true, &[(0.0, 0.0), (200.0, 0.0), (200.0, 500.0), (0.0, 500.0)])],
        _ => vec![lines(true, &[(0.0, 0.0), (120.0, 0.0), (120.0, 500.0), (60.0, 520.0), (0.0, 500.0)])],
    };
    let ends: &[(&str, f64)] = &[("start", 0.0), ("end", 200.0)];
    f.glyphs = GlyphTable::from_glyphs(vec![
        glyph("h", 300.0, &[("top", 40.0)], host),
        glyph("_cap.flag", 100.0, &[("origin", 0.0)], cap),
        glyph("_cap.dot", 100.0, &[("origin", 0.0)], cap),
        glyph("_segment.wave", 200.0, ends, wave),
        glyph("_segment.peak", 200.0, ends, wave),
        glyph("_brush.bar", 100.0, &[("start", 0.0), ("end", 100.0)], bar),
        glyph("_brush.rod", 100.0, &[("start", 0.0), ("end", 100.0)], bar),
        glyph("_corner.one", 0.0, &[], corner),
    ]);
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    s
}

fn hints(s: &Session, layer: &str) -> Vec<Hint> {
    s.font().unwrap().glyph("h").unwrap().layer(layer).unwrap().info.hints.clone()
}

fn caps(s: &Session, layer: &str) -> Vec<CapHint> {
    hints(s, layer)
        .iter()
        .filter_map(|h| match attachment(h) {
            Ok(Some(Attachment::Cap(c))) => Some(c),
            _ => None,
        })
        .collect()
}

/// The glyph names of the segment components and brushes of `layer`.
fn strokes(s: &Session, layer: &str) -> Vec<String> {
    hints(s, layer)
        .iter()
        .filter_map(|h| match attachment(h) {
            Ok(Some(Attachment::Segment(x) | Attachment::Brush(x))) => Some(x.name),
            _ => None,
        })
        .collect()
}

fn undo_steps(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

fn matched_black(r: &Value) {
    assert_eq!(r["matched"], json!([{"glyph": "h", "layer": "black"}]), "{r}");
    assert_eq!(r["skipped"][0]["layer"], json!("regular"), "{r}");
}

#[test]
fn segment_components_and_brushes_go_to_matching_layers_in_one_step() {
    let mut s = session();
    let r = run(&mut s, "segmentComponent.add", json!({"glyph": "h", "segments": [[0, 2]], "segmentGlyph": "_segment.wave", "matchLayers": true}));
    matched_black(&r);
    assert_eq!(undo_steps(&s), 1);
    let r = run(&mut s, "brush.add", json!({"glyph": "h", "points": [[0, 1]], "brush": "_brush.bar", "matchLayers": true}));
    assert_eq!(r["matched"], json!([{"glyph": "h", "layer": "black"}]), "{r}");
    assert_eq!((&r["skipped"], &r["skippedLayers"][0]["layer"]), (&json!([]), &json!("regular")), "{r}");
    assert_eq!(hints(&s, "thin"), hints(&s, "black"));
    assert_eq!(strokes(&s, "black"), ["_segment.wave", "_brush.bar"]);
    assert!(hints(&s, "regular").is_empty());

    let r = run(
        &mut s,
        "segmentComponent.setGlyph",
        json!({"glyph": "h", "segmentComponents": [0], "segmentGlyph": "_segment.peak", "matchLayers": true}),
    );
    matched_black(&r);
    let r = run(&mut s, "brush.setGlyph", json!({"glyph": "h", "brushes": [1], "brush": "_brush.rod", "matchLayers": true}));
    matched_black(&r);
    assert_eq!(strokes(&s, "black"), ["_segment.peak", "_brush.rod"]);
    assert_eq!(undo_steps(&s), 4);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(strokes(&s, "black"), ["_segment.peak", "_brush.bar"]);

    // A brush index named as a segment component fails and changes nothing on any layer.
    let e = run_err(
        &mut s,
        "segmentComponent.setGlyph",
        json!({"glyph": "h", "segmentComponents": [1], "segmentGlyph": "_segment.wave", "matchLayers": true}),
    );
    assert!(e.contains("is not a segment component"), "{e}");
}

/// Uncounted, every master gets the number of the first one, whichever is edited: the glyph interpolates.
#[test]
fn a_brush_repeats_as_often_on_every_master() {
    let mut s = session();
    let add = json!({"glyph": "h", "segments": [[0, 1], [0, 2]], "brush": "_brush.bar", "matchLayers": true});
    run(&mut s, "brush.add", add);
    let copies = |s: &Session, layer: &str| -> Vec<Option<usize>> {
        let read = |h: &Hint| if let Ok(Some(Attachment::Brush(b))) = attachment(h) { b.copies } else { panic!("{h:?}") };
        hints(s, layer).iter().map(read).collect()
    };
    let repeat = |more: Value| {
        let mut p = json!({"glyph": "h", "layer": "black", "brushes": [0, 1], "repeat": true, "matchLayers": true});
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        p
    };
    // The level segment is 80 units long on Thin and 200 on Black, the upright one 500 on both; the brush is 100.
    let r = run(&mut s, "brush.setRepeat", repeat(json!({})));
    assert_eq!((&r["copies"], &r["matched"][0]["layer"]), (&json!([1, 5]), &json!("thin")), "{r}");
    for layer in ["thin", "black"] {
        assert_eq!(copies(&s, layer), [Some(1), Some(5)], "{layer}");
    }
    let about = run(&mut s, "corner.describe", json!({"glyph": "h", "hints": [1]}));
    assert_eq!((&about["brush"]["repeat"], &about["brush"]["copies"]), (&json!(true), &json!(5)), "{about}");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!((copies(&s, "thin"), copies(&s, "black")), (vec![None, None], vec![None, None]));

    run(&mut s, "brush.setRepeat", repeat(json!({"copies": 7})));
    assert_eq!(copies(&s, "thin"), [Some(7), Some(7)]);
    for wrong in [json!({"copies": 0}), json!({"copies": 1001}), json!({"copies": 2, "repeat": false})] {
        run_err(&mut s, "brush.setRepeat", repeat(wrong));
    }
    run(&mut s, "brush.setRepeat", repeat(json!({"repeat": false})));
    assert_eq!(copies(&s, "thin"), [None, None]);
}

#[test]
fn cap_settings_find_the_cap_on_the_same_nodes() {
    let mut s = session();
    // Black holds another cap first, so the same cap has another index there.
    run(&mut s, "capComponent.add", json!({"glyph": "h", "layer": "black", "points": [[0, 0], [0, 1]], "cap": "_cap.dot"}));
    let r = run(&mut s, "capComponent.add", json!({"glyph": "h", "points": [[0, 2], [0, 3]], "cap": "_cap.flag", "matchLayers": true}));
    matched_black(&r);
    run(&mut s, "capComponent.setScale", json!({"glyph": "h", "layer": "black", "caps": [1], "scaleY": 200}));
    let bottom = caps(&s, "black")[0].clone();

    for (id, params) in [
        ("capComponent.setFit", json!({"fit": false})),
        ("capComponent.setAlignment", json!({"mode": "right"})),
        ("capComponent.setGlyph", json!({"cap": "_cap.dot"})),
        ("capComponent.setScale", json!({"scaleX": 50})),
        ("capComponent.setScale", json!({"flip": "vertical"})),
    ] {
        let mut p = json!({"glyph": "h", "caps": [0], "matchLayers": true});
        p.as_object_mut().unwrap().extend(params.as_object().unwrap().clone());
        let steps = undo_steps(&s);
        matched_black(&run(&mut s, id, p));
        assert_eq!(undo_steps(&s), steps + 1, "{id}");
    }
    let (thin, black) = (caps(&s, "thin")[0].clone(), caps(&s, "black")[1].clone());
    for c in [&thin, &black] {
        assert_eq!((c.name.as_str(), c.fit, c.alignment, c.scale.x), ("_cap.dot", false, CornerAlignment::Right, 0.5));
    }
    // Each layer's own vertical scale is flipped.
    assert_eq!((thin.scale.y, black.scale.y), (-1.0, -2.0));
    assert_eq!(caps(&s, "black")[0], bottom);

    // Without the cap on Black, Black is skipped and stays as it is.
    run(&mut s, "edit.delete", json!({"glyph": "h", "layer": "black", "hints": [1]}));
    let r = run(&mut s, "capComponent.setAlignment", json!({"glyph": "h", "caps": [0], "mode": "left", "matchLayers": true}));
    assert_eq!(r["matched"], json!([]), "{r}");
    let reasons: Vec<&str> =
        r["skipped"].as_array().unwrap().iter().filter(|x| x["layer"] == json!("black")).filter_map(|x| x["reason"].as_str()).collect();
    assert!(reasons.len() == 1 && reasons[0].contains("has no cap"), "{r}");
    assert_eq!(caps(&s, "black"), [bottom]);
    assert_eq!(caps(&s, "thin")[0].alignment, CornerAlignment::Left);

    let e = run_err(&mut s, "capComponent.setScale", json!({"glyph": "h", "caps": [0], "flip": "diagonal", "matchLayers": true}));
    assert!(e.contains("`flip`"), "{e}");
    let e = run_err(&mut s, "capComponent.setFit", json!({"glyph": "h", "caps": [7], "fit": true, "matchLayers": true}));
    assert!(e.contains("does not resolve"), "{e}");
}

#[test]
fn mirroring_flips_corners_and_caps_together_and_twice_restores_them() {
    let mut s = session();
    run(&mut s, "cornerComponent.add", json!({"glyph": "h", "points": [[0, 0]], "corner": "_corner.one", "matchLayers": true}));
    run(&mut s, "capComponent.add", json!({"glyph": "h", "points": [[0, 2], [0, 3]], "cap": "_cap.flag", "matchLayers": true}));
    run(&mut s, "capComponent.setScale", json!({"glyph": "h", "caps": [1], "scaleX": 150, "matchLayers": true}));
    let before = [hints(&s, "thin"), hints(&s, "black")];
    let drawn = s.font().unwrap().outline("h", "thin").unwrap();
    let steps = undo_steps(&s);
    let p = json!({"glyph": "h", "corners": [0], "caps": [1], "matchLayers": true});

    let r = run(&mut s, "transform.mirrorHorizontal", p.clone());
    matched_black(&r);
    assert_eq!((&r["corners"], &r["caps"]), (&json!([0]), &json!([1])), "{r}");
    assert_eq!(undo_steps(&s), steps + 1);
    for layer in ["thin", "black"] {
        assert_eq!(corner_hint(&hints(&s, layer)[0]).unwrap().unwrap().scale.x, -1.0, "{layer}");
        // With Fit on only the stored factor changes its sign.
        assert_eq!(caps(&s, layer)[0].scale.x, -1.5, "{layer}");
    }
    run(&mut s, "transform.mirrorHorizontal", p);
    assert_eq!([hints(&s, "thin"), hints(&s, "black")], before);
    assert_eq!(s.font().unwrap().outline("h", "thin").unwrap(), drawn);

    // `caps` alone flips the cap only, and takes no other target.
    run(&mut s, "transform.mirrorVertical", json!({"glyph": "h", "caps": [1]}));
    assert_eq!(caps(&s, "thin")[0].scale.y, -1.0);
    assert_eq!(corner_hint(&hints(&s, "thin")[0]).unwrap().unwrap().scale.y, 1.0);
    assert_eq!(caps(&s, "black")[0].scale.y, 1.0, "without matchLayers the other layers stay");
    let e = run_err(&mut s, "transform.mirrorVertical", json!({"glyph": "h", "caps": [1], "points": [[0, 0]]}));
    assert!(e.contains("is not taken"), "{e}");
}

fn targets(s: &Session, selection: &Selection, id: &str) -> Map<String, Value> {
    let scene = Scene::from_font(s.font().unwrap(), "h", None).unwrap();
    selection_targets(&scene, selection, find_command(id).unwrap())
}

#[test]
fn a_third_select_all_reaches_the_attachments() {
    let mut s = session();
    run(&mut s, "cornerComponent.add", json!({"glyph": "h", "points": [[0, 0]], "corner": "_corner.one"}));
    run(&mut s, "capComponent.add", json!({"glyph": "h", "points": [[0, 2], [0, 3]], "cap": "_cap.flag"}));
    run(&mut s, "segmentComponent.add", json!({"glyph": "h", "segments": [[0, 2]], "segmentGlyph": "_segment.wave"}));
    run(&mut s, "brush.add", json!({"glyph": "h", "segments": [[0, 1]], "brush": "_brush.bar"}));
    let all = {
        let scene = Scene::from_font(s.font().unwrap(), "h", None).unwrap();
        let first = select_all(&scene, &Selection::new());
        let second = select_all(&scene, &first);
        let third = select_all(&scene, &second);
        assert!(first.anchors.is_empty() && first.hints.is_empty());
        assert!(second.anchors.contains("top") && second.hints.is_empty());
        assert_eq!(third.hints.iter().copied().collect::<Vec<_>>(), [0, 1, 2, 3]);
        assert_eq!(select_all(&scene, &third), third);
        third
    };
    // Copy and the mirrors keep to the outlines when every node is selected.
    for id in ["edit.copy", "transform.mirrorHorizontal"] {
        let t = targets(&s, &all, id);
        assert!(!t.contains_key("corners") && !t.contains_key("caps"), "{id}: {t:?}");
    }
    let delete = targets(&s, &all, "edit.delete");
    assert_eq!(delete["hints"], json!([0, 1, 2, 3]));
    run(&mut s, "edit.delete", Value::Object(delete));
    let layer = s.font().unwrap().glyph("h").unwrap().layer("thin").unwrap();
    assert!(layer.shapes.is_empty() && layer.anchors.is_empty() && layer.info.hints.is_empty());
}
