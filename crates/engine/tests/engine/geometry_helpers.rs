//! Path geometry helpers (`cmd/geometry_helpers.rs`, `segment_reshape.rs`, `tension.rs`): the
//! outline each command gives on a hand-computed path, one undo step, the glyph and layer it
//! addresses (and only those), refusals that change nothing, and quadratic paths that stay
//! quadratic where a command keeps the shape.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Guide, NodeKind, Shape};
use glyphcraft_testkit::{oval, rect};
use serde_json::{Value, json};

type Outline = Vec<Vec<(f64, f64, NodeKind)>>;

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

fn outline(s: &Session, glyph: &str, layer: &str) -> Outline {
    s.font()
        .unwrap()
        .glyph(glyph)
        .unwrap()
        .layer(layer)
        .unwrap()
        .shapes
        .iter()
        .filter_map(|sh| match sh {
            Shape::Path(p) => Some(p.nodes.iter().map(|n| (n.x, n.y, n.kind)).collect()),
            _ => None,
        })
        .collect()
}

fn xy(o: &Outline, path: usize) -> Vec<(f64, f64)> {
    o[path].iter().map(|n| (n.0, n.1)).collect()
}

fn near(a: (f64, f64), b: (f64, f64), tol: f64) -> bool {
    (a.0 - b.0).abs() <= tol && (a.1 - b.1).abs() <= tol
}

fn line(points: &[(f64, f64)]) -> Value {
    Value::Array(points.iter().map(|(x, y)| json!({"x": x, "y": y})).collect())
}

fn node(x: f64, y: f64, kind: &str) -> Value {
    json!({"x": x, "y": y, "type": kind})
}

/// Glyph `A` with the given paths on both masters' layers and glyph `B` with them on Regular.
fn fixture(paths: &[(Value, bool)]) -> (Session, [String; 2]) {
    let mut s = Session::with_document();
    run(&mut s, "font.axes.add", json!({}));
    run(&mut s, "font.master.add", json!({"name": "Bold"}));
    let ids = {
        let m = &s.font().unwrap().masters;
        [m[0].id.clone(), m[1].id.clone()]
    };
    for (nodes, closed) in paths {
        run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": nodes, "closed": closed}));
        run(&mut s, "path.addPath", json!({"glyph": "A", "layer": ids[1], "nodes": nodes, "closed": closed}));
        run(&mut s, "path.addPath", json!({"glyph": "B", "nodes": nodes, "closed": closed}));
    }
    (s, ids)
}

/// Runs `id` on `params` for A's Bold layer and checks that exactly that layer changed, in one
/// undo step that undo takes back; then runs it on A's first master (the default) and returns the
/// outline it made there.
fn on_the_addressed_layer_only(paths: &[(Value, bool)], id: &str, params: Value) -> Outline {
    let (mut s, ids) = fixture(paths);
    let start = outline(&s, "A", &ids[0]);
    let with = |extra: Value| {
        let mut p = params.clone();
        p["glyph"] = json!("A");
        for (k, v) in extra.as_object().unwrap() {
            p[k] = v.clone();
        }
        p
    };

    let before = fonts(&s);
    let steps = undo_steps(&s);
    run(&mut s, id, with(json!({"layer": ids[1]})));
    assert_eq!(undo_steps(&s), steps + 1, "{id} is one undo step");
    assert_ne!(outline(&s, "A", &ids[1]), start, "{id} changed the named layer");
    assert_eq!(outline(&s, "A", &ids[0]), start, "{id} left A's other master alone");
    assert_eq!(outline(&s, "B", &ids[0]), start, "{id} left B alone");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(fonts(&s), before, "{id} undone");

    run(&mut s, id, with(json!({})));
    assert_ne!(outline(&s, "A", &ids[0]), start, "{id} changed the default layer");
    assert_eq!(outline(&s, "A", &ids[1]), start, "{id} left Bold alone");
    assert_eq!(outline(&s, "B", &ids[0]), start, "{id} left B alone");
    outline(&s, "A", &ids[0])
}

