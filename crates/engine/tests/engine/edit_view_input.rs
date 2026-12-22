//! `editView.pointer` and `editView.key`: the Text tool's clicks, drags, keys and spacing and kerning shortcuts on a
//! tab's text, headless.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// A new font with a tab holding "AV", the cursor at the end.
fn av() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "editView.setText", json!({"chars": "AV"}));
    s
}

/// The x of item `i` and its advance, as editView.layout places it.
fn place(s: &mut Session, i: usize) -> (f64, f64) {
    let l = run(s, "editView.layout", json!({}));
    let item = &l["items"][i];
    (item["x"].as_f64().unwrap(), item["advance"].as_f64().unwrap())
}

fn click(s: &mut Session, events: Value) -> Value {
    run(s, "editView.pointer", json!({"events": events}))
}

#[test]
fn clicks_drags_and_shift_clicks_set_the_cursor_and_the_selection() {
    let mut s = av();
    let (x, advance) = place(&mut s, 1);
    // A click on the boundary between A and V puts the cursor between them.
    let r = click(&mut s, json!([{"kind": "down", "x": x, "y": 300}, {"kind": "up", "x": x, "y": 300}]));
    assert_eq!((r["cursor"].clone(), r["selection"].clone()), (json!(1), json!([1, 1])));
    // Shift with a click past the end extends the selection from the cursor.
    let r = click(&mut s, json!([{"kind": "down", "x": x + advance * 2.0, "y": 300, "mods": ["shift"]}]));
    assert_eq!(r["selection"], json!([1, 2]));
    // A press, then a drag in a later call: the drag keeps its start in the tab.
    click(&mut s, json!([{"kind": "down", "x": -100, "y": 300}]));
    let r = click(&mut s, json!([{"kind": "drag", "x": x + advance * 2.0, "y": 300}, {"kind": "up", "x": x + advance * 2.0, "y": 300}]));
    assert_eq!((r["cursor"].clone(), r["selection"].clone()), (json!(2), json!([0, 2])));
    // A drag with no press before it does nothing.
    let r = click(&mut s, json!([{"kind": "drag", "x": -100, "y": 300}]));
    assert_eq!(r["selection"], json!([0, 2]));

    // A double-click on A puts the cursor before it, makes it current and asks to leave text mode.
    let (a, _) = place(&mut s, 0);
    let r = click(&mut s, json!([{"kind": "double", "x": a + 10.0, "y": 300}]));
    assert_eq!((r["cursor"].clone(), r["current"].clone(), r["mode"].clone()), (json!(0), json!("A"), json!("edit")));
}

#[test]
fn dragging_the_measurement_line_sets_its_height() {
    let mut s = av();
    let r = run(
        &mut s,
        "editView.pointer",
        json!({"measurementLine": true, "events": [{"kind": "down", "x": 10, "y": 250.4, "mods": ["cmd", "ctrl", "alt"]}]}),
    );
    assert_eq!(r["measurementHeight"], 250.0);
    let l = run(&mut s, "editView.layout", json!({"measurement": true}));
    assert_eq!(l["measurement"]["height"], 250.0);
}

#[test]
fn keys_type_delete_and_move_the_cursor_by_writing_direction() {
    let mut s = av();
    let r = run(&mut s, "editView.key", json!({"key": "a", "mods": ["shift"]}));
    assert_eq!(r["cursor"], 3);
    assert_eq!(run(&mut s, "editView.getText", json!({}))["items"], json!(["A", "V", "A"]));
    run(&mut s, "editView.key", json!({"key": "Backspace"}));
    assert_eq!(run(&mut s, "editView.getText", json!({}))["items"], json!(["A", "V"]));
    // Cmd with a letter is the app's shortcut, not the Text tool's.
    assert_eq!(run(&mut s, "editView.key", json!({"key": "c", "mods": ["cmd"]}))["handled"], false);
    assert_eq!(run(&mut s, "editView.key", json!({"key": "Escape"}))["mode"], "edit");

    // Left steps back in left-to-right text; in right-to-left text Right does.
    assert_eq!(run(&mut s, "editView.key", json!({"key": "Left"}))["cursor"], 1);
    run(&mut s, "editView.setWritingDirection", json!({"direction": "rtl"}));
    assert_eq!(run(&mut s, "editView.key", json!({"key": "Right"}))["cursor"], 0);
    assert_eq!(run(&mut s, "editView.key", json!({"key": "Left", "mods": ["shift"]}))["selection"], json!([0, 1]));
    // Cmd+A selects the whole text.
    assert_eq!(run(&mut s, "editView.key", json!({"key": "a", "mods": ["cmd"]}))["selection"], json!([0, 2]));
}

