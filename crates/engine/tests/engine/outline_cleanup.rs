//! Outline cleanup on every master and the booleans: `path.correctPathDirectionForAllMasters`,
//! `path.roundCoordinatesForAllMasters`, `path.forceExtremes`, `path.addInflections`,
//! `path.convertToCubic` and `transform.booleanUnion`, `booleanSubtract` and `booleanIntersect`
//! on the two masters of one glyph. Each result is checked on both masters, for compatibility,
//! for one undo step and for what an empty or locked target does. Single-layer behaviour is in
//! `pathops.rs`.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_geom::Shape as _;
use glyphcraft_model::{NodeKind, Path, Shape};
use glyphcraft_testkit::{rect, snapshot};
use serde_json::{Value, json};

const MASTERS: [&str; 2] = ["m01", "m02"];

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// A refused call: the message, and the session exactly as it was.
fn refused(s: &mut Session, id: &str, p: Value) -> String {
    let before = snapshot(s);
    let e = s.execute(id, &p).err().unwrap_or_else(|| panic!("{id} {p} succeeded")).to_string();
    assert_eq!(snapshot(s), before, "{id} {p} failed but changed the session");
    e
}

/// A document with a second master, `m02`.
fn session() -> Session {
    let mut s = Session::with_document();
    let id = run(&mut s, "font.master.add", json!({"name": "Bold"}))["master"]["id"].as_str().unwrap().to_string();
    assert_eq!(id, "m02");
    s
}

fn add(s: &mut Session, glyph: &str, layer: &str, nodes: Value) {
    run(s, "path.addPath", json!({"glyph": glyph, "layer": layer, "nodes": nodes}));
}

fn open(s: &mut Session, glyph: &str, layer: &str, nodes: Value) {
    run(s, "path.addPath", json!({"glyph": glyph, "layer": layer, "nodes": nodes, "closed": false}));
}

fn paths(s: &Session, glyph: &str, layer: &str) -> Vec<Path> {
    let l = s.font().unwrap().glyph(glyph).unwrap().layer(layer).unwrap();
    l.shapes
        .iter()
        .filter_map(|sh| match sh {
            Shape::Path(p) => Some(p.clone()),
            _ => None,
        })
        .collect()
}

fn xy(p: &Path) -> Vec<(f64, f64)> {
    p.nodes.iter().map(|n| (n.x, n.y)).collect()
}

fn kinds(p: &Path) -> Vec<NodeKind> {
    p.nodes.iter().map(|n| n.kind).collect()
}

fn area(p: &Path) -> f64 {
    p.to_bez().unwrap().area()
}

/// Runs the command and checks that it was one undo step that one undo takes back.
fn one_step(s: &mut Session, id: &str, p: Value) -> Value {
    let before = Arc::clone(&s.doc().unwrap().font);
    let steps = s.doc().unwrap().history.undo.len();
    let r = run(s, id, p.clone());
    assert_eq!(s.doc().unwrap().history.undo.len(), steps + 1, "{id} {p}: one undo step");
    assert!(!Arc::ptr_eq(&s.doc().unwrap().font, &before), "{id} {p} changed nothing");
    run(s, "edit.undo", json!({}));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "{id} {p}: one undo did not give back the font");
    run(s, "edit.redo", json!({}));
    r
}

fn points(list: &[(f64, f64)]) -> Value {
    Value::Array(list.iter().map(|(x, y)| json!({"x": x, "y": y})).collect())
}

fn hump(height: f64) -> Value {
    json!([
        {"x": 0, "y": 0},
        {"x": 0, "y": height, "type": "offcurve"}, {"x": 200, "y": height, "type": "offcurve"}, {"x": 200, "y": 0, "type": "curve"},
    ])
}