#[test]
fn make_arc_turns_a_corner_segment_into_a_quarter_circle() {
    // The path arrives at (0, 0) going right and leaves (100, 100) going up: a quarter of the
    // circle about (0, 100).
    let path = line(&[(-100.0, 0.0), (0.0, 0.0), (100.0, 100.0), (100.0, 200.0)]);
    let o = on_the_addressed_layer_only(&[(path.clone(), false)], "path.makeArc", json!({"segments": [[0, 2]]}));
    assert_eq!(o[0].len(), 6, "{:?}", o[0]);
    assert_eq!(
        (o[0][1].2, o[0][2].2, o[0][3].2, o[0][4].2),
        (NodeKind::Line, NodeKind::OffCurve, NodeKind::OffCurve, NodeKind::Curve),
        "a cubic arc"
    );
    assert!(near((o[0][2].0, o[0][2].1), (55.23, 0.0), 1.0) && near((o[0][3].0, o[0][3].1), (100.0, 44.77), 1.0), "{:?}", o[0]);
    assert_eq!((xy(&o, 0)[1], xy(&o, 0)[4]), ((0.0, 0.0), (100.0, 100.0)), "the end nodes stay");

    // A straight two-node path has the same direction at both ends: no such arc.
    let (mut s, _) = fixture(&[(line(&[(0.0, 0.0), (100.0, 100.0)]), false)]);
    run_err(&mut s, "path.makeArc", json!({"glyph": "A", "segments": [[0, 1]]}));
    run_err(&mut s, "path.makeArc", json!({"glyph": "A", "segments": []}));
    run_err(&mut s, "path.makeArc", json!({"glyph": "A", "segments": [[5, 1]]}));
}

#[test]
fn make_arc_joins_the_ends_of_two_open_paths() {
    // Two horizontal strokes, one above the other, both drawn to the right: their right ends face
    // the same way, so the arc between them is half a circle about (300, 200) through (400, 200).
    let strokes = [(line(&[(100.0, 100.0), (300.0, 100.0)]), false), (line(&[(100.0, 300.0), (300.0, 300.0)]), false)];
    let o = on_the_addressed_layer_only(&strokes, "path.makeArc", json!({"ends": [[0, 1], [1, 1]]}));
    assert_eq!(o.len(), 1, "the two paths become one: {o:?}");
    let pts = xy(&o, 0);
    assert_eq!(pts.len(), 9, "{:?}", o[0]);
    assert_eq!((pts[0], pts[1], pts[7], pts[8]), ((100.0, 100.0), (300.0, 100.0), (300.0, 300.0), (100.0, 300.0)), "the strokes stay: {pts:?}");
    assert!(near(pts[4], (400.0, 200.0), 0.5) && o[0][4].2 == NodeKind::Curve, "a node at the middle of the half circle: {:?}", o[0]);
    assert_eq!(
        (o[0][2].2, o[0][3].2, o[0][5].2, o[0][6].2, o[0][7].2),
        (NodeKind::OffCurve, NodeKind::OffCurve, NodeKind::OffCurve, NodeKind::OffCurve, NodeKind::Curve)
    );

    // A stroke ending at (100, 0) going right and one starting at (200, 100) going up: a quarter
    // of the circle about (100, 100), the order of `ends` not mattering.
    let corner = [(line(&[(0.0, 0.0), (100.0, 0.0)]), false), (line(&[(200.0, 100.0), (200.0, 200.0)]), false)];
    let o = on_the_addressed_layer_only(&corner, "path.makeArc", json!({"ends": [[1, 0], [0, 1]]}));
    assert_eq!(o.len(), 1, "{o:?}");
    assert_eq!(o[0].len(), 6, "{:?}", o[0]);
    assert!(near(xy(&o, 0)[2], (155.23, 0.0), 1.0) && near(xy(&o, 0)[3], (200.0, 44.77), 1.0), "{:?}", o[0]);
    assert_eq!((xy(&o, 0)[4], o[0][4].2), ((200.0, 100.0), NodeKind::Curve));
}

#[test]
fn make_arc_closes_an_open_path_and_refuses_what_is_not_two_open_ends() {
    // A C open to the right: the arc from its last node back to its first bulges right, half an
    // ellipse through (150, 50), and the path closes.
    let c = [(line(&[(100.0, 100.0), (0.0, 100.0), (0.0, 0.0), (100.0, 0.0)]), false)];
    let (mut s, ids) = fixture(&c);
    run(&mut s, "path.makeArc", json!({"glyph": "A", "ends": [[0, 3], [0, 0]]}));
    let o = outline(&s, "A", &ids[0]);
    let path = &s.font().unwrap().glyph("A").unwrap().layer(&ids[0]).unwrap().shapes[0];
    assert!(matches!(path, Shape::Path(p) if p.closed), "the path is closed");
    assert_eq!(o[0].len(), 9, "{:?}", o[0]);
    assert!(xy(&o, 0).iter().any(|q| near(*q, (150.0, 50.0), 0.5)), "{:?}", o[0]);

    let (mut s, _) = fixture(&[(line(&[(0.0, 0.0), (100.0, 0.0), (200.0, 0.0)]), false), (line(&[(0.0, 100.0), (100.0, 100.0)]), false)]);
    let e = run_err(&mut s, "path.makeArc", json!({"glyph": "A", "ends": [[0, 1], [1, 0]]}));
    assert!(e.contains("not an open end"), "a middle node: {e}");
    // Both strokes drawn to the right: the first's end and the second's start have no arc between them.
    run_err(&mut s, "path.makeArc", json!({"glyph": "A", "ends": [[0, 2], [1, 0]]}));
    run_err(&mut s, "path.makeArc", json!({"glyph": "A", "ends": [[0, 2], [0, 2]]}));
    run_err(&mut s, "path.makeArc", json!({"glyph": "A", "ends": [[0, 2]]}));
    run_err(&mut s, "path.makeArc", json!({"glyph": "A", "ends": [[0, 2], [1, 1]], "segments": [[0, 2]]}));
    run_err(&mut s, "path.makeArc", json!({"glyph": "A", "ends": [[0, 2], [9, 0]]}));

    // Ends that lie on each other, and the ends of a closed path.
    let (mut s, _) = fixture(&[(line(&[(0.0, 0.0), (100.0, 0.0)]), false), (line(&[(100.0, 0.0), (100.0, 100.0)]), false)]);
    let e = run_err(&mut s, "path.makeArc", json!({"glyph": "A", "ends": [[0, 1], [1, 0]]}));
    assert!(e.contains("lie on each other"), "{e}");
    let (mut s, _) = fixture(&[(rect(0.0, 0.0, 100.0, 100.0), true)]);
    run_err(&mut s, "path.makeArc", json!({"glyph": "A", "ends": [[0, 0], [0, 3]]}));
}