#[test]
fn shift_types_the_upper_case_of_any_letter() {
    let mut s = av();
    for (key, typed) in [("\u{e9}", "\u{c9}"), ("\u{436}", "\u{416}"), ("\u{df}", "\u{df}")] {
        run(&mut s, "editView.setText", json!({"chars": ""}));
        run(&mut s, "editView.key", json!({"key": key, "mods": ["shift"]}));
        assert_eq!(run(&mut s, "editView.getText", json!({}))["items"], json!([{"missing": typed}]), "{key}");
    }
}

#[test]
fn a_kerning_shortcut_kerns_the_pair_at_the_cursor() {
    let mut s = av();
    run(&mut s, "editView.setCursor", json!({"index": 1}));
    // Ctrl+Alt+Shift+Right is Decrease Kerning on Left Side by 10: the pair left of V, A V.
    let r = run(&mut s, "editView.key", json!({"key": "Right", "mods": ["ctrl", "alt", "shift"]}));
    assert_eq!(r["command"]["id"], "kerning.decreaseLeftBy10");
    assert_eq!((r["command"]["params"]["left"].clone(), r["command"]["params"]["right"].clone()), (json!("A"), json!("V")));
    assert_eq!(r["command"]["result"]["value"].as_f64(), Some(-10.0));
    let master = s.font().unwrap().masters[0].id.clone();
    assert_eq!(r["command"]["params"]["master"], json!(master));
    // The cursor stays.
    assert_eq!(r["cursor"], 1);

    // Without kerning the kerning keys are refused and nothing changes.
    run(&mut s, "kerning.setMode", json!({"mode": "none"}));
    let revision = s.doc().unwrap().revision;
    assert!(s.execute("editView.key", &json!({"key": "Right", "mods": ["ctrl", "alt", "shift"]})).is_err());
    assert_eq!(s.doc().unwrap().revision, revision);
    assert!(s.execute("editView.key", &json!({"key": "NoSuchKey"})).is_err());
    assert!(s.execute("editView.pointer", &json!({"events": [{"kind": "hover", "x": 0, "y": 0}]})).is_err());
}

#[test]
fn a_spacing_shortcut_acts_in_the_layer_the_call_shows_the_item_in() {
    let mut s = av();
    run(&mut s, "path.addRectangle", json!({"glyph": "A", "x": 50, "y": 0, "width": 100, "height": 700}));
    let other = run(&mut s, "font.master.duplicate", json!({"masters": ["m01"]}))["masters"][0]["id"].as_str().unwrap().to_string();
    run(&mut s, "editView.setCursor", json!({"index": 0}));
    // Ctrl+Left is Increase Left Sidebearing.
    let r = run(&mut s, "editView.key", json!({"key": "Left", "mods": ["ctrl"], "layers": [{"item": 0, "layer": other}]}));
    assert_eq!(
        (r["command"]["id"].as_str(), r["command"]["params"]["layer"].clone()),
        (Some("spacing.increaseLeftSidebearing"), json!(other)),
        "{r}"
    );
}

/// Every spacing and kerning command of text mode runs by the shortcut the list gives it on this platform, whichever
/// name the host has for the Ctrl key off macOS.
#[test]
fn every_text_mode_shortcut_runs_its_command() {
    let mut s = av();
    for glyph in ["A", "V"] {
        run(&mut s, "path.addRectangle", json!({"glyph": glyph, "x": 50, "y": 0, "width": 100, "height": 700}));
    }
    // V has a glyph on each side.
    run(&mut s, "editView.setText", json!({"chars": "AVA"}));
    run(&mut s, "editView.setCursor", json!({"index": 1}));
    let list = run(&mut s, "settings.listShortcuts", json!({}));
    let rows: Vec<(String, String)> = list["shortcuts"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["when"] == "textMode")
        .map(|r| (r["command"].as_str().unwrap().to_string(), r["shortcut"].as_str().unwrap().to_string()))
        .collect();
    assert_eq!(rows.len(), 20, "{rows:?}");
    for (command, shortcut) in rows {
        let mut mods: Vec<String> = shortcut.split('+').map(str::to_lowercase).collect();
        let key = mods.pop().unwrap();
        let r = run(&mut s, "editView.key", json!({"key": key, "mods": mods}));
        assert_eq!(r["command"]["id"], json!(command), "{shortcut}: {r}");
        if !cfg!(target_os = "macos") {
            let other: Vec<&str> = mods.iter().map(|m| if m == "cmd" { "ctrl" } else { m.as_str() }).collect();
            let r = run(&mut s, "editView.key", json!({"key": key, "mods": other}));
            assert_eq!(r["command"]["id"], json!(command), "{shortcut} as {other:?}: {r}");
        }
    }
}
