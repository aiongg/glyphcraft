//! Servant nodes and the Power Nudge switch (M13.33): `path.setServantNode` and
//! `path.togglePowerNudge`. The drags that use them are tested in the tools crate and the shell.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::model::fc_keys::SERVANT;
use glyphcraft_engine::model::{Node, Shape};
use glyphcraft_engine::{EngineError, Session};
use glyphcraft_testkit::{snapshot, temp_dir};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn refused(s: &mut Session, id: &str, p: Value) -> EngineError {
    let before = snapshot(s);
    let e = s.execute(id, &p).err().unwrap_or_else(|| panic!("{id} {p} should fail"));
    assert_eq!(snapshot(s), before, "{id} failed but changed the session");
    e
}

/// Glyph A with one open curve: (0,0), handles (0,100) (50,200), (100,200) smooth, handles
/// (150,200) (200,250), (200,300).
fn curve() -> Session {
    let mut s = Session::with_document();
    let nodes = json!([
        {"x": 0, "y": 0},
        {"x": 0, "y": 100, "type": "offcurve"}, {"x": 50, "y": 200, "type": "offcurve"}, {"x": 100, "y": 200, "type": "curve", "smooth": true},
        {"x": 150, "y": 200, "type": "offcurve"}, {"x": 200, "y": 250, "type": "offcurve"}, {"x": 200, "y": 300, "type": "curve"},
    ]);
    run(&mut s, "path.addPath", json!({"glyph": "A", "closed": false, "nodes": nodes}));
    s
}

fn node(s: &Session, index: usize) -> Node {
    let font = s.font().unwrap();
    let master = font.default_master().unwrap().id.clone();
    match &font.glyph("A").unwrap().layer(&master).unwrap().shapes[0] {
        Shape::Path(p) => p.nodes[index].clone(),
        other => panic!("not a path: {other:?}"),
    }
}

fn axis(n: &Node) -> Option<String> {
    n.info.user_data.get(SERVANT)?.as_dict()?.get("axis")?.as_str().map(str::to_string)
}

#[test]
fn servant_nodes_are_declared_cleared_and_kept_by_glyphs_files() {
    let mut s = curve();
    let r = run(&mut s, "path.setServantNode", json!({"glyph": "A", "points": [[0, 3], [0, 6]], "axis": "x"}));
    assert_eq!(r["servants"], json!(2));
    assert_eq!(r["selection"]["points"], json!([[0, 3], [0, 6]]));
    assert_eq!((axis(&node(&s, 3)).as_deref(), axis(&node(&s, 6)).as_deref()), (Some("x"), Some("x")));
    assert_eq!(axis(&node(&s, 0)), None);

    // The same declaration again changes nothing; another axis replaces it.
    assert_eq!(run(&mut s, "path.setServantNode", json!({"glyph": "A", "points": [[0, 3]], "axis": "x"}))["servants"], json!(0));
    run(&mut s, "path.setServantNode", json!({"glyph": "A", "points": [[0, 3]], "axis": "y"}));
    assert_eq!(axis(&node(&s, 3)).as_deref(), Some("y"));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(axis(&node(&s, 3)).as_deref(), Some("x"), "one undo step per declaration");

    // A .glyphs file keeps the link in the node's user data.
    let dir = temp_dir("servant-nodes");
    let path = dir.join("Servants.glyphs");
    run(&mut s, "file.saveAs", json!({ "path": path }));
    let mut opened = Session::new();
    run(&mut opened, "file.open", json!({ "path": path }));
    assert_eq!(axis(&node(&opened, 3)).as_deref(), Some("x"));
    let _ = std::fs::remove_dir_all(&dir);

    // none clears it, and leaves no empty user data behind.
    run(&mut s, "path.setServantNode", json!({"glyph": "A", "points": [[0, 3], [0, 6]], "axis": "none"}));
    assert!(node(&s, 3).info.user_data.is_empty() && node(&s, 6).info.user_data.is_empty());
}