#[test]
fn make_parallel_turns_the_moved_segment_about_its_other_end() {
    // Segment [1, 1] runs from (0, 50) to (60, 80), 67.08 long; the other lies along the x axis.
    let (mut s, ids) = fixture(&[(line(&[(0.0, 0.0), (100.0, 0.0)]), false), (line(&[(0.0, 50.0), (60.0, 80.0)]), false)]);
    let before = fonts(&s);
    let steps = undo_steps(&s);
    run(&mut s, "path.makeParallel", json!({"glyph": "A", "layer": ids[1], "segments": [[0, 1], [1, 1]]}));
    assert_eq!(undo_steps(&s), steps + 1);
    let bold = outline(&s, "A", &ids[1]);
    assert_eq!(xy(&bold, 1)[0], (0.0, 50.0), "the other end stays");
    assert!(near(xy(&bold, 1)[1], (67.0, 50.0), 1.0), "{:?}", xy(&bold, 1));
    assert_eq!(xy(&outline(&s, "A", &ids[0]), 1)[1], (60.0, 80.0), "the other master stays");
    assert_eq!(xy(&outline(&s, "B", &ids[0]), 1)[1], (60.0, 80.0), "the other glyph stays");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(fonts(&s), before);

    // Four on-curve nodes by `points`: the last one moves.
    run(&mut s, "path.makeParallel", json!({"glyph": "B", "points": [[0, 0], [0, 1], [1, 0], [1, 1]]}));
    let b = outline(&s, "B", &ids[0]);
    assert!(near(xy(&b, 1)[1], (67.0, 50.0), 1.0), "{:?}", xy(&b, 1));

    let e = run_err(&mut s, "path.makeParallel", json!({"glyph": "A", "points": [[0, 0], [0, 1], [1, 0]]}));
    assert!(e.contains("four") || e.contains("segments"), "{e}");
    run_err(&mut s, "path.makeParallel", json!({"glyph": "A", "segments": [[0, 1]]}));

    // Four points whose two straight segments share a node: neither can turn to run parallel to the other.
    let corner = line(&[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0)]);
    let (mut s, _) = fixture(&[(corner, false), (line(&[(300.0, 0.0), (400.0, 0.0)]), false)]);
    let e = run_err(&mut s, "path.makeParallel", json!({"glyph": "A", "points": [[0, 1], [0, 2], [1, 0], [0, 0]]}));
    assert!(e.contains("share a node"), "{e}");
}

#[test]
fn insert_node_at_adds_nodes_on_the_crossing_and_keeps_the_outline() {
    let square = rect(0.0, 0.0, 100.0, 100.0);
    let o = on_the_addressed_layer_only(&[(square.clone(), true)], "path.insertNodeAt", json!({"segment": [0, 1], "x": 50}));
    assert_eq!(xy(&o, 0), [(0.0, 0.0), (50.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)]);

    // A y line through a curve: both crossings of an oval, the shape unchanged.
    let (mut s, ids) = fixture(&[(oval(200.0, 200.0, 100.0, 100.0), true)]);
    let r = run(&mut s, "path.insertNodeAt", json!({"glyph": "A", "segment": [0, 3], "y": 250}));
    assert_eq!(r["nodes"].as_array().unwrap().len(), 1, "{r}");
    let a = outline(&s, "A", &ids[0]);
    assert_eq!(a[0].len(), 12 + 3, "one node and one handle more on each side");
    assert!(a[0].iter().any(|n| (n.1 - 250.0).abs() < 0.5 && n.2 == NodeKind::Curve), "{:?}", a[0]);

    // Refused, changing nothing: no crossing, only the end nodes, both lines, neither line.
    let (mut s, _) = fixture(&[(square, true)]);
    run_err(&mut s, "path.insertNodeAt", json!({"glyph": "A", "segment": [0, 1], "x": 500}));
    run_err(&mut s, "path.insertNodeAt", json!({"glyph": "A", "segment": [0, 1], "x": 100}));
    run_err(&mut s, "path.insertNodeAt", json!({"glyph": "A", "segment": [0, 1], "x": 50, "y": 0}));
    run_err(&mut s, "path.insertNodeAt", json!({"glyph": "A", "segment": [0, 1]}));
    run_err(&mut s, "path.insertNodeAt", json!({"glyph": "A", "segment": [3, 1], "x": 50}));
}

