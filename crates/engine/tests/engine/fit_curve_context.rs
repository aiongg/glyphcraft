//! Fit Curve (`fitCurve.increase`, `fitCurve.decrease`, `fitCurve.balanceHandles`), the context-menu
//! path commands (`path.focusOnSelectedPath`, `path.clearFocusOnPaths`, `path.sharpenCorner`),
//! `path.toggleNodeTypeKeepingOutline` and `path.addSelectionToBackground` (H5.test.6).
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Font, LayerSide, Node, NodeKind, Path, Shape};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn font_json(s: &Session) -> Value {
    serde_json::to_value(s.doc().unwrap().font.as_ref()).unwrap()
}

/// Runs a command that must fail with `needle` in its message, and checks that nothing changed.
fn refused(s: &mut Session, id: &str, p: Value, needle: &str) {
    let before = font_json(s);
    let e = s.execute(id, &p).err().unwrap_or_else(|| panic!("{id} {p} should fail")).to_string();
    assert!(e.contains(needle), "{id}: expected {needle:?} in {e:?}");
    assert_eq!(font_json(s), before, "{id} failed but changed the font");
}

/// Runs `id` and checks that one `edit.undo` restores the font exactly.
fn one_step(s: &mut Session, id: &str, p: Value) -> Value {
    let before = font_json(s);
    let out = run(s, id, p);
    assert_ne!(font_json(s), before, "{id} changed nothing");
    run(s, "edit.undo", json!({}));
    assert_eq!(font_json(s), before, "{id}: one undo restores the font");
    run(s, "edit.redo", json!({}));
    out
}

fn node(x: f64, y: f64, kind: NodeKind) -> Node {
    Node::new(x, y, kind)
}

/// Glyph `T`, path 0: a closed path with one cubic segment from (0, 0) to (300, 0), ending at node 3,
/// whose handles point straight up with lengths `h1` and `h2`; the segment back to node 0 is a line.
/// The handles are parallel, so 100 % is the chord, 300 units.
fn session(h1: f64, h2: f64) -> Session {
    let mut font = Font::new("Fit");
    {
        let mut g = font.glyph_mut("T").unwrap();
        let l = g.layer_mut("m01").unwrap();
        l.shapes = vec![
            Shape::Path(Path::new(
                true,
                vec![
                    node(0.0, 0.0, NodeKind::Line),
                    node(0.0, h1, NodeKind::OffCurve),
                    node(300.0, h2, NodeKind::OffCurve),
                    node(300.0, 0.0, NodeKind::Curve),
                ],
            )),
            Shape::Path(Path::rect(500.0, 0.0, 600.0, 100.0)),
        ];
    }
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    s
}

fn path(s: &Session, shape: usize) -> Path {
    let font = s.font().unwrap();
    match &font.glyph("T").unwrap().layer("m01").unwrap().shapes[shape] {
        Shape::Path(p) => p.clone(),
        other => panic!("{other:?}"),
    }
}

/// The two handle lengths of the cubic segment of shape 0, as percentages of 300.
fn percents(s: &mut Session) -> (f64, f64) {
    let r = s.query("fitCurve.getHandleLength", &json!({"glyph": "T", "segments": [[0, 3]]})).unwrap();
    (r["segments"][0]["percents"][0].as_f64().unwrap(), r["segments"][0]["percents"][1].as_f64().unwrap())
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.5
}

