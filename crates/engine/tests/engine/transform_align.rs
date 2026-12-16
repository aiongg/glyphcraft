//! Align and slant commands of the Palette (`transform.align*`, `transform.slant*`): the result on
//! shapes, nodes, components and anchors against hand-computed boxes, the reference point, one undo
//! step each, explicit glyph and layer targets, and nothing selected.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Anchor, Component, Shape};
use glyphcraft_testkit::rect;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn run_err(s: &mut Session, id: &str, p: Value) -> String {
    let before = glyphcraft_testkit::snapshot(s);
    let e = s.execute(id, &p).err().unwrap_or_else(|| panic!("{id} {p} succeeded")).to_string();
    assert_eq!(glyphcraft_testkit::snapshot(s), before, "{id} {p} failed but changed the session");
    e
}

/// The fonts of the session, for comparing before and after (the journal and undo stacks differ).
fn fonts(s: &Session) -> Value {
    serde_json::to_value(s.font().unwrap()).unwrap()
}

fn undo_steps(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

/// The nodes of each path of a glyph's layer, as (x, y).
fn nodes_in(s: &mut Session, glyph: &str, layer: Option<&str>) -> Vec<Vec<(f64, f64)>> {
    let mut p = json!({"glyph": glyph});
    if let Some(l) = layer {
        p["layer"] = json!(l);
    }
    let v = run(s, "layer.inspect", p);
    v["shapes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|shape| {
            shape["nodes"].as_array().map(|n| n.iter().map(|n| (n["x"].as_f64().unwrap(), n["y"].as_f64().unwrap())).collect()).unwrap_or_default()
        })
        .collect()
}

fn nodes(s: &mut Session, glyph: &str) -> Vec<Vec<(f64, f64)>> {
    nodes_in(s, glyph, None)
}

/// `A`: shape 0 is rect(0, 0, 100, 100), shape 1 is rect(200, 50, 250, 300).
fn two_rects() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(0.0, 0.0, 100.0, 100.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(200.0, 50.0, 250.0, 300.0)}));
    s
}

/// Runs `id` on `params`, checks that it was one undo step and that undo restores the session,
/// and runs it again so the caller can look at the result.
fn one_undo_step(s: &mut Session, id: &str, params: Value) {
    let before = fonts(s);
    let steps = undo_steps(s);
    run(s, id, params.clone());
    assert_eq!(undo_steps(s), steps + 1, "{id} is one undo step");
    run(s, "edit.undo", json!({}));
    assert_eq!(fonts(s), before, "{id} undone");
    run(s, id, params);
}

#[test]
fn align_right_bottom_and_vertical_centres_move_shapes_to_the_selection_box() {
    let shapes = json!({"glyph": "A", "shapes": [0, 1]});

    // The selection box is x 0..250, y 0..300.
    let mut s = two_rects();
    one_undo_step(&mut s, "transform.alignRight", shapes.clone());
    let n = nodes(&mut s, "A");
    assert_eq!((n[0][0].0, n[0][1].0), (150.0, 250.0), "shape 0 moves 150 right");
    assert_eq!((n[1][0].0, n[1][1].0), (200.0, 250.0), "shape 1 is already on the right edge");

    let mut s = two_rects();
    one_undo_step(&mut s, "transform.alignBottom", shapes.clone());
    let n = nodes(&mut s, "A");
    assert_eq!((n[0][0].1, n[0][2].1), (0.0, 100.0), "shape 0 is already on the bottom edge");
    assert_eq!((n[1][0].1, n[1][2].1), (0.0, 250.0), "shape 1 moves 50 down");

    // Centres at y = 50 and y = 175 meet at 150.
    let mut s = two_rects();
    one_undo_step(&mut s, "transform.alignCenterVertical", shapes.clone());
    let n = nodes(&mut s, "A");
    assert_eq!((n[0][0].1, n[0][2].1), (100.0, 200.0));
    assert_eq!((n[1][0].1, n[1][2].1), (25.0, 275.0));
    assert_eq!((n[0][0].0, n[1][0].0), (0.0, 200.0), "x does not change");

    let mut s = two_rects();
    one_undo_step(&mut s, "transform.alignTop", shapes);
    let n = nodes(&mut s, "A");
    assert_eq!((n[0][0].1, n[0][2].1), (200.0, 300.0));
    assert_eq!((n[1][0].1, n[1][2].1), (50.0, 300.0));
}