#[test]
fn insert_node_at_keeps_a_quadratic_segment_quadratic() {
    let quad = json!([node(0.0, 0.0, "line"), node(100.0, 200.0, "offcurve"), node(200.0, 0.0, "qcurve")]);
    let (mut s, ids) = fixture(&[(quad, false)]);
    let before = fonts(&s);
    let steps = undo_steps(&s);
    // The curve peaks at (100, 100): the line y = 50 crosses it twice.
    run(&mut s, "path.insertNodeAt", json!({"glyph": "A", "segment": [0, 2], "y": 50}));
    assert_eq!(undo_steps(&s), steps + 1);
    let a = outline(&s, "A", &ids[0]);
    assert!(a[0].len() > 3);
    assert!(a[0].iter().all(|n| n.2 != NodeKind::Curve), "no cubic segment appears: {:?}", a[0]);
    assert!(a[0].iter().filter(|n| n.2 == NodeKind::QCurve).count() >= 2, "{:?}", a[0]);
    assert_eq!(outline(&s, "A", &ids[1])[0].len(), 3, "Bold stays");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(fonts(&s), before);
}

#[test]
fn name_contour_names_the_path_on_the_addressed_layer_only() {
    let (mut s, ids) = fixture(&[(rect(0.0, 0.0, 100.0, 100.0), true), (rect(200.0, 0.0, 300.0, 100.0), true)]);
    let named = |s: &Session, glyph: &str, layer: &str, shape: usize| {
        let g = s.font().unwrap().glyph(glyph).unwrap().layer(layer).unwrap().shapes[shape].clone();
        serde_json::to_string(&g).unwrap().contains("bowl")
    };
    let before = fonts(&s);
    let steps = undo_steps(&s);
    let r = run(&mut s, "path.nameContour", json!({"glyph": "A", "layer": ids[1], "path": 1, "name": "bowl"}));
    assert_eq!(r["name"], json!("bowl"));
    assert_eq!(undo_steps(&s), steps + 1);
    assert!(named(&s, "A", &ids[1], 1));
    assert!(!named(&s, "A", &ids[1], 0), "the other path is not named");
    assert!(!named(&s, "A", &ids[0], 1), "Regular is not named");
    assert!(!named(&s, "B", &ids[0], 1), "B is not named");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(fonts(&s), before);

    run(&mut s, "path.nameContour", json!({"glyph": "A", "path": 0, "name": "bowl"}));
    assert!(named(&s, "A", &ids[0], 0));
    let r = run(&mut s, "path.nameContour", json!({"glyph": "A", "path": 0, "name": ""}));
    assert_eq!(r["name"], Value::Null);
    assert!(!named(&s, "A", &ids[0], 0), "an empty name removes it");

    run_err(&mut s, "path.nameContour", json!({"glyph": "A", "path": 2, "name": "x"}));
    run_err(&mut s, "path.nameContour", json!({"glyph": "A", "path": 0, "name": "a\u{7}b"}));
    run_err(&mut s, "path.nameContour", json!({"glyph": "A", "path": 0, "name": "x".repeat(256)}));
    run_err(&mut s, "path.nameContour", json!({"glyph": "A", "name": "x"}));
}

#[test]
fn round_to_cluster_snaps_coordinates_within_the_distance_to_the_common_value() {
    // x: 0, 100, 101, 0; y: 0, 0, 100, 101. Each pair at 100 and 101 is one cluster; a tie
    // between the two values goes to the lower one.
    let skew = line(&[(0.0, 0.0), (100.0, 0.0), (101.0, 100.0), (0.0, 101.0)]);
    let o = on_the_addressed_layer_only(&[(skew.clone(), true)], "path.roundToCluster", json!({}));
    assert_eq!(xy(&o, 0), [(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)]);

    // Nothing within reach: nothing changes.
    let (mut s, _) = fixture(&[(skew, true)]);
    let before = fonts(&s);
    let r = run(&mut s, "path.roundToCluster", json!({"glyph": "A", "within": 0}));
    assert_eq!(r["moved"], json!(0));
    assert_eq!(fonts(&s), before);
    run_err(&mut s, "path.roundToCluster", json!({"glyph": "A", "within": 20000}));
    run_err(&mut s, "path.roundToCluster", json!({"glyph": "nope"}));
}