#[test]
fn increase_and_decrease_move_to_the_next_of_the_eight_steps() {
    // The default range is 48 to 74: steps 48, 51.7, 55.4, 59.1, 62.9, 66.6, 70.3, 74.
    let mut s = session(150.0, 150.0);
    assert_eq!(percents(&mut s), (50.0, 50.0));
    let r = one_step(&mut s, "fitCurve.increase", json!({"glyph": "T", "segments": [[0, 3]]}));
    assert_eq!(r["segments"], 1, "{r}");
    let (a, b) = percents(&mut s);
    assert!(near(a, 51.7) && near(b, 51.7), "{a} {b}");
    // The handles stay vertical: only their length changed, and the nodes did not move.
    let p = path(&s, 0);
    assert_eq!((p.nodes[1].x, p.nodes[2].x, p.nodes[0].y, p.nodes[3].y), (0.0, 300.0, 0.0, 0.0));
    assert_eq!((p.nodes[1].y, p.nodes[2].y), (155.0, 155.0), "rounded to the grid");

    let mut s = session(150.0, 150.0);
    one_step(&mut s, "fitCurve.decrease", json!({"glyph": "T", "segments": [[0, 3]]}));
    assert_eq!(percents(&mut s), (48.0, 48.0));
    // Own range: 20 to 90 gives steps 20, 30, … 90; from 50 up is 60 and down is 40.
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "fitCurve.increase", json!({"glyph": "T", "segments": [[0, 3]], "min": 20, "max": 90}));
    assert_eq!(percents(&mut s), (60.0, 60.0));
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "fitCurve.decrease", json!({"glyph": "T", "segments": [[0, 3]], "min": 20, "max": 90}));
    assert_eq!(percents(&mut s), (40.0, 40.0));
}

#[test]
fn nearly_parallel_handles_are_measured_by_the_chord() {
    let lean = |dx: f64| {
        let mut s = session(100.0, 100.0);
        s.edit("lean", |font| {
            let mut g = font.glyph_mut("T")?;
            let Some(Shape::Path(p)) = g.layer_mut("m01").and_then(|l| l.shapes.first_mut()) else { panic!("no path") };
            p.nodes[1].x = dx;
            p.nodes[2].x = 300.0 - dx;
            Ok(())
        })
        .unwrap();
        run(&mut s, "fitCurve.setHandleLength", json!({"glyph": "T", "segments": [[0, 3]], "percent": 50}));
        let p = path(&s, 0);
        [(p.nodes[1].x, p.nodes[1].y), (p.nodes[2].x, p.nodes[2].y)]
    };
    // The lines cross at (150, 600), two chords up: half way there.
    assert_eq!(lean(25.0), [(75.0, 300.0), (225.0, 300.0)]);
    // They cross at (150, 5000): half the chord, 150 units along each handle.
    let [(x1, y1), (x2, y2)] = lean(3.0);
    assert!((y1, y2) == (150.0, 150.0) && (4.0..=5.0).contains(&x1) && (295.0..=296.0).contains(&x2), "{x1} {y1} {x2} {y2}");
}

#[test]
fn increase_never_shortens_and_decrease_never_lengthens() {
    let mut s = session(300.0 * 0.9, 300.0 * 0.9);
    run(&mut s, "fitCurve.increase", json!({"glyph": "T", "segments": [[0, 3]]}));
    assert_eq!(percents(&mut s), (90.0, 90.0), "above the range it stays");
    run(&mut s, "fitCurve.decrease", json!({"glyph": "T", "segments": [[0, 3]]}));
    run(&mut s, "fitCurve.increase", json!({"glyph": "T", "segments": [[0, 3]]}));
    assert_eq!(percents(&mut s), (74.0, 74.0));
    let mut s = session(30.0, 30.0);
    run(&mut s, "fitCurve.decrease", json!({"glyph": "T", "segments": [[0, 3]]}));
    assert_eq!(percents(&mut s), (10.0, 10.0), "below the range it stays");
}

#[test]
fn the_range_comes_from_the_font_parameter_when_given() {
    let mut s = session(150.0, 150.0);
    s.edit("param", |font| {
        Arc::make_mut(&mut font.info).params.set("Fit Curve Panel Settings", glyphcraft_engine::model::plist::Value::String("40, 60".into()));
        Ok(())
    })
    .unwrap();
    // 40 to 60: steps 40, 42.9, 45.7, 48.6, 51.4, …; from 50 up is 51.4.
    run(&mut s, "fitCurve.increase", json!({"glyph": "T", "segments": [[0, 3]]}));
    let (a, _) = percents(&mut s);
    assert!(near(a, 51.4), "{a}");
}