#[test]
fn align_moves_single_nodes_and_leaves_the_rest_of_their_paths() {
    let mut s = two_rects();
    // Node 0 of shape 0 is (0, 0); node 2 of shape 1 is (250, 300).
    let pts = json!({"glyph": "A", "points": [[0, 0], [1, 2]]});
    one_undo_step(&mut s, "transform.alignRight", pts.clone());
    let n = nodes(&mut s, "A");
    assert_eq!(n[0][0], (250.0, 0.0));
    assert_eq!(n[1][2], (250.0, 300.0));
    assert_eq!((n[0][1], n[1][0]), ((100.0, 0.0), (200.0, 50.0)), "other nodes stay");

    let mut s = two_rects();
    one_undo_step(&mut s, "transform.alignCenterVertical", pts.clone());
    let n = nodes(&mut s, "A");
    assert_eq!((n[0][0], n[1][2]), ((0.0, 150.0), (250.0, 150.0)));

    let mut s = two_rects();
    one_undo_step(&mut s, "transform.alignBottom", pts);
    let n = nodes(&mut s, "A");
    assert_eq!((n[0][0], n[1][2]), ((0.0, 0.0), (250.0, 0.0)));
}

#[test]
fn align_moves_components_and_anchors_by_their_outline_box() {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "B", "nodes": rect(0.0, 0.0, 50.0, 50.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(200.0, 0.0, 300.0, 100.0)}));
    s.edit("place", |font| {
        let master = font.default_master()?.id.clone();
        let mut g = font.glyph_mut("A")?;
        let l = g.layer_mut(&master).unwrap();
        l.shapes.push(Shape::Component(Component::new("B", 10.0, 400.0)));
        l.anchors.push(Anchor::new("top", 20.0, 500.0));
        Ok(())
    })
    .unwrap();
    let before_transform = run(&mut s, "layer.inspect", json!({"glyph": "A"}))["shapes"][1]["transform"].clone();
    assert_eq!(before_transform, json!([1.0, 0.0, 0.0, 1.0, 10.0, 400.0]));

    // The component's outline box is x 10..60, y 400..450; the rectangle's x 200..300, y 0..100.
    one_undo_step(&mut s, "transform.alignRight", json!({"glyph": "A", "shapes": [0, 1]}));
    let v = run(&mut s, "layer.inspect", json!({"glyph": "A"}));
    assert_eq!(v["shapes"][1]["transform"], json!([1.0, 0.0, 0.0, 1.0, 250.0, 400.0]), "right edge 60 -> 300");
    run(&mut s, "edit.undo", json!({}));

    one_undo_step(&mut s, "transform.alignBottom", json!({"glyph": "A", "shapes": [0, 1]}));
    let v = run(&mut s, "layer.inspect", json!({"glyph": "A"}));
    assert_eq!(v["shapes"][1]["transform"], json!([1.0, 0.0, 0.0, 1.0, 10.0, 0.0]));
    run(&mut s, "edit.undo", json!({}));

    // An anchor is a point object: it meets the rectangle's right edge, its y stays.
    one_undo_step(&mut s, "transform.alignRight", json!({"glyph": "A", "shapes": [0], "anchors": ["top"]}));
    let v = run(&mut s, "layer.inspect", json!({"glyph": "A"}));
    assert_eq!((v["anchors"][0]["x"].clone(), v["anchors"][0]["y"].clone()), (json!(300.0), json!(500.0)));
}

