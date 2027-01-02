//! Align and slant commands of the Palette (`transform.align*`, `transform.slant*`): the result on
//! shapes, nodes, components and anchors against hand-computed boxes, the reference point, one undo
//! step each, explicit glyph and layer targets, and nothing selected.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Anchor, Component, Image, Shape};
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

/// How far the nodes of a shape go: all of them, or the one named.
type Moves<'a> = &'a [(usize, Option<usize>, (f64, f64))];

/// A path is one object when all its on-curve nodes are selected, as a window selects a path, and so is a shape named as
/// such. A node of any other path is an object of its own, and so is each end of a line selected alone. All of them go to
/// the box around the whole selection.
#[test]
fn align_moves_a_whole_path_as_one_object_and_other_nodes_by_themselves() {
    // Two rectangles, x 0..100, y 0..100 and x 200..250, y 50..300, and a round shape, x 300..400, y 400..500.
    let round = json!([
        {"x": 400, "y": 450, "type": "curve", "smooth": true}, {"x": 400, "y": 480, "type": "offcurve"}, {"x": 380, "y": 500, "type": "offcurve"},
        {"x": 350, "y": 500, "type": "curve", "smooth": true}, {"x": 320, "y": 500, "type": "offcurve"}, {"x": 300, "y": 480, "type": "offcurve"},
        {"x": 300, "y": 450, "type": "curve", "smooth": true}, {"x": 300, "y": 420, "type": "offcurve"}, {"x": 320, "y": 400, "type": "offcurve"},
        {"x": 350, "y": 400, "type": "curve", "smooth": true}, {"x": 380, "y": 400, "type": "offcurve"}, {"x": 400, "y": 420, "type": "offcurve"}
    ]);
    // One round corner, x 300..400, y 400..500, with three off-curve nodes in a row: the middle one is beside no on-curve node.
    let truetype = json!([
        {"x": 300, "y": 400}, {"x": 300, "y": 440, "type": "offcurve"}, {"x": 300, "y": 500, "type": "offcurve"},
        {"x": 360, "y": 500, "type": "offcurve"}, {"x": 400, "y": 500, "type": "qcurve"}, {"x": 400, "y": 400}
    ]);
    let line = json!([{"x": 500, "y": 600}, {"x": 560, "y": 700}]);
    let bent = json!([{"x": 500, "y": 600}, {"x": 560, "y": 700}, {"x": 580, "y": 800}]);
    let drawn = || {
        let mut s = two_rects();
        run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": round}));
        run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": truetype}));
        run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": line, "closed": false}));
        run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": bent, "closed": false}));
        s
    };
    let all = |shape: usize, nodes: &[usize]| nodes.iter().map(|n| json!([shape, n])).collect::<Vec<_>>();
    let points = |lists: &[Vec<Value>]| json!({"points": lists.concat()});
    let (first, second) = (all(0, &[0, 1, 2, 3]), all(1, &[0, 1, 2, 3]));
    // The on-curve nodes of the round shape, which is what a window has selected of it, and those with their handles.
    let (corners, every) = (all(2, &[0, 3, 6, 9]), all(2, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]));
    let mut mixed = points(std::slice::from_ref(&first));
    mixed["shapes"] = json!([1]);
    // What is selected, the command, and how far each node goes: a shape's nodes all alike, or those named here.
    let cases: &[(&str, Value, &str, Moves)] = &[
        ("two paths by their nodes", points(&[first.clone(), second.clone()]), "transform.alignLeft", &[(1, None, (-200.0, 0.0))]),
        (
            "two paths by their nodes",
            points(&[first.clone(), second.clone()]),
            "transform.alignCenterHorizontal",
            &[(0, None, (75.0, 0.0)), (1, None, (-100.0, 0.0))],
        ),
        ("two paths by their nodes", points(&[first.clone(), second.clone()]), "transform.alignRight", &[(0, None, (150.0, 0.0))]),
        ("two paths by their nodes", points(&[first.clone(), second.clone()]), "transform.alignTop", &[(0, None, (0.0, 200.0))]),
        (
            "two paths by their nodes",
            points(&[first.clone(), second.clone()]),
            "transform.alignCenterVertical",
            &[(0, None, (0.0, 100.0)), (1, None, (0.0, -25.0))],
        ),
        ("two paths by their nodes", points(&[first.clone(), second.clone()]), "transform.alignBottom", &[(1, None, (0.0, -50.0))]),
        ("three off-curves in a row", points(&[first.clone(), all(3, &[0, 4, 5])]), "transform.alignLeft", &[(3, None, (-300.0, 0.0))]),
        ("three off-curves in a row", points(&[first.clone(), all(3, &[0, 4, 5])]), "transform.alignBottom", &[(3, None, (0.0, -400.0))]),
        ("three off-curves in a row, alone", points(&[all(3, &[0, 4, 5])]), "transform.alignLeft", &[]),
        ("both ends of a line", points(&[all(4, &[0, 1])]), "transform.alignLeft", &[(4, Some(1), (-60.0, 0.0))]),
        ("both ends of a line", points(&[all(4, &[0, 1])]), "transform.alignTop", &[(4, Some(0), (0.0, 100.0))]),
        ("a line and another path", points(&[first.clone(), all(4, &[0, 1])]), "transform.alignLeft", &[(4, None, (-500.0, 0.0))]),
        ("an open path of three nodes", points(&[all(5, &[0, 1, 2])]), "transform.alignLeft", &[]),
        ("a path by its nodes, one as a shape", mixed, "transform.alignLeft", &[(1, None, (-200.0, 0.0))]),
        ("curves by their on-curve nodes", points(&[first.clone(), corners]), "transform.alignLeft", &[(2, None, (-300.0, 0.0))]),
        ("curves with their handles", points(&[first.clone(), every]), "transform.alignBottom", &[(2, None, (0.0, -400.0))]),
        ("a whole path and a node of another", points(&[first.clone(), all(1, &[2])]), "transform.alignRight", &[(0, None, (150.0, 0.0))]),
        ("a whole path and a node of another", points(&[first.clone(), all(1, &[2])]), "transform.alignLeft", &[(1, Some(2), (-250.0, 0.0))]),
        (
            "nodes of two paths",
            points(&[all(0, &[0, 1]), all(1, &[2])]),
            "transform.alignRight",
            &[(0, Some(0), (250.0, 0.0)), (0, Some(1), (150.0, 0.0))],
        ),
        (
            "all nodes of a path but one",
            points(&[all(0, &[0, 1, 2])]),
            "transform.alignLeft",
            &[(0, Some(1), (-100.0, 0.0)), (0, Some(2), (-100.0, 0.0))],
        ),
        ("one whole path", points(&[first]), "transform.alignLeft", &[]),
    ];
    for (what, chosen, command, moves) in cases {
        let mut s = drawn();
        let mut wanted = nodes(&mut s, "A");
        for (shape, node, (x, y)) in *moves {
            for (_, at) in wanted[*shape].iter_mut().enumerate().filter(|(n, _)| node.is_none_or(|node| node == *n)) {
                *at = (at.0 + x, at.1 + y);
            }
        }
        let mut params = chosen.clone();
        params["glyph"] = json!("A");
        if moves.is_empty() {
            let steps = undo_steps(&s);
            assert_eq!(run(&mut s, command, params)["moved"], 0, "{what}");
            assert_eq!(undo_steps(&s), steps, "{what}: no undo step");
        } else {
            one_undo_step(&mut s, command, params);
        }
        assert_eq!(nodes(&mut s, "A"), wanted, "{what}, {command}");
    }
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
fn slants_refuse_locked_glyphs() {
    let mut s = rect_session();
    s.edit("lock", |font| {
        font.glyph_mut("A")?.info.locked = true;
        Ok(())
    })
    .unwrap();
    let e = run_err(&mut s, "transform.slantUp", json!({"glyph": "A", "angle": 10}));
    assert!(e.contains("locked"), "{e}");
}

