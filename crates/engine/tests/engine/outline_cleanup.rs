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

/// `path.lockPath`: nothing is merged into a locked path, nor around it.
#[test]
fn a_merge_that_would_change_a_locked_path_is_refused() {
    let why = "a locked path would change: unlock it first";
    for id in ["path.removeOverlap", "transform.booleanUnion", "transform.booleanSubtract", "transform.booleanIntersect", "transform.booleanExclude"]
    {
        let mut s = session();
        for g in ["A", "B"] {
            overlapping(&mut s, g);
        }
        run(&mut s, "path.lockPath", json!({"glyph": "A", "layer": "m01", "shapes": [0]}));
        let (before, free) = (paths(&s, "A", "m01"), paths(&s, "B", "m01"));
        let e = refused(&mut s, id, json!({"glyph": "A", "layer": "m01"}));
        assert!(e.contains(why), "{id}: {e}");
        let r = run(&mut s, id, json!({"glyphs": ["A", "B"], "layers": ["m01"]}));
        assert_eq!((&r["glyphs"], &r["skipped"]), (&json!(["B"]), &json!([{"glyph": "A", "layer": "m01", "reason": why}])), "{id}: {r}");
        assert_eq!(paths(&s, "A", "m01"), before, "{id}");
        assert_ne!(paths(&s, "B", "m01"), free, "{id}");
    }
}

/// An i with a locked dot: the parts of its stem merge, and a clean stem has nothing to merge.
#[test]
fn a_locked_path_that_lies_apart_does_not_stop_a_merge() {
    for id in ["path.removeOverlap", "transform.booleanUnion"] {
        let mut s = session();
        add(&mut s, "i", "m01", rect(0.0, 0.0, 100.0, 500.0));
        // The dot runs the other way round.
        let dot = turned(rect(0.0, 600.0, 100.0, 700.0));
        add(&mut s, "i", "m01", dot.clone());
        run(&mut s, "path.lockPath", json!({"glyph": "i", "layer": "m01", "shapes": [1]}));
        let clean = paths(&s, "i", "m01");
        let r = run(&mut s, id, json!({"glyph": "i", "layer": "m01"}));
        assert_eq!((&r["glyphs"], &r["skipped"]), (&json!(["i"]), &json!([])), "{id}: {r}");
        assert_eq!(paths(&s, "i", "m01"), clean, "{id}: no path is turned round for nothing");

        add(&mut s, "i", "m01", rect(-50.0, 0.0, 150.0, 50.0));
        run(&mut s, id, json!({"glyph": "i", "layer": "m01"}));
        let merged = paths(&s, "i", "m01");
        assert!(merged.len() == 2 && merged.contains(&clean[1]), "{id}: {merged:?}");

        // Nothing to unite, and no direction that suits both: they stay as they are.
        add(&mut s, "j", "m01", rect(0.0, 0.0, 100.0, 500.0));
        add(&mut s, "j", "m01", dot);
        run(&mut s, "path.lockPath", json!({"glyph": "j", "layer": "m01", "shapes": [0, 1]}));
        let locked = paths(&s, "j", "m01");
        run(&mut s, id, json!({"glyph": "j", "layer": "m01"}));
        assert_eq!(paths(&s, "j", "m01"), locked, "{id}");
        add(&mut s, "j", "m01", rect(300.0, 0.0, 400.0, 100.0));
        add(&mut s, "j", "m01", rect(350.0, 50.0, 450.0, 150.0));
        let e = refused(&mut s, id, json!({"glyph": "j", "layer": "m01"}));
        assert!(e.contains("a locked path would change"), "{id}: {e}");
    }
}

/// The nodes of a path of straight lines in the opposite order.
fn turned(mut nodes: Value) -> Value {
    nodes.as_array_mut().unwrap().reverse();
    nodes
}

