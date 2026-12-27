//! The Edit View tabs in the session (P12.surfaces.16): opening, closing and reopening, the master, layers and side each
//! shows, its preview settings, and what follows the document.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeSet;
use std::path::Path;

use glyphcraft_engine::Session;
use glyphcraft_engine::prelude::*;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, params: Value) -> Value {
    s.execute(id, &params).unwrap_or_else(|e| panic!("{id} {params}: {e}"))
}

fn refused(s: &mut Session, id: &str, params: Value) -> String {
    let before = tabs(s);
    let error = s.execute(id, &params).expect_err("refused").to_string();
    assert_eq!(tabs(s), before, "{id} {params}: a refused command changes nothing");
    error
}

fn tabs(s: &mut Session) -> Value {
    s.query("tabs.list", &json!({})).unwrap()
}

/// The ids in strip order, and the showing one.
fn strip(s: &mut Session) -> (Vec<u64>, Option<u64>) {
    let list = tabs(s);
    (list["tabs"].as_array().unwrap().iter().map(|t| t["id"].as_u64().unwrap()).collect(), list["active"].as_u64())
}

fn tab(s: &mut Session, id: u64) -> Value {
    tabs(s)["tabs"].as_array().unwrap().iter().find(|t| t["id"] == id).cloned().unwrap_or_else(|| panic!("tab {id}"))
}

/// The id of the first layer of `glyph`.
fn first_layer(s: &Session, glyph: &str) -> String {
    s.font().unwrap().glyph(glyph).unwrap().layers[0].id.clone()
}

/// Regular and Bold, with rectangles of different heights on A, B and C.
fn two_masters() -> (Session, String, String) {
    let mut s = Session::with_document();
    run(&mut s, "font.master.add", json!({"name": "Bold"}));
    let ids: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
    for (at, glyph) in ["A", "B", "C"].iter().enumerate() {
        let height = 100 * (at + 1);
        run(&mut s, "path.addRectangle", json!({"glyph": glyph, "x": 0, "y": 0, "width": 50, "height": height}));
    }
    (s, ids[0].clone(), ids[1].clone())
}

#[test]
fn a_deleted_layer_falls_back_to_its_master_and_undo_brings_it_back() {
    let (mut s, regular, bold) = two_masters();
    let backup = run(&mut s, "layers.addBackupLayer", json!({"glyphs": ["A"], "name": "Backup"}))["layer"].as_str().unwrap().to_string();
    run(&mut s, "view.newTab", json!({"glyphs": ["A"]}));
    run(&mut s, "view.selectMaster", json!({"master": bold}));
    run(&mut s, "layers.select", json!({"layer": backup}));
    assert_eq!(tab(&mut s, 1)["layer"], backup.as_str());
    run(&mut s, "layers.delete", json!({"glyphs": ["A"], "layers": [backup]}));
    assert_eq!(tab(&mut s, 1)["layer"], regular.as_str(), "the backup's master, not the tab's");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(tab(&mut s, 1)["layer"], backup.as_str());
}

#[test]
fn undo_leaves_the_tabs_and_a_failed_batch_puts_them_back() {
    let (mut s, _, bold) = two_masters();
    run(&mut s, "view.newTab", json!({"glyphs": ["A"]}));
    let (revision, steps) = (s.doc().unwrap().revision, s.doc().unwrap().history.undo.len());
    run(&mut s, "view.selectMaster", json!({"master": bold}));
    run(&mut s, "preview.invert", json!({}));
    assert_eq!((s.doc().unwrap().revision, s.doc().unwrap().history.undo.len()), (revision, steps), "no undo step");
    let before = tabs(&mut s);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(tabs(&mut s), before);

    let steps = json!([
        {"command": "view.closeTab", "params": {}},
        {"command": "view.newTab", "params": {"glyphs": ["B"]}},
        {"command": "view.showTab", "params": {"index": 40}},
    ]);
    assert!(s.execute("command.batch", &json!({"steps": steps})).is_err());
    assert_eq!(tabs(&mut s), before);
    assert_eq!(run(&mut s, "editView.getText", json!({}))["items"], json!(["A"]));

    s.begin("Move").unwrap();
    assert!(s.preview("view.newTab", &json!({"glyphs": ["B"]})).is_err());
    s.cancel().unwrap();
}

/// The commands whose `tab` is a page of a dialog.
const OF_DIALOGS: &[&str] = &["dialog.describe", "dialog.open"];

/// The functions of the commands that use the engine's own tab strip directly, by file.
const ON_THE_STRIP: &[(&str, &[&str])] = &[
    // Leaves it out in a window.
    ("availability.rs", &["switch_state"]),
    // `open_strings` and `store_strings` ask `Session::shown_tab` first; `open_tabs` is theirs and that of `url.show`.
    ("display_strings.rs", &["open_strings", "open_tabs", "store_strings"]),
    // Commands that a window runs itself: `hint.tt.selectInstructions`, `preview.*`, the tab commands and `url.show`.
    ("hint_view.rs", &["select_instructions"]),
    ("tab_previews.rs", &["change"]),
    (
        "tabs.rs",
        &[
            "current_tab",
            "edit_background",
            "edit_glyphs",
            "edited_item",
            "list",
            "new_tab",
            "reopen",
            "select_layer",
            "select_master",
            "showing",
            "strip_change",
        ],
    ),
    // Goes on from `Session::shown_tab`.
    ("text.rs", &["tab"]),
    ("url.rs", &["listed_tab", "show"]),
];