#[test]
fn balance_handles_sets_both_to_their_mean_in_one_undo_step() {
    let mut s = session(90.0, 210.0);
    assert_eq!(percents(&mut s), (30.0, 70.0));
    let r = one_step(&mut s, "fitCurve.balanceHandles", json!({"glyph": "T", "segments": [[0, 3]]}));
    assert_eq!(r["segments"], 1, "{r}");
    assert_eq!(percents(&mut s), (50.0, 50.0));
    // Balanced handles stay balanced.
    let before = font_json(&s);
    run(&mut s, "fitCurve.balanceHandles", json!({"glyph": "T", "segments": [[0, 3]]}));
    assert_eq!(percents(&mut s), (50.0, 50.0));
    let _ = before;
}

#[test]
fn a_segment_is_named_by_a_handle_by_both_end_nodes_or_by_segments() {
    for targets in [json!({"points": [[0, 1]]}), json!({"points": [[0, 2]]}), json!({"points": [[0, 0], [0, 3]]}), json!({"segments": [[0, 3]]})] {
        let mut s = session(90.0, 210.0);
        let mut p = json!({"glyph": "T"});
        p.as_object_mut().unwrap().extend(targets.as_object().unwrap().clone());
        let r = run(&mut s, "fitCurve.balanceHandles", p);
        assert_eq!(r["segments"], 1, "{targets}: {r}");
        assert_eq!(percents(&mut s), (50.0, 50.0), "{targets}");
    }
    let mut s = session(90.0, 210.0);
    refused(&mut s, "fitCurve.balanceHandles", json!({"glyph": "T"}), "give the curve segments");
    // One end node alone names no segment; a straight segment has no handles to fit.
    refused(&mut s, "fitCurve.increase", json!({"glyph": "T", "points": [[0, 3]]}), "");
    refused(&mut s, "fitCurve.decrease", json!({"glyph": "T", "segments": [[1, 1]]}), "");
    refused(&mut s, "fitCurve.balanceHandles", json!({"glyph": "T", "segments": [[0, 0]]}), "");
}

#[test]
fn toggling_a_node_type_keeping_the_outline_moves_no_point() {
    let mut s = session(150.0, 150.0);
    assert!(!path(&s, 0).nodes[3].smooth);
    let before = path(&s, 0);
    let r = one_step(&mut s, "path.toggleNodeTypeKeepingOutline", json!({"glyph": "T", "points": [[0, 3]]}));
    assert_eq!(r["selection"]["points"], json!([[0, 3]]), "{r}");
    let after = path(&s, 0);
    assert!(after.nodes[3].smooth, "the node is smooth");
    for (a, b) in before.nodes.iter().zip(&after.nodes) {
        assert_eq!((a.x, a.y, a.kind), (b.x, b.y, b.kind), "no point moves");
    }
    // Toggling again corners it; `to` names the type and leaves a node of that type alone.
    run(&mut s, "path.toggleNodeTypeKeepingOutline", json!({"glyph": "T", "points": [[0, 3]], "to": "corner"}));
    assert!(!path(&s, 0).nodes[3].smooth);
    run(&mut s, "path.toggleNodeTypeKeepingOutline", json!({"glyph": "T", "points": [[0, 3]], "to": "corner"}));
    assert!(!path(&s, 0).nodes[3].smooth);
    // The plain command turns the handle beside the line onto that line, which stays.
    let mut plain = session(150.0, 150.0);
    run(&mut plain, "path.toggleNodeType", json!({"glyph": "T", "points": [[0, 3]], "to": "smooth"}));
    let turned = path(&plain, 0);
    assert_eq!((turned.nodes.len(), turned.nodes[2].x, turned.nodes[2].y), (4, 450.0, 0.0), "150 units on along the line");
    assert_eq!((turned.nodes[0].kind, turned.nodes[0].x), (before.nodes[0].kind, before.nodes[0].x));
    // An off-curve point alone, or no point, is refused.
    refused(&mut s, "path.toggleNodeTypeKeepingOutline", json!({"glyph": "T", "points": [[0, 1]]}), "on-curve");
    refused(&mut s, "path.toggleNodeTypeKeepingOutline", json!({"glyph": "T"}), "points");
    refused(&mut s, "path.toggleNodeTypeKeepingOutline", json!({"glyph": "T", "points": [[0, 3]], "to": "round"}), "smooth or corner");
}