#[test]
fn set_servant_node_refuses_bad_targets_without_changing_anything() {
    let mut s = curve();
    for (params, needle) in [
        (json!({"glyph": "A", "points": [[0, 1]], "axis": "x"}), "handle"),
        (json!({"glyph": "A", "points": [[0, 3], [0, 99]], "axis": "x"}), "99"),
        (json!({"glyph": "A", "points": [[0, 3]], "axis": "diagonal"}), "axis"),
        (json!({"glyph": "A", "points": [], "axis": "x"}), "points"),
        (json!({"glyph": "A", "shapes": [0], "axis": "x"}), "points"),
    ] {
        let e = refused(&mut s, "path.setServantNode", params.clone());
        assert!(e.to_string().contains(needle), "{params}: {e}");
    }
    run(&mut s, "glyph.toggleLocked", json!({"glyphs": ["A"], "locked": true}));
    refused(&mut s, "path.setServantNode", json!({"glyph": "A", "points": [[0, 3]], "axis": "x"}));
}

#[test]
fn move_along_slant_is_off_at_first_and_lasts_in_the_settings() {
    let mut s = Session::new();
    assert_eq!(run(&mut s, "settings.get", json!({"id": "editing.moveAlongSlant"}))["value"], json!(false));
    assert_eq!(run(&mut s, "path.toggleMoveAlongSlant", json!({}))["on"], json!(true));
    assert_eq!(s.settings().get_bool("editing.moveAlongSlant"), Some(true));
    assert_eq!(run(&mut s, "path.toggleMoveAlongSlant", json!({"on": true}))["on"], json!(true), "on: true keeps it on");
    let listed = s.query("commands.availability", &json!({"ids": ["path.toggleMoveAlongSlant"]})).unwrap();
    let switch = listed["switches"].as_array().unwrap().iter().find(|w| w["id"] == "path.toggleMoveAlongSlant").unwrap();
    assert_eq!(switch["checked"], true);
    refused(&mut s, "path.toggleMoveAlongSlant", json!({"on": "yes"}));
}

#[test]
fn power_nudge_switches_and_lasts_in_the_settings() {
    let mut s = Session::new();
    assert_eq!(run(&mut s, "settings.get", json!({"id": "editing.powerNudge"}))["value"], json!(false));
    assert_eq!(run(&mut s, "path.togglePowerNudge", json!({}))["on"], json!(true));
    assert_eq!(s.settings().get_bool("editing.powerNudge"), Some(true));
    assert_eq!(run(&mut s, "path.togglePowerNudge", json!({}))["on"], json!(false));
    assert_eq!(run(&mut s, "path.togglePowerNudge", json!({"on": true}))["on"], json!(true));
    assert_eq!(run(&mut s, "path.togglePowerNudge", json!({"on": true}))["on"], json!(true), "on: true keeps it on");
    refused(&mut s, "path.togglePowerNudge", json!({"on": "yes"}));
    assert_eq!(run(&mut s, "settings.get", json!({"id": "editing.leverRatio"}))["value"], json!(6.0));
    run(&mut s, "settings.set", json!({"id": "editing.leverRatio", "value": 4}));
    assert!(s.execute("settings.set", &json!({"id": "editing.leverRatio", "value": 0.5})).is_err(), "the ratio is at least 1");
}

/// The point at `t` of the cubic `c`.
fn bez(c: [(f64, f64); 4], t: f64) -> (f64, f64) {
    let u = 1.0 - t;
    let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
    (0..4).fold((0.0, 0.0), |acc, i| (acc.0 + w[i] * c[i].0, acc.1 + w[i] * c[i].1))
}

/// How far `p` lies from the cubic `c` over the parameters `lo..=hi`, sampled finely.
fn off_curve(c: [(f64, f64); 4], lo: f64, hi: f64, p: (f64, f64)) -> f64 {
    (0..=20_000).map(|i| bez(c, lo + (hi - lo) * f64::from(i) / 20_000.0)).map(|q| (q.0 - p.0).hypot(q.1 - p.1)).fold(f64::INFINITY, f64::min)
}

/// Every point of the first path of A as (x, y).
fn path_points(s: &Session) -> Vec<(f64, f64)> {
    (0..7).map(|i| node(s, i)).map(|n| (n.x, n.y)).collect()
}