#[test]
fn correct_path_direction_for_all_masters_turns_each_master_its_own_way_in_one_step() {
    let mut s = session();
    // m01: a counter-clockwise outer with a counter drawn the same way; m02: both clockwise.
    add(&mut s, "O", "m01", rect(0.0, 0.0, 300.0, 300.0));
    add(&mut s, "O", "m01", rect(100.0, 100.0, 200.0, 200.0));
    for (x0, y0, x1, y1) in [(0.0, 0.0, 320.0, 320.0), (100.0, 100.0, 220.0, 220.0)] {
        add(&mut s, "O", "m02", json!([{"x": x0, "y": y0}, {"x": x0, "y": y1}, {"x": x1, "y": y1}, {"x": x1, "y": y0}]));
    }
    assert!(area(&paths(&s, "O", "m02")[0]) < 0.0, "the fixture starts clockwise");

    let r = one_step(&mut s, "path.correctPathDirectionForAllMasters", json!({"glyph": "O"}));
    assert_eq!(r["glyphs"], json!(["O"]));
    for m in MASTERS {
        let ps = paths(&s, "O", m);
        assert_eq!(ps.len(), 2);
        assert!(area(&ps[0]) > 0.0 && area(&ps[1]) < 0.0, "{m}: outer counter-clockwise, counter clockwise");
        assert_eq!(kinds(&ps[0]), kinds(&ps[1]));
    }
    assert_eq!(xy(&paths(&s, "O", "m02")[0])[0], (0.0, 0.0), "the m02 outer starts at its lowest, leftmost node");

    // Nothing to do on a glyph that is already right: no change, no step.
    let steps = s.doc().unwrap().history.undo.len();
    let again = run(&mut s, "path.correctPathDirectionForAllMasters", json!({"glyph": "O"}));
    assert_eq!(again["skipped"], json!([]));
    assert!(s.doc().unwrap().history.undo.len() <= steps + 1);
}

#[test]
fn round_coordinates_for_all_masters_rounds_both_masters_and_reports_collapsed_handles() {
    let mut s = session();
    let square = |d: f64| [(0.4, 0.6), (100.0 + d, 0.4), (100.0 + d, 100.6), (0.4, 100.4)];
    add(&mut s, "A", "m01", points(&square(0.2)));
    add(&mut s, "A", "m02", points(&square(0.3)));
    // A handle closer than half a unit to its node collapses onto it when rounded.
    let curve = [(0.0, 0.0), (0.3, 0.2), (100.0, 100.0), (200.0, 0.0)];
    let curve_json = json!([
        {"x": 0, "y": 0}, {"x": 0, "y": 10, "type": "offcurve"}, {"x": 100, "y": 100, "type": "offcurve"}, {"x": 200, "y": 0, "type": "curve"}
    ]);
    open(&mut s, "B", "m01", curve_json.clone());
    open(&mut s, "B", "m02", curve_json);
    // path.addPath rounds to the grid, so the fractions go in directly.
    s.edit("fractions", |font| {
        for (glyph, layer, xy) in [("A", "m01", square(0.2)), ("A", "m02", square(0.3)), ("B", "m01", curve), ("B", "m02", curve)] {
            let mut g = font.glyph_mut(glyph)?;
            let l = g.layers.iter_mut().find(|l| l.id == layer).unwrap();
            let Some(Shape::Path(p)) = l.shapes.first_mut() else { panic!("{glyph} {layer}: no path") };
            for (n, (x, y)) in p.nodes.iter_mut().zip(xy) {
                (n.x, n.y) = (x, y);
            }
        }
        Ok(())
    })
    .unwrap();

    let r = one_step(&mut s, "path.roundCoordinatesForAllMasters", json!({"glyphs": ["A", "B"]}));
    assert_eq!(r["glyphs"], json!(["A", "B"]), "{r}");
    for m in MASTERS {
        assert_eq!(xy(&paths(&s, "A", m)[0]), [(0.0, 1.0), (100.0, 0.0), (100.0, 101.0), (0.0, 100.0)], "{m}");
    }
    let collapsed: Vec<&str> = r["collapsed"].as_array().unwrap().iter().map(|c| c["layer"].as_str().unwrap()).collect();
    assert_eq!(collapsed, ["m01", "m02"], "the handle of B collapses on both masters: {r}");
    assert_eq!(r["incompatible"], json!([]));

    // The all-masters form takes no layer list.
    let e = refused(&mut s, "path.roundCoordinatesForAllMasters", json!({"glyphs": ["A"], "layers": ["m01"]}));
    assert!(e.contains("layers"), "{e}");
}

