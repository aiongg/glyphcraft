//! The shortcut commands (`settings.setShortcut` … `settings.exportShortcuts`) and the text
//! commands (`settings.exportText`, `settings.importText`, `settings.resetColors`) across
//! sessions (H6.test.5). Settings are in memory in a test session; files go to a scratch folder.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-settings-shortcuts-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The row of one command in the shortcut list.
fn row(s: &mut Session, command: &str) -> Value {
    let list = run(s, "settings.listShortcuts", json!({}));
    list["shortcuts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["command"] == command && r["fixed"] != true)
        .cloned()
        .unwrap_or_else(|| panic!("no row {command}"))
}

/// The user's own shortcuts as the list reports them: command → shortcut, sorted.
fn customized(s: &mut Session) -> Vec<(String, Value)> {
    let list = run(s, "settings.listShortcuts", json!({"scope": "customized"}));
    let mut out: Vec<(String, Value)> =
        list["shortcuts"].as_array().unwrap().iter().map(|r| (r["command"].as_str().unwrap().to_string(), r["shortcut"].clone())).collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

#[test]
fn a_conflicting_shortcut_is_reported_and_taking_it_over_removes_it_from_the_holder() {
    let mut s = Session::with_document();
    assert_eq!(row(&mut s, "edit.undo")["shortcut"], "Cmd+Z");
    let r = run(&mut s, "settings.setShortcut", json!({"command": "edit.redo", "shortcut": "Cmd+Z"}));
    assert_eq!(r["set"], false);
    assert_eq!(r["conflicts"][0]["command"], "edit.undo");
    assert_eq!(r["shortcut"], "Cmd+Shift+Z", "a refused change leaves the old binding");
    assert!(customized(&mut s).is_empty(), "nothing was stored");

    let r = run(&mut s, "settings.setShortcut", json!({"command": "edit.redo", "shortcut": "Cmd+Z", "replace": true}));
    assert_eq!(r["set"], true);
    assert_eq!(row(&mut s, "edit.redo")["shortcut"], "Cmd+Z");
    assert_eq!(row(&mut s, "edit.undo")["shortcut"], Value::Null, "the holder lost it");
    assert_eq!(row(&mut s, "edit.redo")["customized"], true);
    assert_eq!(customized(&mut s).len(), 2);

    // Notation is read loosely and stored in one form.
    run(&mut s, "settings.setShortcut", json!({"command": "glyph.newGlyph", "shortcut": "cmd+alt+shift+k"}));
    let copy = row(&mut s, "glyph.newGlyph")["shortcut"].as_str().unwrap().to_string();
    assert_eq!(copy.to_lowercase(), "cmd+alt+shift+k");
}

#[test]
fn bad_shortcut_requests_are_refused_and_store_nothing() {
    let mut s = Session::with_document();
    for (id, p) in [
        ("settings.setShortcut", json!({"command": "edit.redo", "shortcut": "K"})),
        ("settings.setShortcut", json!({"command": "edit.redo", "shortcut": ""})),
        ("settings.setShortcut", json!({"command": "edit.redo", "shortcut": "Cmd+"})),
        ("settings.setShortcut", json!({"command": "no.such.command", "shortcut": "Cmd+Alt+Shift+K"})),
        ("settings.setShortcut", json!({"shortcut": "Cmd+Alt+Shift+K"})),
        ("settings.removeShortcut", json!({"command": "no.such.command"})),
        ("settings.resetShortcut", json!({"command": "no.such.command"})),
        ("settings.listShortcuts", json!({"scope": "everything"})),
    ] {
        let before = s.settings().clone();
        assert!(s.execute(id, &p).is_err(), "{id} {p}");
        assert_eq!(s.settings(), &before, "{id} {p} changed the settings");
    }
}

#[test]
fn remove_then_reset_restores_the_built_in_shortcut() {
    let mut s = Session::with_document();
    let before = s.settings().clone();
    let r = run(&mut s, "settings.removeShortcut", json!({"command": "edit.undo"}));
    assert_eq!(r, json!({"command": "edit.undo", "shortcut": null}));
    let gone = row(&mut s, "edit.undo");
    assert_eq!((gone["shortcut"].clone(), gone["default"].clone(), gone["customized"].clone()), (Value::Null, json!("Cmd+Z"), json!(true)));

    let r = run(&mut s, "settings.resetShortcut", json!({"command": "edit.undo"}));
    assert_eq!(r, json!({"reset": ["edit.undo"], "conflicts": []}));
    let back = row(&mut s, "edit.undo");
    assert_eq!((back["shortcut"].clone(), back["customized"].clone()), (json!("Cmd+Z"), json!(false)));
    assert_eq!(s.settings().stored(), before.stored(), "resetting leaves nothing stored");
    // Resetting a command that has no override is a no-op, not an error.
    assert_eq!(run(&mut s, "settings.resetShortcut", json!({"command": "edit.undo"})), json!({"reset": [], "conflicts": []}));

    // Reset with no command returns every shortcut.
    run(&mut s, "settings.setShortcut", json!({"command": "glyph.newGlyph", "shortcut": "Cmd+Alt+Shift+K"}));
    run(&mut s, "settings.removeShortcut", json!({"command": "edit.undo"}));
    let r = run(&mut s, "settings.resetShortcut", json!({}));
    assert_eq!(r["reset"].as_array().unwrap().len(), 2);
    assert!(customized(&mut s).is_empty());
    assert_eq!(s.settings().stored(), before.stored());
}

#[test]
fn exported_shortcuts_import_into_another_session_as_the_same_table() {
    let dir = scratch("roundtrip");
    let file = dir.join("keys.json");
    let mut a = Session::with_document();
    run(&mut a, "settings.setShortcut", json!({"command": "glyph.newGlyph", "shortcut": "Cmd+Alt+Shift+K"}));
    run(&mut a, "settings.removeShortcut", json!({"command": "edit.undo"}));
    run(&mut a, "settings.setShortcut", json!({"command": "edit.redo", "shortcut": "Cmd+Z", "replace": true}));
    let table = customized(&mut a);
    assert_eq!(table.len(), 3);
    let out = run(&mut a, "settings.exportShortcuts", json!({"path": file}));
    assert_eq!(out["exported"], 3);

    let mut b = Session::with_document();
    let r = run(&mut b, "settings.importShortcuts", json!({"path": file}));
    assert_eq!(r["imported"], 3);
    assert_eq!(r["problems"], json!([]));
    assert_eq!(customized(&mut b), table);
    assert_eq!(b.settings().stored(), a.settings().stored());

    // Importing replaces the user's set: a shortcut set before is gone.
    run(&mut b, "settings.setShortcut", json!({"command": "edit.cut", "shortcut": "Cmd+Alt+Shift+J"}));
    run(&mut b, "settings.importShortcuts", json!({"path": file}));
    assert_eq!(customized(&mut b), table);

    // An empty set from the list form clears everything.
    let r = run(&mut b, "settings.importShortcuts", json!({"shortcuts": []}));
    assert_eq!(r["imported"], 0);
    assert!(customized(&mut b).is_empty());
}

#[test]
fn a_malformed_shortcut_file_or_request_changes_nothing() {
    let dir = scratch("malformed");
    let mut s = Session::with_document();
    run(&mut s, "settings.setShortcut", json!({"command": "glyph.newGlyph", "shortcut": "Cmd+Alt+Shift+K"}));
    let before = s.settings().clone();
    let table = customized(&mut s);

    let write = |name: &str, bytes: &[u8]| {
        let p = dir.join(name);
        std::fs::write(&p, bytes).unwrap();
        p
    };
    let files = [
        write("garbage.json", b"\xff\xfe not json"),
        write("truncated.json", b"{\"shortcuts\": [{\"command\": "),
        write("wrong-key.json", b"{\"keys\": []}"),
        write("wrong-type.json", b"{\"shortcuts\": 7}"),
        write("empty.json", b""),
        dir.join("missing.json"),
    ];
    for f in &files {
        assert!(s.execute("settings.importShortcuts", &json!({"path": f})).is_err(), "{}", f.display());
        assert_eq!(s.settings(), &before, "{} changed the settings", f.display());
    }
    let big = write("big.json", &vec![b' '; 4 << 20]);
    assert!(s.execute("settings.importShortcuts", &json!({"path": big})).is_err());
    assert_eq!(s.settings(), &before);

    for p in [json!({}), json!({"shortcuts": "Cmd+K"}), json!({"path": files[3], "shortcuts": []})] {
        assert!(s.execute("settings.importShortcuts", &p).is_err(), "{p}");
        assert_eq!(s.settings(), &before);
    }
    assert_eq!(customized(&mut s), table);

    // Entries that cannot be read are left out and named; the readable ones still apply.
    let r = run(
        &mut s,
        "settings.importShortcuts",
        json!({"shortcuts": [{"command": "edit.cut", "shortcut": "Cmd+Alt+Shift+J"}, {"command": "glyph.newGlyph", "shortcut": "not a shortcut"}, 7]}),
    );
    assert_eq!(r["imported"], 1);
    assert!(!r["problems"].as_array().unwrap().is_empty(), "{r}");
    assert_eq!(customized(&mut s).iter().map(|(c, _)| c.as_str()).collect::<Vec<_>>(), ["edit.cut"]);
}

/// An entry for a command this build does not have is kept, and named; an import that would push out a kept macro
/// shortcut is refused and changes nothing.
#[test]
fn an_import_names_the_commands_that_are_not_there_and_never_drops_a_kept_shortcut() {
    let mut s = Session::with_document();
    let r = run(&mut s, "settings.importShortcuts", json!({"shortcuts": [{"command": "no.such", "shortcut": "Cmd+Alt+Shift+J"}]}));
    assert_eq!(r["imported"], 1);
    let problems = r["problems"].as_array().unwrap();
    assert!(problems.len() == 1 && problems[0].as_str().unwrap().contains("`no.such`"), "{r}");

    let one = json!([{"command": "script.run", "params": {"macro": "Gone.fcmacro"}, "shortcut": "Cmd+Alt+Shift+K"}]);
    run(&mut s, "settings.importShortcuts", json!({ "shortcuts": one }));
    let before = s.settings().clone();
    let full: Vec<Value> = (0..glyphcraft_engine::shortcuts::MAX_CUSTOM).map(|i| json!({"command": format!("x.c{i}"), "shortcut": ""})).collect();
    assert!(s.execute("settings.importShortcuts", &json!({"shortcuts": full, "keepParams": true})).is_err());
    assert_eq!(s.settings(), &before);
}

#[test]
fn exporting_shortcuts_needs_a_writable_path_and_writes_nothing_else() {
    let dir = scratch("export");
    let mut s = Session::with_document();
    let before = s.settings().clone();
    // With no override the file holds an empty list.
    let file = dir.join("none.json");
    assert_eq!(run(&mut s, "settings.exportShortcuts", json!({"path": file}))["exported"], 0);
    let text = std::fs::read_to_string(&file).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), json!({"shortcuts": []}));
    assert!(s.execute("settings.exportShortcuts", &json!({})).is_err());
    assert_eq!(s.settings(), &before, "an export is a query");
}