fn side_shapes(s: &Session, glyph: &str, side: LayerSide) -> usize {
    let font = s.font().unwrap();
    font.glyph(glyph).unwrap().layer("m01").unwrap().parts(side).shapes.len()
}

fn side_anchors(s: &Session, glyph: &str, side: LayerSide) -> Vec<(String, f64)> {
    let font = s.font().unwrap();
    font.glyph(glyph).unwrap().layer("m01").unwrap().parts(side).anchors.iter().map(|a| (a.name.clone(), a.x)).collect()
}

#[test]
fn add_selection_to_background_keeps_what_the_background_holds() {
    let mut s = session(150.0, 150.0);
    run(&mut s, "anchor.add", json!({"glyph": "T", "name": "top", "x": 100, "y": 700}));
    let r = one_step(&mut s, "path.addSelectionToBackground", json!({"glyph": "T", "shapes": [0]}));
    assert_eq!((r["shapes"].as_u64(), r["anchors"].as_u64(), r["to"].as_str()), (Some(1), Some(0), Some("background")), "{r}");
    assert_eq!((side_shapes(&s, "T", LayerSide::Background), side_shapes(&s, "T", LayerSide::Foreground)), (1, 2), "a copy; the foreground stays");
    // A second call adds after the first; the replacing command would have discarded it.
    let r = run(&mut s, "path.addSelectionToBackground", json!({"glyph": "T", "points": [[1, 0]]}));
    assert_eq!(r["shapes"], 1);
    assert_eq!(side_shapes(&s, "T", LayerSide::Background), 2);
    let font = s.font().unwrap();
    let bg = &font.glyph("T").unwrap().layer("m01").unwrap().parts(LayerSide::Background).shapes;
    assert_eq!(bg[0], font.glyph("T").unwrap().layer("m01").unwrap().shapes[0]);
    assert_eq!(bg[1], font.glyph("T").unwrap().layer("m01").unwrap().shapes[1]);
    run(&mut s, "path.selectionToBackground", json!({"glyph": "T", "shapes": [1]}));
    assert_eq!(side_shapes(&s, "T", LayerSide::Background), 1, "Selection to Background replaces");

    // An anchor of the same name is replaced, a new one added.
    let mut s = session(150.0, 150.0);
    run(&mut s, "anchor.add", json!({"glyph": "T", "name": "top", "x": 100, "y": 700}));
    run(&mut s, "path.addSelectionToBackground", json!({"glyph": "T", "anchors": ["top"]}));
    run(&mut s, "anchor.setPosition", json!({"glyph": "T", "anchor": "top", "x": 250}));
    run(&mut s, "anchor.add", json!({"glyph": "T", "name": "bottom", "x": 10, "y": 0}));
    run(&mut s, "path.addSelectionToBackground", json!({"glyph": "T", "anchors": ["top", "bottom"]}));
    assert_eq!(side_anchors(&s, "T", LayerSide::Background), vec![("top".to_string(), 250.0), ("bottom".to_string(), 10.0)]);

    // Edited from the background, it adds to the foreground.
    let mut s = session(150.0, 150.0);
    run(&mut s, "path.addSelectionToBackground", json!({"glyph": "T", "shapes": [1]}));
    run(&mut s, "path.addSelectionToBackground", json!({"glyph": "T", "side": "background", "shapes": [0]}));
    assert_eq!((side_shapes(&s, "T", LayerSide::Foreground), side_shapes(&s, "T", LayerSide::Background)), (3, 1));
}