#[test]
fn align_changes_only_the_named_glyph_and_layer() {
    let mut s = two_rects();
    run(&mut s, "path.addPath", json!({"glyph": "B", "nodes": rect(0.0, 0.0, 100.0, 100.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "B", "nodes": rect(200.0, 50.0, 250.0, 300.0)}));
    run(&mut s, "font.axes.add", json!({}));
    run(&mut s, "font.master.add", json!({"name": "Bold"}));
    let bold = s.font().unwrap().masters[1].id.clone();
    // The new master's layer of A has no outline until it gets the same two rectangles.
    for r in [rect(0.0, 0.0, 100.0, 100.0), rect(200.0, 50.0, 250.0, 300.0)] {
        run(&mut s, "path.addPath", json!({"glyph": "A", "layer": bold, "nodes": r}));
    }
    let b_before = nodes(&mut s, "B");
    let regular_before = nodes(&mut s, "A");

    one_undo_step(&mut s, "transform.alignRight", json!({"glyph": "A", "layer": bold, "shapes": [0, 1]}));
    assert_eq!(nodes_in(&mut s, "A", Some(&bold))[0][0].0, 150.0, "the named layer changes");
    assert_eq!(nodes(&mut s, "A"), regular_before, "the other master's layer does not");
    assert_eq!(nodes(&mut s, "B"), b_before, "another glyph does not");

    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "transform.alignRight", json!({"glyph": "B", "shapes": [0, 1]}));
    assert_eq!(nodes(&mut s, "B")[0][0].0, 150.0);
    assert_eq!(nodes(&mut s, "A"), regular_before);
}

/// Two paths on each of two masters of different widths: Align Horizontal Centers centres them on the named master's
/// own selection box and leaves the other master alone; run on each master in turn, both masters end up centred.
#[test]
fn align_horizontal_centres_on_one_master_and_then_on_all() {
    let mut s = two_rects();
    run(&mut s, "font.axes.add", json!({}));
    run(&mut s, "font.master.add", json!({"name": "Bold"}));
    let bold = s.font().unwrap().masters[1].id.clone();
    for r in [rect(0.0, 0.0, 200.0, 100.0), rect(300.0, 50.0, 400.0, 300.0)] {
        run(&mut s, "path.addPath", json!({"glyph": "A", "layer": bold, "nodes": r}));
    }
    let regular_before = nodes(&mut s, "A");

    one_undo_step(&mut s, "transform.alignCenterHorizontal", json!({"glyph": "A", "layer": bold, "shapes": [0, 1]}));
    let b = nodes_in(&mut s, "A", Some(&bold));
    assert_eq!((b[0][0].0, b[0][1].0, b[1][0].0, b[1][1].0), (100.0, 300.0, 150.0, 250.0), "both centred on x = 200");
    assert_eq!((b[0][0].1, b[1][0].1, b[1][2].1), (0.0, 50.0, 300.0), "only x moves");
    assert_eq!(nodes(&mut s, "A"), regular_before, "the other master's layer does not change");

    let v = run(&mut s, "transform.alignCenterHorizontal", json!({"glyph": "A", "shapes": [0, 1]}));
    assert_eq!(v["moved"], json!(2));
    let r = nodes(&mut s, "A");
    assert_eq!((r[0][0].0, r[0][1].0, r[1][0].0, r[1][1].0), (75.0, 175.0, 100.0, 150.0), "both centred on x = 125");
    assert_eq!(nodes_in(&mut s, "A", Some(&bold)), b, "the Bold layer keeps its own centre");

    // Centred already: nothing moves on either master.
    for layer in [None, Some(bold.as_str())] {
        let mut p = json!({"glyph": "A", "shapes": [0, 1]});
        if let Some(l) = layer {
            p["layer"] = json!(l);
        }
        let before = fonts(&s);
        assert_eq!(run(&mut s, "transform.alignCenterHorizontal", p)["moved"], json!(0), "{layer:?}");
        assert_eq!(fonts(&s), before, "{layer:?}");
    }
}