#[test]
fn space_points_puts_the_points_at_equal_steps() {
    let path = line(&[(0.0, 0.0), (10.0, 0.0), (40.0, 0.0), (90.0, 0.0)]);
    let o = on_the_addressed_layer_only(&[(path.clone(), false)], "path.spacePoints", json!({"points": [[0, 0], [0, 1], [0, 2], [0, 3]]}));
    assert_eq!(xy(&o, 0), [(0.0, 0.0), (30.0, 0.0), (60.0, 0.0), (90.0, 0.0)]);

    // One node goes to the middle of its neighbours.
    let (mut s, ids) = fixture(&[(line(&[(0.0, 0.0), (20.0, 30.0), (100.0, 0.0)]), false)]);
    let r = run(&mut s, "path.spacePoints", json!({"glyph": "A", "points": [[0, 1]]}));
    assert!(r["selection"].is_object(), "{r}");
    assert_eq!(xy(&outline(&s, "A", &ids[0]), 0), [(0.0, 0.0), (50.0, 30.0), (100.0, 0.0)]);

    let (mut s, _) = fixture(&[(path, false)]);
    run_err(&mut s, "path.spacePoints", json!({"glyph": "A", "points": [[0, 0], [0, 1]]}));
    run_err(&mut s, "path.spacePoints", json!({"glyph": "A", "points": [[0, 0], [0, 1], [0, 9]]}));
    run_err(&mut s, "path.spacePoints", json!({"glyph": "A"}));
}

#[test]
fn find_intersections_adds_nodes_where_paths_cross_on_the_addressed_layer_only() {
    let both = [(rect(0.0, 0.0, 100.0, 100.0), true), (rect(50.0, 50.0, 150.0, 150.0), true)];
    let o = on_the_addressed_layer_only(&both, "path.findIntersections", json!({}));
    assert_eq!((o[0].len(), o[1].len()), (6, 6));
    for p in 0..2 {
        assert!(xy(&o, p).contains(&(100.0, 50.0)) && xy(&o, p).contains(&(50.0, 100.0)), "{:?}", xy(&o, p));
    }

    // Paths that do not meet: nothing is added and nothing recorded.
    let (mut s, _) = fixture(&[(rect(0.0, 0.0, 10.0, 10.0), true), (rect(50.0, 50.0, 60.0, 60.0), true)]);
    let before = fonts(&s);
    let r = run(&mut s, "path.findIntersections", json!({"glyph": "A"}));
    assert_eq!(r["added"], json!(0));
    assert_eq!(fonts(&s), before);
    run_err(&mut s, "path.findIntersections", json!({"glyph": "nope"}));

    // A locked glyph is refused whole.
    s.edit("lock", |f| {
        f.glyph_mut("B")?.info.locked = true;
        Ok(())
    })
    .unwrap();
    let e = run_err(&mut s, "path.findIntersections", json!({"glyph": "B"}));
    assert!(e.contains("locked"), "{e}");
}

#[test]
fn slice_along_guide_cuts_along_a_local_or_a_global_guide() {
    let (mut s, ids) = fixture(&[(rect(0.0, 0.0, 100.0, 100.0), true)]);
    s.edit("guides", |f| {
        let mut a = f.glyph_mut("A")?;
        for l in a.layers.iter_mut() {
            l.info.guides.push(Guide { x: 50.0, y: 0.0, angle: 90.0, ..Guide::default() });
        }
        drop(a);
        if let Some(m) = std::sync::Arc::make_mut(&mut f.masters).get_mut(0) {
            m.guides.push(Guide { x: 25.0, y: 0.0, angle: 90.0, ..Guide::default() });
        }
        Ok(())
    })
    .unwrap();
    let start = outline(&s, "A", &ids[0]);
    let before = fonts(&s);
    let steps = undo_steps(&s);

    // The Bold layer is cut at 50 and nothing else is.
    run(&mut s, "guide.sliceContours", json!({"glyph": "A", "layer": ids[1], "guide": {"scope": "local", "index": 0}}));
    assert_eq!(undo_steps(&s), steps + 1);
    let bold = outline(&s, "A", &ids[1]);
    assert_eq!(bold.len(), 2, "two halves: {bold:?}");
    assert!(bold.iter().all(|p| p.iter().all(|n| n.0 <= 50.0) || p.iter().all(|n| n.0 >= 50.0)), "{bold:?}");
    assert_eq!(outline(&s, "A", &ids[0]), start);
    assert_eq!(outline(&s, "B", &ids[0]), start);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(fonts(&s), before);

    // `addPointsOnly` adds the two nodes on the line and keeps one path.
    run(&mut s, "guide.sliceContours", json!({"glyph": "A", "guide": {"scope": "local", "index": 0}, "addPointsOnly": true}));
    let a = outline(&s, "A", &ids[0]);
    assert_eq!(a.len(), 1);
    assert_eq!(a[0].len(), 6);
    assert!(a[0].iter().filter(|n| n.0 == 50.0).count() == 2, "{:?}", a[0]);
    run(&mut s, "edit.undo", json!({}));

    // A global guide belongs to the master of the layer.
    run(&mut s, "guide.sliceContours", json!({"glyph": "A", "guide": {"scope": "global", "index": 0}}));
    let a = outline(&s, "A", &ids[0]);
    assert_eq!(a.len(), 2);
    assert!(a.iter().any(|p| p.iter().all(|n| n.0 <= 25.0)), "{a:?}");
    run(&mut s, "edit.undo", json!({}));

    run_err(&mut s, "guide.sliceContours", json!({"glyph": "A", "guide": {"scope": "local", "index": 4}}));
    run_err(&mut s, "guide.sliceContours", json!({"glyph": "A", "guide": {"scope": "global", "index": 4}}));
    run_err(&mut s, "guide.sliceContours", json!({"glyph": "A"}));
    run_err(&mut s, "guide.sliceContours", json!({"glyph": "A", "guide": {"scope": "local", "index": 0}, "points": [[0, 0]]}));
}