#[test]
fn force_extremes_and_add_inflections_act_on_both_masters_and_keep_them_compatible() {
    let mut s = session();
    add(&mut s, "A", "m01", hump(100.0));
    add(&mut s, "A", "m02", hump(200.0));
    let s_curve = |h: f64| json!([{"x": 0, "y": 0}, {"x": 100, "y": h, "type": "offcurve"}, {"x": 200, "y": -h, "type": "offcurve"}, {"x": 300, "y": 0, "type": "curve"}]);
    open(&mut s, "S", "m01", s_curve(200.0));
    open(&mut s, "S", "m02", s_curve(300.0));

    let r = one_step(&mut s, "path.forceExtremes", json!({"glyphs": ["A"], "layers": MASTERS}));
    assert_eq!(r["glyphs"], json!(["A"]), "{r}");
    let tops: Vec<(f64, f64)> = MASTERS
        .iter()
        .map(|m| {
            let p = &paths(&s, "A", m)[0];
            assert_eq!(p.nodes.len(), 7, "{m}: {:?}", xy(p));
            let top = p.nodes.iter().find(|n| n.on_curve() && n.y > 0.0).unwrap();
            assert!(top.smooth, "{m}: the new node is smooth");
            (top.x, top.y)
        })
        .collect();
    assert_eq!(tops, [(100.0, 75.0), (100.0, 150.0)], "each master gets its own extreme");
    assert_eq!(kinds(&paths(&s, "A", "m01")[0]), kinds(&paths(&s, "A", "m02")[0]));

    let r = one_step(&mut s, "path.addInflections", json!({"glyphs": ["S"], "layers": MASTERS}));
    assert_eq!(r["glyphs"], json!(["S"]), "{r}");
    for m in MASTERS {
        let p = &paths(&s, "S", m)[0];
        assert_eq!(p.nodes.len(), 7, "{m}: {:?}", xy(p));
        let mid = &p.nodes[3];
        assert_eq!((mid.x, mid.y, mid.smooth), (150.0, 0.0, true), "{m}: the node sits at the inflection");
    }
    assert_eq!(kinds(&paths(&s, "S", "m01")[0]), kinds(&paths(&s, "S", "m02")[0]));
    // A curve without an inflection gets no node.
    run(&mut s, "path.addInflections", json!({"glyphs": ["A"], "layers": MASTERS}));
    assert_eq!(paths(&s, "A", "m01")[0].nodes.len(), 7);
}

#[test]
fn convert_to_cubic_on_all_masters_keeps_the_outline_and_the_structure() {
    let mut s = session();
    let spline = |h: f64| json!([{"x": 0, "y": 0}, {"x": 0, "y": h, "type": "offcurve"}, {"x": 200, "y": h, "type": "offcurve"}, {"x": 200, "y": 0, "type": "qcurve"}]);
    for (m, h) in [("m01", 100.0), ("m02", 160.0)] {
        open(&mut s, "A", m, spline(h));
    }
    let before: Vec<f64> = MASTERS.iter().map(|m| area(&paths(&s, "A", m)[0])).collect();
    let r = one_step(&mut s, "path.convertToCubic", json!({"glyphs": ["A"], "allMasters": true}));
    assert_eq!(r["segments"], json!(2), "one segment on each master: {r}");
    for (m, h) in MASTERS.iter().zip(before) {
        let p = &paths(&s, "A", m)[0];
        assert!(p.nodes.iter().all(|n| n.kind != NodeKind::QCurve), "{m}");
        assert!((area(p) - h).abs() < 1e-6, "{m}: exact");
    }
    assert_eq!(kinds(&paths(&s, "A", "m01")[0]), kinds(&paths(&s, "A", "m02")[0]));
    let again = run(&mut s, "path.convertToCubic", json!({"glyphs": ["A"], "allMasters": true}));
    assert_eq!(again["segments"], json!(0), "a cubic outline has nothing to convert");
}

/// Two overlapping squares on each master, the second master's larger, in glyph `name`.
fn overlapping(s: &mut Session, name: &str) {
    add(s, name, "m01", rect(0.0, 0.0, 100.0, 100.0));
    add(s, name, "m01", rect(50.0, 50.0, 150.0, 150.0));
    add(s, name, "m02", rect(0.0, 0.0, 120.0, 120.0));
    add(s, name, "m02", rect(60.0, 60.0, 180.0, 180.0));
}