#[test]
fn align_with_nothing_to_align_changes_nothing() {
    let mut s = two_rects();
    let before = fonts(&s);
    let steps = undo_steps(&s);
    for id in ["transform.alignRight", "transform.alignBottom", "transform.alignCenterVertical"] {
        // No glyph shapes at all.
        let v = run(&mut s, id, json!({"glyph": "C"}));
        assert_eq!(v["moved"], json!(0), "{id}");
        assert!(v["message"].is_string(), "{id}: {v}");
        // One object cannot be aligned with anything.
        let v = run(&mut s, id, json!({"glyph": "A", "shapes": [1]}));
        assert_eq!(v["moved"], json!(0), "{id}");
        assert!(v["message"].is_string(), "{id}: {v}");
        // Objects that do not exist.
        let e = run_err(&mut s, id, json!({"glyph": "A", "shapes": [7, 8]}));
        assert!(e.contains("does not resolve"), "{id}: {e}");
    }
    assert_eq!(fonts(&s), before);
    assert_eq!(undo_steps(&s), steps, "no step for a no-op");

    // Objects already aligned are not counted.
    let v = run(&mut s, "transform.alignLeft", json!({"glyph": "A", "shapes": [0, 1]}));
    assert_eq!(v["moved"], json!(1));
    let v = run(&mut s, "transform.alignLeft", json!({"glyph": "A", "shapes": [0, 1]}));
    assert_eq!(v["moved"], json!(0));

    // A glyph that does not exist is refused.
    let e = run_err(&mut s, "transform.alignRight", json!({"glyph": "nope", "shapes": [0, 1]}));
    assert!(e.contains("nope"), "{e}");
    let e = run_err(&mut s, "transform.alignRight", json!({"shapes": [0, 1]}));
    assert!(e.contains("glyph"), "{e}");
}

fn rect_session() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(100.0, 0.0, 300.0, 700.0)}));
    s
}

fn box_at(point: &str) -> Value {
    json!({"mode": "box", "boxPoint": point})
}

/// A 45 degree slant has a shear factor of 1; the rectangle is x 100..300, y 0..700.
#[test]
fn slants_move_a_selection_about_its_box_reference_point() {
    // Left to right: x moves by the height above the reference point.
    let mut s = rect_session();
    one_undo_step(&mut s, "transform.slantRight", json!({"glyph": "A", "angle": 45, "origin": box_at("bottomLeft")}));
    assert_eq!(nodes(&mut s, "A")[0], [(100.0, 0.0), (300.0, 0.0), (1000.0, 700.0), (800.0, 700.0)]);

    // Reference point top: the top edge stays and the bottom moves left.
    let mut s = rect_session();
    one_undo_step(&mut s, "transform.slantRight", json!({"glyph": "A", "angle": 45, "origin": box_at("top")}));
    assert_eq!(nodes(&mut s, "A")[0], [(-600.0, 0.0), (-400.0, 0.0), (300.0, 700.0), (100.0, 700.0)]);

    let mut s = rect_session();
    one_undo_step(&mut s, "transform.slantLeft", json!({"glyph": "A", "angle": 45, "origin": box_at("bottom")}));
    assert_eq!(nodes(&mut s, "A")[0], [(100.0, 0.0), (300.0, 0.0), (-400.0, 700.0), (-600.0, 700.0)]);

    // Up and down shear y by the distance from the reference point's x.
    let mut s = rect_session();
    one_undo_step(&mut s, "transform.slantUp", json!({"glyph": "A", "angle": 45, "origin": box_at("left")}));
    assert_eq!(nodes(&mut s, "A")[0], [(100.0, 0.0), (300.0, 200.0), (300.0, 900.0), (100.0, 700.0)]);

    let mut s = rect_session();
    one_undo_step(&mut s, "transform.slantUp", json!({"glyph": "A", "angle": 45, "origin": box_at("right")}));
    assert_eq!(nodes(&mut s, "A")[0], [(100.0, -200.0), (300.0, 0.0), (300.0, 700.0), (100.0, 500.0)]);

    let mut s = rect_session();
    one_undo_step(&mut s, "transform.slantDown", json!({"glyph": "A", "angle": 45, "origin": box_at("left")}));
    assert_eq!(nodes(&mut s, "A")[0], [(100.0, 0.0), (300.0, -200.0), (300.0, 500.0), (100.0, 700.0)]);

    // The shear is the tangent of the angle: 30 degrees shears by tan 30.
    let mut s = rect_session();
    run(&mut s, "transform.slantUp", json!({"glyph": "A", "angle": 30, "origin": [100, 0]}));
    let y = nodes(&mut s, "A")[0][1].1;
    assert!((y - 200.0 * 30f64.to_radians().tan()).abs() <= 0.5, "{y} (rounded to the grid)");
}