/// The cubic path from (0, 0) to (100, 0) with handles (30, 100) and (70, 100): its point at
/// t = 0.5 is (50, 75).
fn arch() -> Value {
    json!([node(0.0, 0.0, "line"), node(30.0, 100.0, "offcurve"), node(70.0, 100.0, "offcurve"), node(100.0, 0.0, "curve")])
}

fn bezier_mid(o: &[(f64, f64, NodeKind)]) -> (f64, f64) {
    let p = |i: usize| (o[i].0, o[i].1);
    let (a, b, c, d) = (p(0), p(1), p(2), p(3));
    (0.125 * a.0 + 0.375 * b.0 + 0.375 * c.0 + 0.125 * d.0, 0.125 * a.1 + 0.375 * b.1 + 0.375 * c.1 + 0.125 * d.1)
}

#[test]
fn reshape_segment_lands_the_point_at_t_on_the_target_keeping_the_directions() {
    let o = on_the_addressed_layer_only(&[(arch(), false)], "path.reshapeSegment", json!({"segment": [0, 3], "t": 0.5, "to": [50, 90]}));
    assert_eq!((xy(&o, 0)[0], xy(&o, 0)[3]), ((0.0, 0.0), (100.0, 0.0)), "the end nodes stay");
    assert!(near(bezier_mid(&o[0]), (50.0, 90.0), 1.5), "{:?}", o[0]);
    // The handles stay on their lines: (30, 100) is 3.33 times as high as wide.
    let (h1, h2) = (xy(&o, 0)[1], xy(&o, 0)[2]);
    assert!((h1.1 / h1.0 - 100.0 / 30.0).abs() < 0.15, "{h1:?}");
    assert!(((100.0 - h2.0) / h2.1 - 30.0 / 100.0).abs() < 0.02, "{h2:?}");

    // A straight segment is not changed; bad arguments are refused and change nothing.
    let (mut s, _) = fixture(&[(line(&[(0.0, 0.0), (100.0, 0.0)]), false), (arch(), false)]);
    let before = fonts(&s);
    let r = run(&mut s, "path.reshapeSegment", json!({"glyph": "A", "segment": [0, 1], "t": 0.5, "to": [50, 10]}));
    assert_eq!(r["changed"], json!(false));
    assert_eq!(fonts(&s), before);
    run_err(&mut s, "path.reshapeSegment", json!({"glyph": "A", "segment": [1, 3], "t": 0.0, "to": [50, 90]}));
    run_err(&mut s, "path.reshapeSegment", json!({"glyph": "A", "segment": [1, 3], "t": 1.5, "to": [50, 90]}));
    run_err(&mut s, "path.reshapeSegment", json!({"glyph": "A", "segment": [1, 9], "t": 0.5, "to": [50, 90]}));
    run_err(&mut s, "path.reshapeSegment", json!({"glyph": "A", "segment": [1, 3], "t": 0.5}));
}