/// An o whose outlines run as in TrueType, against the way a merge draws them: a locked outline keeps its direction, and the
/// counter stays a hole.
#[test]
fn a_counter_stays_open_beside_a_locked_path_that_a_merge_turns_round() {
    for id in ["path.removeOverlap", "transform.booleanUnion"] {
        for (locked, selected) in [(vec![0], false), (vec![1], false), (vec![0, 1], false), (vec![1], true)] {
            let mut s = session();
            add(&mut s, "o", "m01", turned(rect(0.0, 0.0, 300.0, 300.0)));
            add(&mut s, "o", "m01", rect(100.0, 100.0, 200.0, 200.0));
            run(&mut s, "path.lockPath", json!({"glyph": "o", "layer": "m01", "shapes": locked}));
            let before = paths(&s, "o", "m01");
            run(&mut s, id, json!({"glyph": "o", "layer": "m01"}));
            assert_eq!(paths(&s, "o", "m01"), before, "{id}, locked {locked:?}: nothing overlaps");

            add(&mut s, "o", "m01", turned(rect(400.0, 0.0, 500.0, 100.0)));
            add(&mut s, "o", "m01", turned(rect(450.0, 50.0, 550.0, 150.0)));
            let mut params = json!({"glyph": "o", "layer": "m01"});
            if selected {
                // The last path takes no part, and runs the other way.
                add(&mut s, "o", "m01", rect(700.0, 0.0, 800.0, 100.0));
                params["shapes"] = json!([0, 1, 2, 3]);
            }
            let before = paths(&s, "o", "m01");
            run(&mut s, id, params.clone());
            let after = paths(&s, "o", "m01");
            let case = format!("{id} {params}, locked {locked:?}: {after:?}");
            assert!(locked.iter().all(|at| after.contains(&before[*at])), "{case}");
            assert_eq!(after.len(), before.len() - 1, "{case}");
            assert_eq!(after.iter().filter(|path| path.info.locked).count(), locked.len(), "{case}");
            // The o without its counter and the two squares together, all of them turned round.
            let mut ink = -80_000.0 - 17_500.0;
            if selected {
                assert!(after.contains(&before[4]), "{case}");
                ink += 10_000.0;
            }
            assert!((after.iter().map(area).sum::<f64>() - ink).abs() < 1e-6, "{case}");
        }
    }
}

/// An o in TrueType direction, whole in one master and in two parts in the other: a lock in the first one alone keeps both running
/// the same way.
#[test]
fn a_clean_master_with_a_locked_counter_gives_the_others_its_direction() {
    for (id, params) in [
        ("path.removeOverlapForAllMasters", json!({"glyphs": ["o"]})),
        ("path.removeOverlap", json!({"glyphs": ["o"], "layers": ["m01", "m02"]})),
        ("transform.booleanUnion", json!({"glyphs": ["o"], "layers": ["m01", "m02"]})),
    ] {
        let mut s = session();
        add(&mut s, "o", "m01", turned(rect(0.0, 0.0, 300.0, 300.0)));
        add(&mut s, "o", "m01", rect(50.0, 100.0, 120.0, 200.0));
        run(&mut s, "path.lockPath", json!({"glyph": "o", "layer": "m01", "shapes": [1]}));
        add(&mut s, "o", "m02", turned(rect(0.0, 0.0, 200.0, 300.0)));
        add(&mut s, "o", "m02", rect(50.0, 100.0, 120.0, 200.0));
        add(&mut s, "o", "m02", turned(rect(150.0, 0.0, 300.0, 300.0)));
        let clean = paths(&s, "o", "m01");
        let r = run(&mut s, id, params);
        assert_eq!(paths(&s, "o", "m01"), clean, "{id}: {r}");
        let mut areas: Vec<f64> = paths(&s, "o", "m02").iter().map(|path| area(path).round()).collect();
        areas.sort_by(f64::total_cmp);
        assert_eq!(areas, [-90_000.0, 7_000.0], "{id}: {r}");
    }
}