/// The boxes of the shapes of a glyph as (left, bottom).
fn corners(s: &mut Session, glyph: &str) -> Vec<(f64, f64)> {
    let low = |at: &[(f64, f64)], side: fn(&(f64, f64)) -> f64| at.iter().map(side).fold(f64::INFINITY, f64::min);
    nodes(s, glyph).iter().map(|at| (low(at, |p| p.0), low(at, |p| p.1))).collect()
}

#[test]
fn one_shape_aligns_to_the_glyph_and_to_the_heights() {
    let mut s = two_rects();
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["A"], "value": 600}));
    let (cap, one) = (s.font().unwrap().masters[0].clone(), json!({"glyph": "A", "shapes": [0]}));
    let cap = s.font().unwrap().metric_pos(&cap, glyphcraft_engine::model::metric::CAP_HEIGHT, 700.0);
    let to = |to: &str| {
        let mut p = one.clone();
        p["to"] = json!(to);
        p
    };
    assert_eq!(run(&mut s, "transform.alignRight", one.clone())["moved"], 0, "one shape has nothing to line up with");
    run(&mut s, "transform.alignRight", to("glyph"));
    run(&mut s, "transform.alignTop", to("glyph"));
    assert_eq!(corners(&mut s, "A"), [(500.0, 200.0), (200.0, 50.0)], "the advance width, and the top of the other shape");
    run(&mut s, "transform.alignTop", to("heights"));
    assert_eq!(corners(&mut s, "A")[0], (500.0, cap - 100.0));
    run(&mut s, "transform.alignBottom", to("heights"));
    assert_eq!(corners(&mut s, "A")[0], (500.0, 0.0));
    run_err(&mut s, "transform.alignLeft", to("page"));
}