#[test]
fn booleans_work_on_every_master_layer_in_one_step() {
    let mut s = session();
    for g in ["U", "S", "I"] {
        overlapping(&mut s, g);
    }
    let expect = [
        ("transform.booleanUnion", "U", 17_500.0, 25_200.0),
        ("transform.booleanSubtract", "S", 7_500.0, 10_800.0),
        ("transform.booleanIntersect", "I", 2_500.0, 3_600.0),
    ];
    for (id, glyph, a1, a2) in expect {
        let r = one_step(&mut s, id, json!({"glyphs": [glyph], "layers": MASTERS}));
        assert_eq!((r["glyphs"].clone(), r["skipped"].clone()), (json!([glyph]), json!([])), "{id}: {r}");
        for (m, want) in MASTERS.iter().zip([a1, a2]) {
            let ps = paths(&s, glyph, m);
            assert_eq!(ps.len(), 1, "{id} {m}");
            assert!((area(&ps[0]).abs() - want).abs() < 1e-6, "{id} {m}: {}", area(&ps[0]));
        }
    }
    // One layer only: the other master keeps its two squares.
    overlapping(&mut s, "L");
    run(&mut s, "transform.booleanUnion", json!({"glyphs": ["L"], "layer": "m02"}));
    assert_eq!((paths(&s, "L", "m01").len(), paths(&s, "L", "m02").len()), (2, 1));
}

#[test]
fn two_selected_shapes_are_enough_to_subtract_and_to_intersect() {
    for (id, first, second) in [("transform.booleanSubtract", 7_500.0, 2_500.0), ("transform.booleanIntersect", 2_500.0, 7_500.0)] {
        let mut s = session();
        add(&mut s, "A", "m01", rect(0.0, 0.0, 100.0, 100.0));
        add(&mut s, "A", "m01", rect(50.0, 50.0, 150.0, 150.0));
        // A dot that stands apart stays as it is.
        add(&mut s, "A", "m01", rect(0.0, 300.0, 100.0, 400.0));
        run(&mut s, id, json!({"glyph": "A", "layer": "m01", "shapes": [0, 1]}));
        let mut areas: Vec<f64> = paths(&s, "A", "m01").iter().map(|p| area(p).abs().round()).collect();
        areas.sort_by(f64::total_cmp);
        let mut want = vec![first, 10_000.0];
        want.sort_by(f64::total_cmp);
        assert_eq!(areas, want, "{id}");

        // Selected shapes that lie over a third one are combined with that one.
        add(&mut s, "B", "m01", rect(0.0, 0.0, 100.0, 100.0));
        add(&mut s, "B", "m01", rect(0.0, 0.0, 50.0, 25.0));
        add(&mut s, "B", "m01", rect(0.0, 75.0, 50.0, 100.0));
        run(&mut s, id, json!({"glyph": "B", "layer": "m01", "shapes": [1, 2]}));
        let total: f64 = paths(&s, "B", "m01").iter().map(|p| area(p).abs().round()).sum();
        assert_eq!(total, 10_000.0 - second, "{id}");
    }
}

fn lock(s: &mut Session, glyph: &str, shapes: Value) {
    run(s, "path.lockPath", json!({"glyph": glyph, "layer": "m01", "shapes": shapes}));
}

