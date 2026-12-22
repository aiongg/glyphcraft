//! Find and Replace Outline across masters and the request's edges: a pattern glyph read per
//! layer, the tolerance, locked paths, patterns that mix open and closed paths, and what Find
//! returns for `path.selectTunniLines`. The matching itself is tested next to the command
//! (`cmd/find_outline_tests.rs`).
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_model::{Path, Shape};
use glyphcraft_testkit::{rect, snapshot};
use serde_json::{Value, json};

const FIND: &str = "path.findOutlinePattern";
const REPLACE: &str = "path.replaceOutlinePattern";

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn run_err(s: &mut Session, id: &str, p: Value) -> String {
    let before = snapshot(s);
    let e = s.execute(id, &p).err().unwrap_or_else(|| panic!("{id} {p} succeeded")).to_string();
    assert_eq!(snapshot(s), before, "{id} {p} failed but changed the session");
    e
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

fn add(s: &mut Session, glyph: &str, layer: &str, nodes: Value) {
    run(s, "path.addPath", json!({"glyph": glyph, "layer": layer, "nodes": nodes}));
}

/// Two masters, `m01` and `m02`. Pattern glyph `a` is a 40-unit square on `m01` and an 80-unit
/// square on `m02`; replacement glyph `b` is a 10-unit and a 20-unit square. Glyph `i` holds the
/// 40-unit square at (100, 100) on `m01` and the 80-unit one at (200, 200) on `m02`.
fn two_master_session() -> Session {
    let mut s = Session::with_document();
    let id = run(&mut s, "font.master.add", json!({"name": "Bold"}))["master"]["id"].as_str().unwrap().to_string();
    assert_eq!(id, "m02");
    add(&mut s, "a", "m01", rect(0.0, 0.0, 40.0, 40.0));
    add(&mut s, "a", "m02", rect(0.0, 0.0, 80.0, 80.0));
    add(&mut s, "b", "m01", rect(0.0, 0.0, 10.0, 10.0));
    add(&mut s, "b", "m02", rect(0.0, 0.0, 20.0, 20.0));
    add(&mut s, "i", "m01", rect(100.0, 100.0, 140.0, 140.0));
    add(&mut s, "i", "m02", rect(200.0, 200.0, 280.0, 280.0));
    s
}

#[test]
fn a_pattern_glyph_gives_each_master_its_own_pattern() {
    let mut s = two_master_session();
    let r = run(&mut s, FIND, json!({"patternGlyph": "a", "glyph": "i"}));
    assert_eq!(r["count"], 2, "{r}");
    let layers: Vec<&str> = r["matches"].as_array().unwrap().iter().map(|m| m["layer"].as_str().unwrap()).collect();
    assert_eq!(layers, ["m01", "m02"]);
    assert_eq!(r["matches"][0]["transform"], json!([1.0, 0.0, 0.0, 1.0, 100.0, 100.0]));
    assert_eq!(r["matches"][1]["transform"], json!([1.0, 0.0, 0.0, 1.0, 200.0, 200.0]));

    // Search one layer only: the other master's square is not looked at.
    let one = run(&mut s, FIND, json!({"patternGlyph": "a", "glyph": "i", "layer": "m02"}));
    assert_eq!(one["count"], 1, "{one}");
    assert_eq!(one["matches"][0]["layer"], "m02");

    let r = run(&mut s, REPLACE, json!({"patternGlyph": "a", "replacementGlyph": "b", "glyph": "i"}));
    assert_eq!(r["replaced"], 2, "{r}");
    assert_eq!(xy(&paths(&s, "i", "m01")[0]), [(100.0, 100.0), (110.0, 100.0), (110.0, 110.0), (100.0, 110.0)]);
    assert_eq!(xy(&paths(&s, "i", "m02")[0]), [(200.0, 200.0), (220.0, 200.0), (220.0, 220.0), (200.0, 220.0)]);
    assert_eq!(paths(&s, "a", "m01").len() + paths(&s, "a", "m02").len(), 2, "the pattern glyph is left alone");
}

#[test]
fn replace_all_is_one_undo_step_across_masters() {
    let mut s = two_master_session();
    let steps = s.doc().unwrap().history.undo.len();
    run(&mut s, REPLACE, json!({"patternGlyph": "a", "replacementGlyph": "b"}));
    assert_eq!(s.doc().unwrap().history.undo.len(), steps + 1);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(xy(&paths(&s, "i", "m01")[0]).len(), 4);
    assert_eq!((paths(&s, "i", "m01")[0].nodes[1].x, paths(&s, "i", "m02")[0].nodes[1].x), (140.0, 280.0), "both masters are back");
}

#[test]
fn a_layer_the_pattern_glyph_lacks_is_skipped_and_listed() {
    let mut s = two_master_session();
    s.edit("drop the pattern's second layer", |f| {
        f.glyph_mut("a")?.layers.retain(|l| l.id != "m02");
        Ok(())
    })
    .unwrap();
    let r = run(&mut s, FIND, json!({"patternGlyph": "a", "glyph": "i"}));
    assert_eq!(r["count"], 1, "{r}");
    let skipped = r["skipped"].as_array().unwrap();
    assert_eq!(skipped.len(), 1, "{r}");
    assert_eq!(skipped[0]["layer"], "m02");
    assert!(skipped[0]["reason"].as_str().unwrap().contains("no layer `m02`"), "{r}");
}

#[test]
fn tolerance_decides_whether_a_nearly_equal_shape_matches() {
    let mut s = Session::with_document();
    let square = json!([{"nodes": rect(0.0, 0.0, 40.0, 40.0)}]);
    // 42 units wide: after the best translation every node is a unit from the pattern's.
    add(&mut s, "i", "m01", rect(100.0, 100.0, 142.0, 140.0));
    let strict = run(&mut s, FIND, json!({"pattern": square, "glyph": "i", "tolerance": 0.2}));
    assert_eq!(strict["count"], 0, "{strict}");
    let default = run(&mut s, FIND, json!({"pattern": square, "glyph": "i"}));
    assert_eq!(default["count"], 0, "the default tolerance is half a unit: {default}");
    let loose = run(&mut s, FIND, json!({"pattern": square, "glyph": "i", "tolerance": 3}));
    assert_eq!(loose["count"], 1, "{loose}");
    assert!(loose["matches"][0]["error"].as_f64().unwrap() > 0.0);
}

#[test]
fn locked_paths_are_not_searched_and_locked_glyphs_are_skipped_by_replace_only() {
    let mut s = Session::with_document();
    add(&mut s, "i", "m01", rect(0.0, 0.0, 40.0, 40.0));
    add(&mut s, "i", "m01", rect(100.0, 0.0, 140.0, 40.0));
    add(&mut s, "l", "m01", rect(0.0, 0.0, 40.0, 40.0));
    add(&mut s, "b", "m01", rect(0.0, 0.0, 10.0, 10.0));
    run(&mut s, "path.lockPath", json!({"glyph": "i", "shapes": [0]}));
    run(&mut s, "glyph.toggleLocked", json!({"glyphs": ["l"], "locked": true}));
    let square = json!([{"nodes": rect(0.0, 0.0, 40.0, 40.0)}]);

    let found = run(&mut s, FIND, json!({"pattern": square, "glyphs": ["i", "l"]}));
    assert_eq!(found["count"], 2, "{found}");
    let i: Vec<&Value> = found["matches"].as_array().unwrap().iter().filter(|m| m["glyph"] == "i").collect();
    assert_eq!(i.len(), 1, "the locked path is not matched");
    assert_eq!(i[0]["paths"][0]["shape"], 1);

    let r = run(&mut s, REPLACE, json!({"pattern": square, "replacementGlyph": "b", "glyphs": ["i", "l"]}));
    assert_eq!(r["replaced"], 1, "{r}");
    assert_eq!(r["skipped"], json!([{"glyph": "l", "reason": "the glyph is locked"}]));
    assert_eq!(paths(&s, "i", "m01")[0].nodes[1].x, 40.0, "the locked path is unchanged");
    assert_eq!(paths(&s, "i", "m01")[1].nodes[1].x, 110.0);
    assert_eq!(paths(&s, "l", "m01")[0].nodes[1].x, 40.0, "the locked glyph is unchanged");
}

#[test]
fn a_pattern_mixing_open_and_closed_paths_or_with_several_open_paths_cannot_replace() {
    let mut s = Session::with_document();
    add(&mut s, "i", "m01", rect(0.0, 0.0, 40.0, 40.0));
    let closed = json!({"nodes": rect(0.0, 0.0, 40.0, 40.0)});
    let line = json!({"closed": false, "nodes": [{"x": 0, "y": 0}, {"x": 50, "y": 0}]});
    let other = json!({"closed": false, "nodes": [{"x": 0, "y": 9}, {"x": 50, "y": 9}]});

    let e = run_err(&mut s, REPLACE, json!({"pattern": [closed, line], "replacement": [closed]}));
    assert!(e.contains("closed paths, or of one open path"), "{e}");
    let e = run_err(&mut s, REPLACE, json!({"pattern": [line, other], "replacement": [line]}));
    assert!(e.contains("closed paths, or of one open path"), "{e}");
}

#[test]
fn an_unknown_pattern_glyph_or_layer_is_refused_and_nothing_changes() {
    let mut s = two_master_session();
    let e = run_err(&mut s, FIND, json!({"patternGlyph": "nope"}));
    assert!(e.contains("no glyph"), "{e}");
    let e = run_err(&mut s, REPLACE, json!({"patternGlyph": "a", "replacementGlyph": "nope"}));
    assert!(e.contains("no glyph"), "{e}");
    let e = run_err(&mut s, REPLACE, json!({"patternGlyph": "a", "replacementGlyph": "b", "layer": "m09"}));
    assert!(e.contains("m09"), "{e}");
    let square = json!([{"nodes": [{"x": 0, "y": 0}, {"x": 9, "y": 0}, {"x": 9, "y": 9}]}]);
    for layers in [json!({"layer": "m09"}), json!({"layers": ["m01", "m09"]})] {
        let mut p = layers;
        p["pattern"] = square.clone();
        let e = run_err(&mut s, FIND, p);
        assert!(e.contains("m09"), "{e}");
    }
    let e = run_err(&mut s, FIND, json!({"pattern": [], "glyph": "i"}));
    assert!(!e.is_empty());
}

#[test]
fn select_tunni_lines_lists_curves_and_refuses_what_it_cannot_answer() {
    let mut s = Session::with_document();
    // A closed oval: four cubic segments, each with a Tunni point.
    add(&mut s, "O", "m01", glyphcraft_testkit::oval(300.0, 300.0, 200.0, 200.0));
    let r = run(&mut s, "path.selectTunniLines", json!({"glyph": "O"}));
    let segs = r["segments"].as_array().unwrap();
    assert_eq!(segs.len(), 4, "{r}");
    for seg in segs {
        assert!(seg["tunni"].is_array() && seg["tension"].is_array(), "{r}");
    }
    assert_eq!(r["selection"]["segments"].as_array().unwrap().len(), 4);

    // A straight-sided glyph has no curve segments.
    add(&mut s, "H", "m01", rect(0.0, 0.0, 40.0, 40.0));
    let r = run(&mut s, "path.selectTunniLines", json!({"glyph": "H"}));
    assert_eq!(r["segments"], json!([]));

    let e = run_err(&mut s, "path.selectTunniLines", json!({"glyphs": ["O"]}));
    assert!(e.contains("one glyph"), "{e}");
    let e = run_err(&mut s, "path.selectTunniLines", json!({}));
    assert!(e.contains("glyph"), "{e}");
    let e = run_err(&mut s, "path.selectTunniLines", json!({"glyph": "nope"}));
    assert!(!e.is_empty());
}