#[test]
fn exported_settings_text_applies_to_another_session_and_a_bad_text_changes_nothing() {
    let mut a = Session::new();
    run(&mut a, "settings.set", json!({"id": "editing.leverRatio", "value": 9}));
    run(&mut a, "settings.set", json!({"id": "appearance.handleSize", "value": "large"}));
    run(&mut a, "settings.set", json!({"id": "appearance.color.canvas.dark", "value": "#101010"}));
    let text = run(&mut a, "settings.exportText", json!({}))["text"].as_str().unwrap().to_string();

    let mut b = Session::new();
    let r = run(&mut b, "settings.importText", json!({"text": text}));
    let mut changed: Vec<&str> = r["changed"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    changed.sort_unstable();
    assert_eq!(changed, ["appearance.color.canvas.dark", "appearance.handleSize", "editing.leverRatio"]);
    assert_eq!(b.settings().stored(), a.settings().stored(), "export then import gives the same preferences");
    // The text is stable: exporting the importing session gives the same text.
    assert_eq!(run(&mut b, "settings.exportText", json!({}))["text"], text.as_str());
    // Importing it again changes nothing.
    assert_eq!(run(&mut b, "settings.importText", json!({"text": text})), json!({"changed": []}));

    let before = b.settings().clone();
    for bad in [
        "[settings]\n\"editing.leverRatio\" = 1\n\"no.such.id\" = 1\n",
        "[settings]\n\"editing.leverRatio\" = \"seven\"\n",
        "[settings]\n\"editing.leverRatio\" = 101\n",
        "not toml at all [[[",
    ] {
        assert!(b.execute("settings.importText", &json!({"text": bad})).is_err(), "{bad}");
        assert_eq!(b.settings(), &before, "{bad:?} changed the settings");
    }
    assert!(b.execute("settings.importText", &json!({})).is_err());
    assert!(b.execute("settings.importText", &json!({"text": 5})).is_err());
}

#[test]
fn reset_colors_returns_both_sets_to_their_defaults_and_keeps_other_preferences() {
    let mut s = Session::new();
    let defaults = s.settings().clone();
    run(&mut s, "settings.set", json!({"id": "appearance.color.canvas.light", "value": "#abcdef"}));
    run(&mut s, "settings.set", json!({"id": "appearance.color.canvas.dark", "value": "#123456"}));
    run(&mut s, "settings.set", json!({"id": "editing.leverRatio", "value": 9}));
    let r = run(&mut s, "settings.resetColors", json!({}));
    let reset: Vec<&str> = r["reset"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    assert!(reset.iter().all(|id| id.starts_with("appearance.color.")), "{reset:?}");
    assert!(reset.contains(&"appearance.color.canvas.light") && reset.contains(&"appearance.color.canvas.dark"));
    assert_eq!(s.settings().get("appearance.color.canvas.dark").unwrap(), defaults.get("appearance.color.canvas.dark").unwrap());
    assert_eq!(s.settings().get("appearance.color.canvas.light").unwrap(), defaults.get("appearance.color.canvas.light").unwrap());
    assert_eq!(s.settings().get("editing.leverRatio").unwrap(), json!(9));
    // Nothing is left stored for a colour, so the text export lists no change from the defaults for them.
    run(&mut s, "settings.set", json!({"id": "editing.leverRatio", "value": null}));
    assert_eq!(s.settings().stored(), defaults.stored());
    // Doing it twice is harmless.
    run(&mut s, "settings.resetColors", json!({}));
    assert_eq!(s.settings().stored(), defaults.stored());
}

/// The person presses the shortcut later, so a confined request stores none for a macro that is not installed, such as a file
/// of its own.
#[test]
fn a_confined_request_imports_no_shortcut_of_a_macro_file() {
    use glyphcraft_engine::file_access::{AutomationRoots, confine};
    let dir = scratch("confined");
    let set = json!([{"command": "script.run", "params": {"macro": dir.join("x.fcmacro")}, "shortcut": "Cmd+Alt+E"}, {"command": "edit.undo", "shortcut": "Cmd+Alt+U"}]);
    let file = dir.join("keys.json");
    std::fs::write(&file, json!({"shortcuts": set}).to_string()).unwrap();
    let roots = AutomationRoots::new(Some(&dir), Some(&dir)).unwrap().unwrap();
    let mut s = Session::new();
    for given in [json!({"shortcuts": set}), json!({"path": file})] {
        assert_eq!(confine(Some(&roots), || run(&mut s, "settings.importShortcuts", given.clone()))["imported"], 1, "{given}");
        assert_eq!(run(&mut s, "settings.importShortcuts", given)["imported"], 2);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