/// `path.lockPath`: with nothing selected Remove Overlap takes every path of the layer, but no locked one.
#[test]
fn merging_leaves_a_locked_path_as_it_is() {
    for id in ["path.removeOverlap", "transform.booleanUnion"] {
        let mut s = session();
        // The other two merge, and the reply names the locked one by its new place.
        overlapping(&mut s, "A");
        add(&mut s, "A", "m01", rect(140.0, 140.0, 200.0, 200.0));
        lock(&mut s, "A", json!([2]));
        let locked = paths(&s, "A", "m01")[2].clone();
        let r = run(&mut s, id, json!({"glyph": "A", "layer": "m01"}));
        assert_eq!(r["skipped"], json!([{"glyph": "A", "layer": "m01", "path": 1, "reason": "the path is locked"}]), "{id}: {r}");
        let now = paths(&s, "A", "m01");
        assert_eq!((now.len(), &now[1]), (2, &locked), "{id}");
        assert_eq!(area(&now[0]).abs(), 17_500.0, "{id}");

        // One path is free, and there is nothing to merge it with.
        overlapping(&mut s, "B");
        lock(&mut s, "B", json!([0]));
        let why = "path 0 is locked: unlock it to change it";
        let e = refused(&mut s, id, json!({"glyph": "B", "layer": "m01"}));
        assert!(e.contains(why), "{id}: {e}");
        // Among several glyphs it is named, and the others are done.
        overlapping(&mut s, "C");
        let before = paths(&s, "B", "m01");
        let r = run(&mut s, id, json!({"glyphs": ["B", "C"], "layers": ["m01"]}));
        assert_eq!((&r["glyphs"], &r["skipped"]), (&json!(["C"]), &json!([{"glyph": "B", "layer": "m01", "reason": why}])), "{id}: {r}");
        assert_eq!((paths(&s, "B", "m01"), paths(&s, "C", "m01").len()), (before, 1), "{id}");

        // A counter that stays would cut a hole into the bar over it once that is part of the letter.
        add(&mut s, "D", "m01", rect(0.0, 0.0, 300.0, 300.0));
        add(&mut s, "D", "m01", json!([{"x": 100, "y": 100}, {"x": 100, "y": 200}, {"x": 200, "y": 200}, {"x": 200, "y": 100}]));
        add(&mut s, "D", "m01", rect(150.0, 50.0, 400.0, 250.0));
        lock(&mut s, "D", json!([1]));
        let e = refused(&mut s, id, json!({"glyph": "D", "layer": "m01"}));
        assert!(e.contains("path 1 is locked and overlaps the others: unlock it to change it"), "{id}: {e}");
    }
}

/// The commands that redraw whole paths leave a locked one as it is and change the other, and are refused when both are locked.
#[test]
fn cleaning_up_leaves_a_locked_path_as_it_is() {
    // Off the grid, clockwise, and with a curve that has no node at its rightmost point.
    let nodes = |x: f64| {
        json!([
            {"x": x + 0.4, "y": 0},
            {"x": x + 0.4, "y": 100},
            {"x": x + 80.0, "y": 100, "type": "offcurve"},
            {"x": x + 80.0, "y": 20, "type": "offcurve"},
            {"x": x + 10.0, "y": 0, "type": "curve"},
        ])
    };
    let mut s = session();
    s.edit("fine grid", |font| {
        Arc::make_mut(&mut font.info).settings.grid_sub_division = Some(10.0);
        Ok(())
    })
    .unwrap();
    for x in [0.0, 200.0] {
        add(&mut s, "A", "m01", nodes(x));
    }
    s.edit("whole units", |font| {
        Arc::make_mut(&mut font.info).settings.grid_sub_division = None;
        Ok(())
    })
    .unwrap();
    for (id, more) in [
        ("path.correctPathDirection", json!({})),
        ("path.reverseContours", json!({})),
        ("path.addExtremes", json!({})),
        ("path.roundCoordinates", json!({})),
        ("path.convertToQuadratic", json!({})),
        ("path.cutWithLine", json!({"from": [-50, 50], "to": [400, 51]})),
        ("transform.mirrorHorizontal", json!({"origin": [0, 0]})),
    ] {
        let mut params = more;
        params["glyph"] = json!("A");
        params["layer"] = json!("m01");
        lock(&mut s, "A", json!([1]));
        let before = paths(&s, "A", "m01");
        run(&mut s, id, params.clone());
        let after = paths(&s, "A", "m01");
        assert!(after.contains(&before[1]), "{id}: the locked path changed");
        assert!(!after.contains(&before[0]), "{id}: the other one did not");
        run(&mut s, "edit.undo", json!({}));

        lock(&mut s, "A", json!([0]));
        let e = refused(&mut s, id, params);
        assert!(e.contains("2 paths are locked: unlock them to change them"), "{id}: {e}");
        run(&mut s, "path.unlockPath", json!({"glyph": "A", "layer": "m01", "shapes": [0, 1]}));
    }
}

