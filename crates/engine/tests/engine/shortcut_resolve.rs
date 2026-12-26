//! `shortcuts.resolve`: the command a key combination runs, by the user's and the built-in shortcuts and where it is
//! pressed.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn resolve(s: &mut Session, params: Value) -> Value {
    s.query("shortcuts.resolve", &params).unwrap_or_else(|e| panic!("shortcuts.resolve {params}: {e}"))
}

#[test]
fn cmd_s_resolves_to_save() {
    let mut s = Session::with_document();
    let r = resolve(&mut s, json!({"key": "s", "cmd": true}));
    assert_eq!((&r["command"], &r["source"], &r["shortcut"]), (&json!("file.save"), &json!("builtin"), &json!("Cmd+S")), "{r}");
    assert_eq!(resolve(&mut s, json!({"key": "F13"}))["command"], Value::Null);
    assert!(s.query("shortcuts.resolve", &json!({"key": "Cmd+S"})).is_err(), "modifiers go in their own flags");
    assert!(s.query("shortcuts.resolve", &json!({"key": "S", "place": "menuBar"})).is_err());
}

#[test]
fn a_custom_shortcut_wins_over_the_built_in_one() {
    let mut s = Session::with_document();
    s.execute("settings.setShortcut", &json!({"command": "edit.redo", "shortcut": "Cmd+Z", "replace": true})).unwrap();
    let r = resolve(&mut s, json!({"key": "Z", "cmd": true}));
    assert_eq!((&r["command"], &r["source"]), (&json!("edit.redo"), &json!("custom")), "{r}");
    let r = resolve(&mut s, json!({"key": "Z", "cmd": true, "shift": true}));
    assert_ne!(r["command"], "edit.redo", "the built-in combination no longer runs it: {r}");
}

#[test]
fn an_edit_view_command_does_not_resolve_in_font_view() {
    let mut s = Session::with_document();
    // Off macOS Ctrl+Alt+1 shows Font View, so the first Fit Curve step has Shift as well.
    let chord = json!({"key": "1", "ctrl": true, "alt": true, "shift": !cfg!(target_os = "macos")});
    let mut edit = chord.clone();
    edit["place"] = json!("editView");
    assert_eq!(resolve(&mut s, edit)["command"], "fitCurve.applyStep");
    let mut font_view = chord;
    font_view["place"] = json!("fontView");
    assert_ne!(resolve(&mut s, font_view)["command"], "fitCurve.applyStep");
    // Text mode's keys work there only, and a panel's keys in none of the views.
    let kern = |place: &str| json!({"key": "Left", "ctrl": true, "alt": true, "shift": true, "place": place});
    assert_eq!(resolve(&mut s, kern("textMode"))["command"], "kerning.increaseLeftBy10");
    assert_eq!(resolve(&mut s, kern("editView"))["command"], Value::Null);
    assert_eq!(resolve(&mut s, json!({"key": "Return"}))["command"], "path.toggleNodeType");
    assert_eq!(resolve(&mut s, json!({"key": "Return", "place": "fontView"}))["command"], Value::Null);
}

#[test]
fn the_keys_of_fit_curve_name_their_step() {
    let mut s = Session::with_document();
    let mac = cfg!(target_os = "macos");
    for step in 1..=8 {
        let key = |place: &str| json!({"key": step.to_string(), "ctrl": mac, "cmd": !mac, "alt": true, "shift": !mac, "place": place});
        let r = resolve(&mut s, key("editView"));
        assert_eq!((&r["command"], &r["params"]), (&json!("fitCurve.applyStep"), &json!({ "step": step })), "{r}");
        assert_eq!(resolve(&mut s, key("fontView"))["command"], Value::Null);
    }
}