#[test]
fn reshape_segment_keeps_a_quadratic_segment_quadratic() {
    let quad = json!([node(0.0, 0.0, "line"), node(50.0, 100.0, "offcurve"), node(100.0, 0.0, "qcurve")]);
    let o = on_the_addressed_layer_only(&[(quad, false)], "path.reshapeSegment", json!({"segment": [0, 2], "t": 0.5, "to": [50, 80]}));
    let kinds: Vec<NodeKind> = o[0].iter().map(|n| n.2).collect();
    assert_eq!(kinds, [NodeKind::Line, NodeKind::OffCurve, NodeKind::QCurve], "still one quadratic segment");
    // The midpoint of a quadratic is a quarter of each end plus half the handle.
    let (a, h, b) = (o[0][0], o[0][1], o[0][2]);
    let mid = (0.25 * a.0 + 0.5 * h.0 + 0.25 * b.0, 0.25 * a.1 + 0.5 * h.1 + 0.25 * b.1);
    assert!(near(mid, (50.0, 80.0), 1.5), "{mid:?}");
}

#[test]
fn set_curve_tension_sets_both_handles_to_the_percentage_of_the_corner_distance() {
    // The oval's first quarter runs from (300, 200) to (200, 300); its handle lines meet at
    // (300, 300), 100 from each node.
    let (mut s, ids) = fixture(&[(oval(200.0, 200.0, 100.0, 100.0), true)]);
    let before = fonts(&s);
    let steps = undo_steps(&s);
    let all_before = outline(&s, "A", &ids[0]);
    let r = run(&mut s, "path.setCurveTension", json!({"glyph": "A", "layer": ids[1], "tension": 80}));
    assert_eq!(r["segments"], json!(4), "{r}");
    assert_eq!(undo_steps(&s), steps + 1);
    let bold = outline(&s, "A", &ids[1]);
    assert!(near((bold[0][1].0, bold[0][1].1), (300.0, 280.0), 1.0) && near((bold[0][2].0, bold[0][2].1), (280.0, 300.0), 1.0), "{:?}", bold[0]);
    assert_eq!(outline(&s, "A", &ids[0]), all_before, "Regular stays");
    assert_eq!(outline(&s, "B", &ids[0]), all_before, "B stays");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(fonts(&s), before);

    // One segment, named by its end node.
    let r = run(&mut s, "path.setCurveTension", json!({"glyph": "A", "segments": [[0, 3]], "tension": 80}));
    assert_eq!(r["segments"], json!(1));
    let a = outline(&s, "A", &ids[0]);
    assert!(near((a[0][1].0, a[0][1].1), (300.0, 280.0), 1.0), "{:?}", a[0]);
    assert_eq!(a[0][4], all_before[0][4], "the next segment's handle is the same");
    run(&mut s, "edit.undo", json!({}));

    // Relative: each handle moves by the step from its own tension (55 %).
    run(&mut s, "path.setCurveTension", json!({"glyph": "A", "tension": 10, "relative": true}));
    let a = outline(&s, "A", &ids[0]);
    assert!(near((a[0][1].0, a[0][1].1), (300.0, 265.0), 1.5), "{:?}", a[0]);

    run_err(&mut s, "path.setCurveTension", json!({"glyph": "A", "tension": 0}));
    run_err(&mut s, "path.setCurveTension", json!({"glyph": "A", "tension": 101}));
    run_err(&mut s, "path.setCurveTension", json!({"glyph": "nope", "tension": 50}));
}

/// A smooth node at (100, 100) with handles (100, 70) and (100, 160) between two curves.
fn uneven() -> Value {
    json!([
        node(0.0, 0.0, "line"),
        node(0.0, 60.0, "offcurve"),
        node(100.0, 70.0, "offcurve"),
        json!({"x": 100, "y": 100, "type": "curve", "smooth": true}),
        node(100.0, 160.0, "offcurve"),
        node(150.0, 200.0, "offcurve"),
        node(200.0, 200.0, "curve"),
    ])
}

#[test]
fn harmonize_nodes_slides_the_node_along_its_handles_and_leaves_the_handles() {
    let o = on_the_addressed_layer_only(&[(uneven(), false)], "path.harmonizeNodes", json!({"points": [[0, 3]]}));
    let (n, before) = (o[0][3], 100.0);
    assert_eq!(n.0, 100.0, "the node stays on the handle line");
    assert!(n.1 != before && n.1 > 70.0 && n.1 < 160.0, "moved between the handles: {n:?}");
    assert_eq!((xy(&o, 0)[2], xy(&o, 0)[4]), ((100.0, 70.0), (100.0, 160.0)), "the handles stay");

    // A node that is not smooth is refused.
    let (mut s, _) = fixture(&[(uneven(), false)]);
    let before = fonts(&s);
    let e = run_err(&mut s, "path.harmonizeNodes", json!({"glyph": "A", "points": [[0, 0]]}));
    assert!(e.contains("smooth"), "{e}");
    assert_eq!(fonts(&s), before);
    run_err(&mut s, "path.harmonizeNodes", json!({"glyph": "A", "points": [[0, 40]]}));
}