#[test]
fn distribute_makes_the_distances_equal_or_as_large_as_told() {
    let mut s = two_rects();
    let all = json!({"glyph": "A", "axis": "horizontal"});
    assert_eq!(run(&mut s, "transform.distribute", all.clone())["moved"], 0, "two shapes have one distance");
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(400.0, 0.0, 500.0, 100.0)}));
    let before = undo_steps(&s);
    run(&mut s, "transform.distribute", all);
    assert_eq!(corners(&mut s, "A"), [(0.0, 0.0), (225.0, 50.0), (400.0, 0.0)], "125 on both sides of the middle one");
    assert_eq!(undo_steps(&s), before + 1);
    run(&mut s, "transform.distribute", json!({"glyph": "A", "shapes": [0, 1], "axis": "vertical", "gap": 10}));
    assert_eq!(corners(&mut s, "A"), [(0.0, 0.0), (225.0, 110.0), (400.0, 0.0)]);
    run_err(&mut s, "transform.distribute", json!({"glyph": "A", "axis": "both"}));
}

/// Two rings of 300 with a hole of 200, the second 400 to the right and 50 up.
fn two_rings() -> Session {
    let mut s = Session::with_document();
    for (x, y) in [(0.0, 0.0), (400.0, 50.0)] {
        run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(x, y, x + 300.0, y + 300.0)}));
        run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(x + 40.0, y + 50.0, x + 240.0, y + 250.0)}));
    }
    s
}

#[test]
fn a_ring_keeps_its_hole_when_it_is_aligned() {
    let apart = [(0.0, 0.0), (40.0, 50.0), (400.0, 50.0), (440.0, 100.0)];
    let left = [(0.0, 0.0), (40.0, 50.0), (0.0, 50.0), (40.0, 100.0)];
    for (what, targets, wanted) in [
        ("everything selected", json!({"glyph": "A", "shapes": [0, 1, 2, 3]}), left),
        ("nothing selected", json!({"glyph": "A"}), left),
        ("the outer paths alone", json!({"glyph": "A", "shapes": [0, 2]}), left),
        ("a hole and the other ring", json!({"glyph": "A", "shapes": [1, 2]}), left),
        // The paths of one ring move inside it.
        ("one ring", json!({"glyph": "A", "shapes": [0, 1]}), [(0.0, 0.0), (0.0, 50.0), (400.0, 50.0), (440.0, 100.0)]),
        ("one outer path", json!({"glyph": "A", "shapes": [0]}), apart),
    ] {
        let mut s = two_rings();
        run(&mut s, "transform.alignLeft", targets);
        assert_eq!(corners(&mut s, "A"), wanted, "{what}");
    }
    // Brought to the glyph, a ring that is selected whole stays one.
    let mut s = two_rings();
    run(&mut s, "transform.alignLeft", json!({"glyph": "A", "shapes": [2, 3], "to": "glyph"}));
    assert_eq!(corners(&mut s, "A"), left);
}

