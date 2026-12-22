//! P12.cli.20: the `legibility` profile and its five `check.vendor.iso15008*` checks.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use serde_json::{Value, json};

const CHECKS: [&str; 5] = [
    "check.vendor.iso15008LineSpacing",
    "check.vendor.iso15008PairSpacing",
    "check.vendor.iso15008Proportions",
    "check.vendor.iso15008SpaceWidth",
    "check.vendor.iso15008StemWidth",
];

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn draw(s: &mut Session, glyph: &str, advance: u32, x0: f64, x1: f64, y0: f64, y1: f64) {
    let nodes = json!([{"x": x0, "y": y0}, {"x": x1, "y": y0}, {"x": x1, "y": y1}, {"x": x0, "y": y1}]);
    run(s, "path.addPath", json!({"glyph": glyph, "nodes": nodes}));
    run(s, "spacing.setWidth", json!({"glyphs": [glyph], "value": advance}));
}

/// A font inside every limit: x-height 500, hhea ascender 800, a stem of 150 with 150 on each
/// side, an H 500 by 700, 800 units between words, and 300 between lines of g over h.
fn font(line_gap: i32, l_right: f64, h_right: f64, space: u32) -> Session {
    let mut s = Session::with_document();
    run(&mut s, "font.master.set", json!({"masters": ["m01"], "metrics": {"x-height": {"position": 500}}}));
    for (name, value) in [("typoAscender", 800), ("typoDescender", -200), ("typoLineGap", line_gap), ("hheaAscender", 800)] {
        run(&mut s, "font.customParameters.add", json!({"scope": "font", "name": name, "value": value}));
    }
    draw(&mut s, "H", 700, 100.0, h_right, 0.0, 700.0);
    draw(&mut s, "l", 450, 150.0, l_right, 0.0, 700.0);
    draw(&mut s, "v", 500, 50.0, 450.0, 0.0, 500.0);
    draw(&mut s, "m", 800, 150.0, 650.0, 0.0, 500.0);
    draw(&mut s, "n", 700, 150.0, 550.0, 0.0, 500.0);
    draw(&mut s, "h", 700, 150.0, 550.0, 0.0, 700.0);
    draw(&mut s, "g", 600, 100.0, 500.0, -200.0, 500.0);
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["space"], "value": space}));
    s
}

fn audit(s: &mut Session, profile: &str) -> Value {
    run(s, "audit.run", json!({"profile": profile, "includePassed": true}))
}

/// The message codes of the legibility findings, sorted.
fn codes(doc: &Value) -> Vec<String> {
    let mut codes: Vec<String> = doc["results"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["check"].as_str().unwrap().starts_with("check.vendor.iso15008"))
        .map(|r| r["code"].as_str().unwrap().to_string())
        .collect();
    codes.sort_unstable();
    codes
}

#[test]
fn a_font_inside_every_limit_passes_all_five() {
    let doc = audit(&mut font(200, 300.0, 600.0, 500), "legibility");
    let mut ran: Vec<(&str, &str)> =
        doc["checks"].as_array().unwrap().iter().map(|c| (c["id"].as_str().unwrap(), c["status"].as_str().unwrap())).collect();
    ran.sort_unstable();
    assert_eq!(ran, CHECKS.map(|id| (id, "pass")), "{doc}");
}

#[test]
fn each_limit_reports_the_value_outside_it() {
    // A line gap of 0 leaves 100 units between lines; an H 300 wide; a space of 100.
    assert_eq!(codes(&audit(&mut font(0, 300.0, 600.0, 500), "legibility")), ["line-spacing"]);
    assert_eq!(codes(&audit(&mut font(200, 300.0, 400.0, 500), "legibility")), ["h-proportion"]);
    assert_eq!(codes(&audit(&mut font(200, 300.0, 600.0, 100), "legibility")), ["word-spacing"]);
    // A stem of 60 is 0.075 of the ascender; the spaces, measured in stems, grow with it.
    let thin = codes(&audit(&mut font(200, 210.0, 600.0, 500), "legibility"));
    assert!(thin.contains(&"stem-to-ascender".to_string()), "{thin:?}");
}

#[test]
fn kerning_counts_in_the_spacing() {
    let mut s = font(200, 300.0, 600.0, 500);
    run(&mut s, "kerning.setPair", json!({"left": "l", "right": "l", "value": -200}));
    run(&mut s, "kerning.setPair", json!({"left": "v", "right": "v", "value": -120}));
    assert_eq!(codes(&audit(&mut s, "legibility")), ["diagonals-touch", "stem-stem-spacing"]);
}

#[test]
fn a_missing_outline_skips_the_checks_that_need_it() {
    // The letters of a new font are empty.
    let doc = audit(&mut Session::with_document(), "legibility");
    assert_eq!(codes(&doc), Vec::<String>::new());
    for c in doc["checks"].as_array().unwrap() {
        assert_eq!(c["status"], "skipped", "{c}");
    }
}

#[test]
fn no_other_profile_holds_the_checks() {
    let mut s = Session::with_document();
    for profile in ["outlines", "opentype", "universal", "strict"] {
        let shown = run(&mut s, "audit.profile.show", json!({"profile": profile}));
        let ids = shown["resolved"]["checks"].as_array().unwrap();
        assert!(!ids.iter().any(|id| CHECKS.contains(&id.as_str().unwrap())), "{profile}");
    }
    let shown = run(&mut s, "audit.profile.show", json!({"profile": "legibility"}));
    let mut ids: Vec<&str> = shown["resolved"]["checks"].as_array().unwrap().iter().map(|id| id.as_str().unwrap()).collect();
    ids.sort_unstable();
    assert_eq!(ids, CHECKS);
}