#[test]
fn slants_move_only_the_selected_nodes_and_anchors() {
    let mut s = rect_session();
    s.edit("anchor", |font| {
        let master = font.default_master()?.id.clone();
        font.glyph_mut("A")?.layer_mut(&master).unwrap().anchors.push(Anchor::new("top", 20.0, 500.0));
        Ok(())
    })
    .unwrap();
    // The two top nodes about the baseline.
    one_undo_step(&mut s, "transform.slantRight", json!({"glyph": "A", "points": [[0, 2], [0, 3]], "angle": 45, "origin": "baseline"}));
    assert_eq!(nodes(&mut s, "A")[0], [(100.0, 0.0), (300.0, 0.0), (1000.0, 700.0), (800.0, 700.0)]);
    let v = run(&mut s, "layer.inspect", json!({"glyph": "A"}));
    assert_eq!(v["anchors"][0]["x"], json!(20.0), "the anchor was not selected");
    run(&mut s, "edit.undo", json!({}));

    one_undo_step(&mut s, "transform.slantRight", json!({"glyph": "A", "anchors": ["top"], "angle": 45, "origin": "baseline"}));
    let v = run(&mut s, "layer.inspect", json!({"glyph": "A"}));
    assert_eq!((v["anchors"][0]["x"].clone(), v["anchors"][0]["y"].clone()), (json!(520.0), json!(500.0)));
    assert_eq!(nodes(&mut s, "A")[0][0], (100.0, 0.0), "the outline was not selected");
}

#[test]
fn slants_change_only_the_named_glyph_and_layer() {
    let mut s = rect_session();
    run(&mut s, "path.addPath", json!({"glyph": "B", "nodes": rect(100.0, 0.0, 300.0, 700.0)}));
    run(&mut s, "font.axes.add", json!({}));
    run(&mut s, "font.master.add", json!({"name": "Bold"}));
    let bold = s.font().unwrap().masters[1].id.clone();
    run(&mut s, "path.addPath", json!({"glyph": "A", "layer": bold, "nodes": rect(100.0, 0.0, 300.0, 700.0)}));
    let start = nodes(&mut s, "B");

    run(&mut s, "transform.slantRight", json!({"glyph": "A", "layer": bold, "angle": 45, "origin": "baseline"}));
    assert_eq!(nodes_in(&mut s, "A", Some(&bold))[0][2], (1000.0, 700.0));
    assert_eq!(nodes(&mut s, "A")[0][2], (300.0, 700.0), "the other master's layer stays");
    assert_eq!(nodes(&mut s, "B"), start, "another glyph stays");

    // Several glyphs by `glyphs`, each its first master layer.
    run(&mut s, "transform.slantRight", json!({"glyphs": ["B"], "angle": 45, "origin": "baseline"}));
    assert_eq!(nodes(&mut s, "B")[0][2], (1000.0, 700.0));
    assert_eq!(nodes(&mut s, "A")[0][2], (300.0, 700.0));
}

#[test]
fn slants_refuse_bad_angles_and_locked_glyphs_and_change_nothing() {
    let mut s = rect_session();
    for id in ["transform.slantLeft", "transform.slantRight", "transform.slantUp", "transform.slantDown"] {
        let e = run_err(&mut s, id, json!({"glyph": "A", "angle": 90}));
        assert!(e.contains("between -90 and 90"), "{id}: {e}");
        let e = run_err(&mut s, id, json!({"glyph": "A", "angle": -135}));
        assert!(e.contains("between -90 and 90"), "{id}: {e}");
        let e = run_err(&mut s, id, json!({"glyph": "A"}));
        assert!(e.contains("angle"), "{id}: {e}");
        let e = run_err(&mut s, id, json!({"glyph": "nope", "angle": 10}));
        assert!(e.contains("nope"), "{id}: {e}");
    }
    assert_eq!(undo_steps(&s), 1, "only the path above");

    s.edit("lock", |font| {
        font.glyph_mut("A")?.info.locked = true;
        Ok(())
    })
    .unwrap();
    let e = run_err(&mut s, "transform.slantUp", json!({"glyph": "A", "angle": 10}));
    assert!(e.contains("locked"), "{e}");
}