#[test]
fn harmonize_handles_divides_the_handle_lengths_and_keeps_the_node_and_their_sum() {
    let o = on_the_addressed_layer_only(&[(uneven(), false)], "path.harmonizeHandles", json!({"points": [[0, 3]]}));
    assert_eq!(xy(&o, 0)[3], (100.0, 100.0), "the node stays");
    let (inn, out) = (100.0 - o[0][2].1, o[0][4].1 - 100.0);
    assert_eq!((o[0][2].0, o[0][4].0), (100.0, 100.0), "the handles stay on their line");
    assert!(((inn + out) - 90.0).abs() <= 1.0, "the sum of the lengths stays: {inn} + {out}");
    assert!((inn - 30.0).abs() > 0.5, "the lengths changed: {inn}, {out}");

    let (mut s, _) = fixture(&[(uneven(), false)]);
    run(&mut s, "path.harmonizeHandles", json!({"glyph": "A", "order": "g2"}));
    run(&mut s, "edit.undo", json!({}));
    // Where no lengths make the rate of curvature change equal, g3 refuses.
    let e = run_err(&mut s, "path.harmonizeHandles", json!({"glyph": "A", "order": "g3"}));
    assert!(e.contains("curvature"), "{e}");
    run_err(&mut s, "path.harmonizeHandles", json!({"glyph": "A", "order": "g4"}));
    run_err(&mut s, "path.harmonizeHandles", json!({"glyph": "A", "points": [[0, 40]]}));
}

#[test]
fn align_nodes_to_extremes_moves_a_smooth_node_onto_the_extreme_beside_it() {
    let smooth = |x: f64, y: f64| json!({"x": x, "y": y, "type": "curve", "smooth": true});
    let off = |x: f64, y: f64| node(x, y, "offcurve");
    // A circle of radius 100 about (200, 200) whose first node stands 20 degrees above its right extreme.
    let turned = json!([
        smooth(294.0, 234.0),
        off(280.0, 274.0),
        off(242.0, 300.0),
        smooth(200.0, 300.0),
        off(145.0, 300.0),
        off(100.0, 255.0),
        smooth(100.0, 200.0),
        off(100.0, 145.0),
        off(145.0, 100.0),
        smooth(200.0, 100.0),
        off(269.0, 100.0),
        off(318.0, 169.0)
    ]);
    let all = json!({"points": [[0, 0], [0, 3]]});
    let o = on_the_addressed_layer_only(&[(turned.clone(), true)], "path.alignNodesToExtremes", all);
    let o = xy(&o, 0);
    assert!(near(o[0], (300.0, 200.0), 1.0), "the node is at the extreme: {o:?}");
    assert_eq!((o[1].0, o[11].0), (o[0].0, o[0].0), "both handles are upright: {o:?}");
    assert!(near(o[1], (300.0, 255.0), 3.0) && near(o[11], (300.0, 145.0), 3.0), "the shape stays a circle: {o:?}");
    assert_eq!(&o[3..10], &[(200.0, 300.0), (145.0, 300.0), (100.0, 255.0), (100.0, 200.0), (100.0, 145.0), (145.0, 100.0), (200.0, 100.0)]);

    // A curve that rises all the way has no extreme beside its smooth node: that is listed, and is no failure.
    let rising = json!([
        node(0.0, 0.0, "line"),
        off(10.0, 50.0),
        off(70.0, 70.0),
        smooth(100.0, 100.0),
        off(130.0, 130.0),
        off(190.0, 150.0),
        node(200.0, 200.0, "curve")
    ]);
    let (mut s, _) = fixture(&[(turned.clone(), true), (rising, false)]);
    let r = run(&mut s, "path.alignNodesToExtremes", json!({"glyph": "A"}));
    assert_eq!((&r["aligned"], &r["unchanged"][0]["node"]), (&json!(1), &json!([1, 3])), "{r}");
    let steps = undo_steps(&s);
    let r = run(&mut s, "path.alignNodesToExtremes", json!({"glyph": "A"}));
    assert_eq!(r["aligned"], json!(0), "a second run finds every node in place: {r}");
    assert_eq!(undo_steps(&s), steps);

    // The same node is smooth in one master and a corner in the other: the step changes the first and leaves the second.
    let (mut s, ids) = fixture(&[(turned, true)]);
    let corner = json!({"glyph": "A", "layer": ids[1], "points": [[0, 0]], "to": "corner"});
    run(&mut s, "path.toggleNodeType", corner);
    let step = |layer: &str| json!({"command": "path.alignNodesToExtremes", "params": {"glyph": "A", "layer": layer, "points": [[0, 0]]}});
    let r = run(&mut s, "command.batch", json!({"steps": [step(&ids[0]), step(&ids[1])]}));
    assert_eq!((&r["results"][0]["aligned"], &r["results"][1]["aligned"]), (&json!(1), &json!(0)), "{r}");
}