#[test]
fn transform_again_on_a_placed_image_leaves_the_letter_alone() {
    let mut s = two_rects();
    s.edit("place an image", |font| {
        font.glyph_mut("A")?.layers[0].info.image = Some(Image { path: Some("A.png".into()), ..Default::default() });
        Ok(())
    })
    .unwrap();
    let origin = json!([0, 0]);
    run(&mut s, "transform.rotateCounterclockwise", json!({"glyph": "A", "shapes": [0], "angle": 30, "origin": origin}));
    let before = nodes(&mut s, "A");
    run(&mut s, "transform.again", json!({"glyph": "A", "image": true}));
    assert_eq!(nodes(&mut s, "A"), before);
    let info = s.query("image.getInfo", &json!({"glyph": "A"})).unwrap();
    assert!((info["image"]["rotation"].as_f64().unwrap() - 30.0).abs() < 1e-6, "{info}");
}

#[test]
fn transform_again_repeats_the_last_turn_on_other_paths() {
    let mut s = two_rects();
    run_err(&mut s, "transform.again", json!({"glyph": "A"}));
    run(
        &mut s,
        "transform.scale",
        json!({"glyph": "A", "shapes": [0], "x": 50, "origin": {"mode": "box", "boxPoint": "bottomLeft"}, "matchLayers": false}),
    );
    let done = run(&mut s, "transform.again", json!({"glyph": "A", "shapes": [1]}));
    assert_eq!(done["repeated"]["command"], "transform.scale");
    assert_eq!(done["repeated"]["params"]["matchLayers"], false, "it stays with the one master");
    let nodes = nodes(&mut s, "A");
    assert_eq!((nodes[0][2], nodes[1][0], nodes[1][2]), ((50.0, 50.0), (200.0, 50.0), (225.0, 175.0)));
}

/// Every object is scaled and turned about its own center; a ring keeps its hole, and an anchor beside the one shape
/// that is drawn goes along with it once.
#[test]
fn transform_each_turns_and_scales_every_object_about_its_own_center() {
    let mut s = two_rects();
    let shapes = |extra: Value| {
        let mut p = json!({"glyph": "A", "shapes": [0, 1]});
        p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        p
    };
    let (before, steps) = (fonts(&s), undo_steps(&s));
    let idle = run(&mut s, "transform.each", shapes(json!({})));
    assert!(idle["changed"] == 0 && idle["message"].is_string() && fonts(&s) == before && undo_steps(&s) == steps);
    one_undo_step(&mut s, "transform.each", shapes(json!({"scaleX": 50, "scaleY": 100, "moveY": 10})));
    let all = nodes(&mut s, "A");
    assert_eq!((all[0][0], all[0][2]), ((25.0, 10.0), (75.0, 110.0)));
    assert_eq!((all[1][0], all[1][2]), ((213.0, 60.0), (238.0, 310.0)), "212.5 and 237.5, rounded");

    let mut s = two_rings();
    let sizes = |s: &mut Session| -> Vec<(f64, f64)> {
        let low = |list: &[f64]| list.iter().copied().fold(f64::INFINITY, f64::min);
        let high = |list: &[f64]| list.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let across = |path: Vec<(f64, f64)>| path.into_iter().map(|(x, _)| x).collect::<Vec<_>>();
        nodes(s, "A").into_iter().map(across).map(|x| (low(&x) + high(&x), high(&x) - low(&x))).collect()
    };
    let before = sizes(&mut s);
    run(&mut s, "transform.each", json!({"glyph": "A", "scaleX": 200}));
    let after = sizes(&mut s);
    for (was, is) in before.iter().zip(&after) {
        assert_eq!(is.1, 2.0 * was.1, "each path is twice as wide");
    }
    // A hole keeps its place in its ring: twice as far from the middle of the ring as before.
    for (ring, hole) in [(0, 1), (2, 3)] {
        assert_eq!(after[ring].0, before[ring].0, "the ring stays");
        assert_eq!(after[hole].0 - after[ring].0, 2.0 * (before[hole].0 - before[ring].0));
    }

    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(0.0, 0.0, 100.0, 100.0)}));
    run(&mut s, "anchor.add", json!({"glyph": "A", "name": "top", "x": 50, "y": 100}));
    let anchor = |s: &Session| s.font().unwrap().glyph("A").unwrap().layers[0].anchors.iter().find(|a| a.name == "top").map(|a| (a.x, a.y)).unwrap();
    let from = anchor(&s);
    run(&mut s, "transform.each", json!({"glyph": "A", "shapes": [0], "anchors": ["top"], "moveX": 30}));
    assert_eq!(anchor(&s), (from.0 + 30.0, from.1));
}