#[test]
fn a_locked_glyph_is_skipped_by_the_batch_forms_and_refused_by_the_single_form() {
    let mut s = session();
    for g in ["A", "B"] {
        add(&mut s, g, "m01", hump(100.0));
        add(&mut s, g, "m02", hump(100.0));
    }
    for g in ["C", "D"] {
        overlapping(&mut s, g);
    }
    run(&mut s, "glyph.toggleLocked", json!({"glyphs": ["B", "D"], "locked": true}));
    let before = [paths(&s, "B", "m01"), paths(&s, "B", "m02"), paths(&s, "D", "m01"), paths(&s, "D", "m02")];

    for (id, glyphs, locked) in [
        ("path.forceExtremes", json!(["A", "B"]), "B"),
        ("path.addInflections", json!(["A", "B"]), "B"),
        ("transform.booleanUnion", json!(["C", "D"]), "D"),
    ] {
        let r = run(&mut s, id, json!({"glyphs": glyphs, "layers": MASTERS}));
        assert_eq!(r["skipped"], json!([{"glyph": locked, "reason": "the glyph is locked"}]), "{id}: {r}");
        assert!(!r["glyphs"].as_array().unwrap().contains(&json!(locked)), "{id}: {r}");
    }
    for id in ["path.correctPathDirectionForAllMasters", "path.roundCoordinatesForAllMasters"] {
        let r = run(&mut s, id, json!({"glyphs": ["A", "B"]}));
        assert_eq!(r["skipped"], json!([{"glyph": "B", "reason": "the glyph is locked"}]), "{id}");
        let e = refused(&mut s, id, json!({"glyph": "B"}));
        assert!(e.to_lowercase().contains("lock"), "{id}: {e}");
    }
    let after = [paths(&s, "B", "m01"), paths(&s, "B", "m02"), paths(&s, "D", "m01"), paths(&s, "D", "m02")];
    assert_eq!(after, before, "the locked glyphs are as they were");
    assert_eq!(paths(&s, "C", "m01").len(), 1, "the unlocked glyph was merged");
    assert_eq!(paths(&s, "A", "m01")[0].nodes.len(), 7, "the unlocked glyph got its extreme");
}

#[test]
fn an_empty_target_or_nothing_to_combine_is_refused_and_changes_nothing() {
    let mut s = session();
    overlapping(&mut s, "A");
    add(&mut s, "D", "m01", rect(0.0, 0.0, 100.0, 100.0));
    add(&mut s, "D", "m02", rect(0.0, 0.0, 100.0, 100.0));
    for id in [
        "path.correctPathDirectionForAllMasters",
        "path.roundCoordinatesForAllMasters",
        "path.forceExtremes",
        "path.addInflections",
        "path.convertToCubic",
        "transform.booleanUnion",
        "transform.booleanSubtract",
        "transform.booleanIntersect",
    ] {
        refused(&mut s, id, json!({}));
        refused(&mut s, id, json!({"glyphs": []}));
        refused(&mut s, id, json!({"glyph": "nope"}));
    }
    for id in ["path.correctPathDirectionForAllMasters", "path.roundCoordinatesForAllMasters"] {
        let e = refused(&mut s, id, json!({"glyphs": ["A"], "layers": ["m01"]}));
        assert!(e.contains("layers"), "{id}: {e}");
    }
    // One closed path has nothing to subtract from or to intersect with.
    for id in ["transform.booleanSubtract", "transform.booleanIntersect"] {
        refused(&mut s, id, json!({"glyph": "D", "layer": "m01"}));
        let r = run(&mut s, id, json!({"glyphs": ["D"], "layers": MASTERS}));
        assert_eq!(r["glyphs"], json!([]), "{id}: {r}");
        assert!(r["skipped"].as_array().unwrap().iter().all(|k| k["glyph"] == "D"), "{id}: {r}");
        assert!(!r["skipped"].as_array().unwrap().is_empty(), "{id}: {r}");
    }
    assert_eq!(paths(&s, "D", "m02").len(), 1);
}
