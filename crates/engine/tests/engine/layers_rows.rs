//! `layers.rows`: the Layers palette's rows for one glyph or several, filters, active row and master icons.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// Glyphs `A` and `B` (a rectangle each) in a font with the Weight axis and two masters, Regular at 0 and Bold at 100.
fn session() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "font.axes.add", json!({}));
    run(&mut s, "font.master.add", json!({"name": "Bold", "axes": {"wght": 100}}));
    for g in ["A", "B"] {
        run(&mut s, "path.addRectangle", json!({"glyph": g, "x": 0, "y": 0, "width": 300, "height": 600}));
    }
    s
}

fn ids(v: &Value) -> Vec<&str> {
    v.as_array().unwrap().iter().map(|r| r.as_str().or_else(|| r["id"].as_str()).unwrap()).collect()
}

#[test]
fn two_glyphs_with_one_backup_name_show_one_shared_row() {
    let mut s = session();
    run(&mut s, "layers.addBackupLayer", json!({"glyphs": ["A"], "name": "old"}));
    run(&mut s, "layers.addBackupLayer", json!({"glyphs": ["B"], "name": "old"}));
    run(&mut s, "layers.addBackupLayer", json!({"glyphs": ["B"], "name": "only B"}));
    let one = run(&mut s, "layers.rows", json!({"glyphs": ["A"]}));
    assert_eq!(one["rows"].as_array().unwrap().len(), 3, "two masters and one backup: {one}");
    let both = run(&mut s, "layers.rows", json!({"glyphs": ["A", "B"]}));
    let rows = both["rows"].as_array().unwrap();
    let backups: Vec<_> = rows.iter().filter(|r| r["kind"] == "backup").collect();
    assert_eq!(backups.len(), 1, "the backup both have is one row: {both}");
    assert_eq!(backups[0]["name"], "old");
    assert_eq!(rows.len(), 3);
}

#[test]
fn layers_of_one_name_are_paired_only_when_each_glyph_has_as_many() {
    // (backups named `draft` in A, in B, shared rows of that name)
    for (a, b, shared) in [(1, 1, 1), (2, 2, 2), (2, 1, 0), (1, 2, 0)] {
        let mut s = session();
        for (glyph, count) in [("A", a), ("B", b)] {
            for _ in 0..count {
                run(&mut s, "layers.addBackupLayer", json!({"glyphs": [glyph], "name": "draft"}));
            }
        }
        let both = run(&mut s, "layers.rows", json!({"glyphs": ["A", "B"]}));
        let drafts = both["rows"].as_array().unwrap().iter().filter(|r| r["name"] == "draft").count();
        assert_eq!(drafts, shared, "{a} and {b}: {both}");
    }
}

#[test]
fn hide_backups_and_current_master_filter_the_shown_rows_only() {
    let mut s = session();
    run(&mut s, "layers.addBackupLayer", json!({"glyphs": ["A"], "name": "old"}));
    let all = run(&mut s, "layers.rows", json!({"glyphs": ["A"]}));
    assert_eq!(ids(&all["shown"]).len(), 3);
    let hidden = run(&mut s, "layers.rows", json!({"glyphs": ["A"], "hideBackups": true}));
    assert_eq!(ids(&hidden["shown"]).len(), 2, "no backup: {hidden}");
    assert_eq!(hidden["rows"].as_array().unwrap().len(), 3, "rows ignore the filters");
    // A backup row sits under its master, so Bold's row is found by kind and name.
    let bold = all["rows"].as_array().unwrap().iter().find(|r| r["kind"] == "master" && r["name"] == "Bold").unwrap()["id"].clone();
    let only = run(&mut s, "layers.rows", json!({"glyphs": ["A"], "master": bold, "onlyCurrentMaster": true}));
    assert_eq!(ids(&only["shown"]), vec![bold.as_str().unwrap()], "only the Bold master's rows: {only}");
    assert_eq!(only["activeLayer"], bold);
}

#[test]
fn brace_and_bracket_rows_carry_their_labels_and_masters_their_icons() {
    let mut s = session();
    run(&mut s, "layers.addBackupLayer", json!({"glyphs": ["A"], "name": "mid"}));
    run(&mut s, "layers.addBackupLayer", json!({"glyphs": ["A"], "name": "alt"}));
    let list = run(&mut s, "layers.rows", json!({"glyphs": ["A"]}));
    let backups: Vec<String> =
        list["rows"].as_array().unwrap().iter().filter(|r| r["kind"] == "backup").map(|r| r["id"].as_str().unwrap().to_string()).collect();
    run(&mut s, "layers.setIntermediate", json!({"glyph": "A", "layer": backups[0], "coordinates": {"wght": 50}}));
    run(&mut s, "layers.setAlternate", json!({"glyph": "A", "layer": backups[1], "ranges": {"wght": {"min": 10, "max": 20}}}));
    let out = run(&mut s, "layers.rows", json!({"glyphs": ["A"]}));
    let find = |id: &str| out["rows"].as_array().unwrap().iter().find(|r| r["id"] == id).unwrap().clone();
    assert_eq!(find(&backups[0])["brace"], "{50}", "{out}");
    let bracket = find(&backups[1])["bracket"].as_str().unwrap().to_string();
    assert!(bracket.starts_with('[') && bracket.contains("10") && bracket.contains("20"), "{bracket}");
    let masters = out["masters"].as_array().unwrap();
    assert_eq!(masters.len(), 2);
    assert!(masters[0]["icon"]["builtin"].is_object(), "a master without an icon shows the Regular one: {out}");
}
