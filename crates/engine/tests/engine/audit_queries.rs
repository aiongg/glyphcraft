//! `audit.glyphsWithIssue` and `audit.quickOutlineErrors` (H.qa.4): fixtures are built in code.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::metric;
use glyphcraft_testkit::rect;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn add(s: &mut Session, glyph: &str, points: &[(f64, f64)]) {
    let nodes: Vec<Value> = points.iter().map(|&(x, y)| json!({"x": x, "y": y})).collect();
    run(s, "path.addPath", json!({"glyph": glyph, "nodes": nodes, "closed": true}));
}

#[test]
fn glyphs_with_issue_lists_each_glyph_once_in_font_order() {
    let mut s = Session::with_document();
    add(&mut s, "A", &[(0.0, 0.0), (100.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)]);
    add(&mut s, "B", &[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)]);
    add(&mut s, "C", &[(0.0, 0.0), (100.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)]);
    let undo = s.doc().unwrap().history.undo.len();
    let r = run(&mut s, "audit.glyphsWithIssue", json!({"check": "check.outlines.coincidentPoints"}));
    assert_eq!(r["glyphs"], json!(["A", "C"]));
    assert_eq!(r["count"], 2);
    // Nothing is kept or changed.
    assert_eq!(s.doc().unwrap().history.undo.len(), undo);
    assert!(s.execute("audit.results", &json!({})).is_err());

    let r = run(&mut s, "audit.glyphsWithIssue", json!({"check": "check.outlines.coincidentPoints", "masters": []}));
    assert_eq!(r["count"], 0);
    assert!(s.execute("audit.glyphsWithIssue", &json!({"check": "check.outlines.nope"})).is_err());
    assert!(s.execute("audit.glyphsWithIssue", &json!({"check": "check.files.tableOrder"})).is_err());
}

#[test]
fn quick_outline_errors_finds_overlapping_points_and_near_straight_lines() {
    let mut s = Session::with_document();
    // The bottom edge is 0.23° off horizontal; the others are exact.
    add(&mut s, "A", &[(0.0, 0.0), (500.0, 2.0), (500.0, 700.0), (0.0, 700.0)]);
    add(&mut s, "B", &[(0.0, 0.0), (100.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)]);
    run(&mut s, "path.addPath", json!({"glyph": "C", "nodes": rect(0.0, 0.0, 100.0, 100.0)}));

    let a = run(&mut s, "audit.quickOutlineErrors", json!({"glyph": "A"}));
    assert_eq!(a["count"], 1);
    let seg = &a["nearSegments"][0];
    assert_eq!(seg["kind"], "horizontal");
    assert_eq!(seg["segment"], json!([0, 1]));
    assert_eq!(seg["points"], json!([[0, 0], [0, 1]]));
    assert!(a["overlappingPoints"].as_array().unwrap().is_empty());
    // A narrower tolerance leaves it out.
    assert_eq!(run(&mut s, "audit.quickOutlineErrors", json!({"glyph": "A", "maxAngle": 0.1}))["count"], 0);

    let b = run(&mut s, "audit.quickOutlineErrors", json!({"glyph": "B"}));
    assert_eq!(b["overlappingPoints"], json!([{"point": [100.0, 0.0], "points": [[0, 1], [0, 2]]}]));
    assert_eq!(b["count"], 1);

    assert_eq!(run(&mut s, "audit.quickOutlineErrors", json!({"glyph": "C"}))["count"], 0);
    assert!(s.execute("audit.quickOutlineErrors", &json!({"glyph": "noSuchGlyph"})).is_err());
    assert!(s.execute("audit.quickOutlineErrors", &json!({"glyph": "A", "maxAngle": 90})).is_err());
}

#[test]
fn quick_outline_errors_compares_with_the_italic_angle() {
    let mut s = Session::with_document();
    s.edit("italic", |f| {
        let master = f.default_master()?.id.clone();
        f.set_metric_pos(&master, metric::ITALIC_ANGLE, 10.0)?;
        Ok(())
    })
    .unwrap();
    // The right edge leans 10.004° from vertical: near the italic direction, not exact.
    add(&mut s, "A", &[(0.0, 0.0), (200.0, 0.0), (323.5, 700.0), (0.0, 700.0)]);
    let r = run(&mut s, "audit.quickOutlineErrors", json!({"glyph": "A"}));
    assert_eq!(r["italicAngle"], 10.0);
    assert_eq!(r["count"], 1);
    assert_eq!(r["nearSegments"][0]["kind"], "italic");
    assert_eq!(r["nearSegments"][0]["segment"], json!([0, 2]));
}

/// A glyph check runs too, and glyphs whose results are all on the ignore list are left out.
#[test]
fn glyphs_with_issue_runs_glyph_checks_and_reads_the_ignore_list() {
    const CHECK: &str = "check.metrics.negativeAdvance";
    let mut s = Session::with_document();
    s.edit("widths", |font| {
        for name in ["C", "A"] {
            let mut g = font.glyph_mut(name)?;
            if let Some(l) = g.layers.first_mut() {
                l.width = -10.0;
            }
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(run(&mut s, "audit.glyphsWithIssue", json!({"check": CHECK}))["glyphs"], json!(["A", "C"]));
    run(&mut s, "audit.ignoreIssue", json!({"check": CHECK, "glyph": "A"}));
    assert_eq!(run(&mut s, "audit.glyphsWithIssue", json!({"check": CHECK})), json!({"check": CHECK, "glyphs": ["C"], "count": 1}));
}