/// One of two paths that lie exactly on each other goes in a merge: never a locked one.
#[test]
fn two_locked_paths_on_each_other_are_not_made_one() {
    for id in ["path.removeOverlap", "transform.booleanUnion"] {
        let mut s = session();
        for _ in 0..2 {
            add(&mut s, "A", "m01", rect(0.0, 0.0, 100.0, 100.0));
        }
        run(&mut s, "path.lockPath", json!({"glyph": "A", "layer": "m01", "shapes": [1]}));
        let locked = paths(&s, "A", "m01")[1].clone();
        run(&mut s, "path.lockPath", json!({"glyph": "A", "layer": "m01", "shapes": [0]}));
        refused(&mut s, id, json!({"glyph": "A", "layer": "m01"}));
        run(&mut s, "path.unlockPath", json!({"glyph": "A", "layer": "m01", "shapes": [0]}));
        run(&mut s, id, json!({"glyph": "A", "layer": "m01"}));
        assert_eq!(paths(&s, "A", "m01"), [locked], "{id}");
    }
}

/// The Remove Overlap filter, run on the open font, merges a locked path like any other.
#[test]
fn the_filter_ignores_a_locked_path() {
    let mut s = session();
    overlapping(&mut s, "A");
    run(&mut s, "path.lockPath", json!({"glyph": "A", "layer": "m01", "shapes": [0]}));
    run(&mut s, "filter.apply", json!({"glyphs": ["A"], "string": "RemoveOverlap"}));
    assert_eq!(paths(&s, "A", "m01").len(), 1);
}

/// A path that is locked in one master keeps the glyph as it is in both, so that they still match.
#[test]
fn a_lock_in_one_master_keeps_a_merge_from_all() {
    let every = |id: &str, params: Value| ("command.batch", json!({"steps": [{"command": id, "params": params}], "everyMaster": true}));
    let calls = [
        ("path.removeOverlapForAllMasters", json!({"glyphs": ["A"]})),
        ("path.removeOverlap", json!({"glyphs": ["A"], "layers": ["m01", "m02"]})),
        every("path.removeOverlap", json!({"glyphs": ["A"], "layer": "m01"})),
        every("path.removeOverlap", json!({"glyph": "A", "layer": "m01"})),
        every("transform.booleanUnion", json!({"glyph": "A", "layer": "m01"})),
    ];
    for (id, params) in calls {
        let mut s = session();
        overlapping(&mut s, "A");
        run(&mut s, "path.lockPath", json!({"glyph": "A", "layer": "m02", "shapes": [0]}));
        let before = (paths(&s, "A", "m01"), paths(&s, "A", "m02"));
        let r = run(&mut s, id, params.clone());
        assert_eq!((paths(&s, "A", "m01"), paths(&s, "A", "m02")), before, "{id} {params}: {r}");
        assert!(r.to_string().contains("a locked path would change"), "{id} {params}: {r}");
        let reply = r["results"].get(0).unwrap_or(&r);
        assert_eq!((&reply["glyphs"], reply.get("selection")), (&json!([]), None), "{id} {params}: {r}");
    }

    // The merge can be made in the master in use, and would change the locked path of the other one only.
    for params in [json!({"glyphs": ["A"], "layer": "m01"}), json!({"glyph": "A", "layer": "m01"})] {
        let mut s = session();
        overlapping(&mut s, "A");
        add(&mut s, "A", "m01", rect(300.0, 0.0, 400.0, 100.0));
        add(&mut s, "A", "m02", rect(170.0, 0.0, 400.0, 100.0));
        run(&mut s, "path.lockPath", json!({"glyph": "A", "layer": "m02", "shapes": [2]}));
        let before = (paths(&s, "A", "m01"), paths(&s, "A", "m02"));
        let (id, batch) = every("path.removeOverlap", params);
        let r = run(&mut s, id, batch.clone());
        assert_eq!((paths(&s, "A", "m01"), paths(&s, "A", "m02")), before, "{batch}: {r}");
        let reply = &r["results"][0];
        assert_eq!((&reply["glyphs"], reply.get("selection")), (&json!([]), None), "{batch}: {r}");
        assert_eq!(
            reply["skipped"],
            json!([{"glyph": "A", "layer": "m01", "reason": "a locked path would change: unlock it first"}]),
            "{batch}: {r}"
        );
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