#[test]
fn slide_node_moves_a_node_along_its_curve_and_extends_an_open_end() {
    // One cubic (0,0) (0,200) (200,200) (200,0), cut in half at its smooth top (100,150).
    let whole = [(0.0, 0.0), (0.0, 200.0), (200.0, 200.0), (200.0, 0.0)];
    let mut s = Session::with_document();
    let nodes = json!([
        {"x": 0, "y": 0},
        {"x": 0, "y": 100, "type": "offcurve"}, {"x": 50, "y": 150, "type": "offcurve"}, {"x": 100, "y": 150, "type": "curve", "smooth": true},
        {"x": 150, "y": 150, "type": "offcurve"}, {"x": 200, "y": 100, "type": "offcurve"}, {"x": 200, "y": 0, "type": "curve"},
    ]);
    run(&mut s, "path.addPath", json!({"glyph": "A", "closed": false, "nodes": nodes}));
    let before = path_points(&s);

    // 10 units forward: the node lands 10 units further along the same curve, and both
    // segments still trace it.
    let r = run(&mut s, "path.slideNode", json!({"glyph": "A", "node": [0, 3], "distance": 10}));
    assert_eq!(r["selection"]["points"], json!([[0, 3]]), "the reply keeps the slid node selected");
    assert_eq!(r["moved"], json!(5));
    let p = path_points(&s);
    let top = p[3];
    assert!((top.0 - 110.0).abs() < 0.2 && off_curve(whole, 0.0, 1.0, top) < 0.05, "{top:?}");
    let first = [p[0], p[1], p[2], p[3]];
    let second = [p[3], p[4], p[5], p[6]];
    for i in 0..=10 {
        let t = f64::from(i) / 10.0;
        for part in [first, second] {
            let q = bez(part, t);
            assert!(off_curve(whole, 0.0, 1.0, q) < 0.05, "{q:?} left the curve");
        }
    }
    // One undo step puts it back.
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(path_points(&s), before);

    // Back past the open start: the path grows along its first curve, which still runs
    // through where it began.
    run(&mut s, "path.slideNode", json!({"glyph": "A", "node": [0, 0], "distance": -10}));
    let p = path_points(&s);
    assert!(p[0].1 < -9.0 && p[0].1 > -11.0 && p[0].0.abs() < 1.0, "{:?}", p[0]);
    let extended = [p[0], p[1], p[2], p[3]];
    assert!(off_curve(extended, 0.0, 1.0, (0.0, 0.0)) < 0.05);
    assert_eq!(p[3], (100.0, 150.0));

    // A handle, a zero distance and a missing node are refused without a change.
    refused(&mut s, "path.slideNode", json!({"glyph": "A", "node": [0, 1], "distance": 10}));
    refused(&mut s, "path.slideNode", json!({"glyph": "A", "node": [0, 3], "distance": 0}));
    refused(&mut s, "path.slideNode", json!({"glyph": "A", "node": [0, 30], "distance": 10}));
}

#[test]
fn slide_node_goes_the_way_the_distance_says_on_a_two_node_shape() {
    // Two half ellipses from (0,0) over (200,0) and back: seen from either node, both curves run to
    // the same node and mirror each other.
    let mut s = Session::with_document();
    let nodes = json!([
        {"x": 0, "y": 0, "type": "curve"},
        {"x": 0, "y": 100, "type": "offcurve"}, {"x": 200, "y": 100, "type": "offcurve"}, {"x": 200, "y": 0, "type": "curve"},
        {"x": 200, "y": -100, "type": "offcurve"}, {"x": 0, "y": -100, "type": "offcurve"},
    ]);
    run(&mut s, "path.addPath", json!({"glyph": "A", "closed": true, "nodes": nodes}));
    // Further than the segment is long: the node stops short of the other one, on the side asked for.
    for (distance, above) in [(1000, true), (-1000, false)] {
        let r = run(&mut s, "path.slideNode", json!({"glyph": "A", "node": [0, 0], "distance": distance}));
        let (x, y) = (r["node"][0].as_f64().unwrap(), r["node"][1].as_f64().unwrap());
        assert!(x > 190.0 && x < 200.0 && (y > 0.0) == above && y != 0.0, "{distance}: ({x}, {y})");
        run(&mut s, "edit.undo", json!({}));
    }
}