#[test]
fn add_selection_to_background_for_glyphs_skips_locked_and_refuses_a_locked_glyph() {
    let mut s = session(150.0, 150.0);
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": [{"x": 0, "y": 0}, {"x": 100, "y": 0}, {"x": 100, "y": 100}], "closed": true}));
    run(&mut s, "glyph.toggleLocked", json!({"glyph": "A", "locked": true}));
    let r = one_step(&mut s, "path.addSelectionToBackground", json!({"glyphs": ["T", "A"]}));
    assert_eq!(r["glyphs"], json!(["T"]), "{r}");
    assert_eq!(r["skipped"][0]["glyph"], "A", "{r}");
    assert_eq!((side_shapes(&s, "T", LayerSide::Background), side_shapes(&s, "A", LayerSide::Background)), (2, 0));
    refused(&mut s, "path.addSelectionToBackground", json!({"glyph": "A", "shapes": [0]}), "locked");
    // Target lists go with one glyph.
    refused(&mut s, "path.addSelectionToBackground", json!({"glyphs": ["T"], "shapes": [0]}), "shapes");
    refused(&mut s, "path.addSelectionToBackground", json!({"glyph": "T", "guides": [{"scope": "local", "index": 0}]}), "guides");
}

/// A dragged line of the panel Curves: previews that each start from the font as it was, for the curves of one length only, then one
/// step of Undo.
#[test]
fn a_dragged_length_changes_its_own_handles_and_one_undo_takes_it_back() {
    let mut s = session(120.0, 150.0);
    s.edit("Add a curve of another length", |font| {
        let mut other = font.glyph("T").unwrap().layers[0].shapes[0].clone();
        let Shape::Path(path) = &mut other else { panic!("a path") };
        path.nodes[1].y = 200.0;
        font.glyph_mut("T").unwrap().layer_mut("m01").unwrap().shapes.push(other);
        Ok(())
    })
    .unwrap();
    let before = font_json(&s);
    let heights = |s: &Session| {
        let handles = |shape: &Shape| if let Shape::Path(path) = shape { [path.nodes[1].y, path.nodes[2].y] } else { [0.0; 2] };
        s.doc().unwrap().font.glyph("T").unwrap().layers[0].shapes.iter().map(handles).collect::<Vec<_>>()
    };
    s.begin("Set Handle Length").unwrap();
    for percent in [45.0, 80.0, 60.0] {
        let params = json!({"glyph": "T", "layer": "m01", "segments": [[0, 3]], "percent": percent, "handle": "first"});
        s.preview("fitCurve.setHandleLength", &params).unwrap();
    }
    s.commit().unwrap();
    // The curve, the rectangle and the curve of another length.
    assert_eq!(heights(&s), [[180.0, 150.0], [0.0, 100.0], [200.0, 150.0]]);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(font_json(&s), before);
}

/// A handle of length zero has no direction of its own.
#[test]
fn a_zero_handle_goes_on_from_a_smooth_node_and_along_the_chord_from_a_corner() {
    let first = |smooth: bool| {
        let mut s = session(0.0, 100.0);
        s.edit("smooth", |font| {
            let mut g = font.glyph_mut("T")?;
            let Some(Shape::Path(p)) = g.layer_mut("m01").and_then(|l| l.shapes.first_mut()) else { panic!("no path") };
            // The line before the curve comes from below, and the curve ends higher.
            p.nodes[0].smooth = smooth;
            p.nodes[2] = node(200.0, 300.0, NodeKind::OffCurve);
            p.nodes[3] = node(300.0, 300.0, NodeKind::Curve);
            p.nodes.push(node(0.0, -200.0, NodeKind::Line));
            Ok(())
        })
        .unwrap();
        run(&mut s, "fitCurve.setHandleLength", json!({"glyph": "T", "segments": [[0, 3]], "percent": 50, "handle": "first"}));
        let p = path(&s, 0);
        ((p.nodes[1].x, p.nodes[1].y), percents(&mut s))
    };
    let (at, (a, b)) = first(true);
    assert!(at == (0.0, 150.0) && near(a, 50.0) && near(b, 33.3), "{at:?} {a} {b}");
    let (at, (a, b)) = first(false);
    assert!(at == (150.0, 150.0) && near(a, 50.0) && b < 100.0, "{at:?} {a} {b}");
}
