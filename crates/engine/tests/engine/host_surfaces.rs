//! What a host without the window uses of the extensions: reporter switches, the console copy of the log, shortcuts
//! of macros and filter modules, and a macro as text.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::{Arc, Mutex};

use base64::Engine as _;
use glyphcraft_engine::Session;
use glyphcraft_engine::log::Console;
use glyphcraft_plugins::{fixtures, wat};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, params: Value) -> Value {
    s.execute(id, &params).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn install(s: &mut Session, id: &str, kind: &str, output: &Value) {
    let module = fixtures::returning(&wat::manifest(id, kind, "{}"), &output.to_string());
    let data = base64::engine::general_purpose::STANDARD.encode(module);
    run(s, "plugin.installFromFile", json!({"dataBase64": data, "name": format!("{id}.wasm")}));
}

fn with_macros(s: &mut Session, files: &[(&str, Value)]) {
    let files = files.iter().map(|(path, m)| ((*path).to_string(), Ok(m.to_string().into_bytes()))).collect();
    s.extensions_mut().sync_macros(files, Default::default());
}

fn macro_of(title: &str, steps: Value) -> Value {
    json!({"format": "glyphcraft.macro", "version": 1, "title": title, "description": "", "steps": steps})
}

fn row<'a>(list: &'a Value, command: &str, params: &Value) -> &'a Value {
    list["shortcuts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["command"] == command && r["params"] == *params)
        .unwrap_or_else(|| panic!("no row {command} {params}"))
}

#[test]
fn a_reporter_switch_is_kept_and_read_by_the_menu_and_the_preview() {
    let line = json!({"type": "line", "from": [0, 0], "to": [400, 400], "stroke": {"color": [255, 0, 0, 255], "width": 2}});
    let drawing = json!({"background": [line], "foreground": []});
    let mut s = Session::with_document();
    install(&mut s, "org.test.rep", "reporter", &drawing);
    install(&mut s, "org.test.flt", "filter", &json!({"shapes": []}));
    let picture = |s: &mut Session, extra: Value| {
        let mut params = json!({"glyphs": ["A"], "format": "svg"});
        params.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        s.query("preview.render", &params).unwrap()["svg"].as_str().unwrap().to_string()
    };
    let plain = picture(&mut s, json!({}));

    for refused in ["org.test.flt", "org.test.none"] {
        assert!(s.execute("view.showReporter", &json!({"id": refused, "on": true})).is_err(), "{refused}");
        assert_eq!(run(&mut s, "view.showReporter", json!({"id": refused, "on": false}))["reporters"], json!([]));
    }
    let out = run(&mut s, "view.showReporter", json!({"id": "org.test.rep"}));
    assert_eq!((&out["on"], &out["reporters"]), (&json!(true), &json!(["org.test.rep"])));
    let shown = picture(&mut s, json!({}));
    assert_ne!(shown, plain, "a shown reporter is drawn when `reporters` is left out");
    assert_eq!(picture(&mut s, json!({"reporters": []})), plain, "an empty list draws none");

    // Another session that loads the same settings shows the same reporter.
    let mut next = Session::with_document();
    install(&mut next, "org.test.rep", "reporter", &drawing);
    *next.settings_mut() = s.settings().clone();
    let rows = next.query("menus.dynamicRows", &json!({})).unwrap();
    assert_eq!(rows["view"][0]["checked"], true);
    assert_eq!(rows["view"][0]["params"], json!({"id": "org.test.rep", "on": false}));

    run(&mut s, "view.showReporter", json!({"id": "org.test.rep"}));
    assert_eq!(picture(&mut s, json!({})), plain);
}

#[test]
fn the_console_gets_module_lines_and_macro_steps_only_while_the_setting_is_on() {
    let mut s = Session::with_document();
    install(&mut s, "org.test.flt", "filter", &json!({"shapes": [], "log": ["did\u{1b}[2J it"]}));
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = Arc::clone(&seen);
    s.extensions_mut().console = Console::new(move |line| sink.lock().unwrap().push(line.to_string()));
    let filter = json!({"id": "org.test.flt", "glyphs": ["A"]});
    let steps = json!({"macro": {"title": "Two", "steps": [
        {"command": "glyph.newGlyph", "params": {"name": "A.alt"}},
        {"command": "glyph.newGlyph", "params": {"name": "B"}},
    ]}});

    run(&mut s, "plugin.runFilter", filter.clone());
    assert!(s.execute("script.run", &steps).is_err());
    assert!(seen.lock().unwrap().is_empty());

    run(&mut s, "settings.set", json!({"id": "addons.useSystemConsoleForScriptOutput", "value": true}));
    run(&mut s, "plugin.runFilter", filter);
    assert!(s.execute("script.run", &steps).is_err());
    let lines = seen.lock().unwrap().clone();
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert_eq!(lines[0], "glyphcraft: [org.test.flt] did [2J it");
    assert!(lines[1].starts_with("glyphcraft: glyph.newGlyph {\"name\":\"A.alt\"} → "), "{}", lines[1]);
    assert!(lines[2].starts_with("glyphcraft: glyph.newGlyph {\"name\":\"B\"} failed: "), "{}", lines[2]);
}

#[test]
fn macros_and_filters_have_shortcuts_of_their_own() {
    let mut s = Session::with_document();
    let tighten = macro_of("Tighten", json!([]));
    let loosen = macro_of("Loosen", json!([]));
    with_macros(&mut s, &[("Spacing/Tighten.fcmacro", tighten), ("Loosen.fcmacro", loosen.clone())]);
    install(&mut s, "org.test.flt", "filter", &json!({"shapes": []}));
    let (one, two) = (json!({"macro": "Spacing/Tighten.fcmacro"}), json!({"macro": "Loosen.fcmacro"}));
    let filter = json!({"id": "org.test.flt"});

    let list = s.query("settings.listShortcuts", &json!({})).unwrap();
    assert_eq!((&row(&list, "script.run", &one)["label"], &row(&list, "script.run", &one)["section"]), (&json!("Tighten"), &json!("Script")));
    assert_eq!(row(&list, "plugin.runFilter", &filter)["section"], "Filter");

    let set = |s: &mut Session, command: &str, params: Value, shortcut: &str| {
        run(s, "settings.setShortcut", json!({"command": command, "params": params, "shortcut": shortcut}))
    };
    // A macro named by its title is stored by its path.
    let out = set(&mut s, "script.run", json!({"macro": "Tighten"}), "Cmd+Alt+Shift+F9");
    assert_eq!((&out["set"], &out["params"]), (&json!(true), &one));
    set(&mut s, "script.run", two.clone(), "Cmd+Alt+Shift+F10");
    set(&mut s, "plugin.runFilter", filter.clone(), "Cmd+Alt+Shift+F11");
    let resolve = |s: &mut Session, key: &str| s.query("shortcuts.resolve", &json!({"key": key, "cmd": true, "alt": true, "shift": true})).unwrap();
    let first = resolve(&mut s, "F9");
    assert_eq!((&first["command"], &first["params"], &first["label"]), (&json!("script.run"), &one, &json!("Tighten")));
    assert_eq!(resolve(&mut s, "F10")["params"], two);
    assert_eq!(resolve(&mut s, "F11")["params"], filter);

    let taken = set(&mut s, "script.run", two.clone(), "Cmd+Alt+Shift+F9");
    assert_eq!((&taken["set"], &taken["conflicts"][0]["params"]), (&json!(false), &one));
    for bad in [
        json!({"command": "script.run", "params": {"macro": "Nothing"}, "shortcut": "Cmd+Alt+Shift+F12"}),
        json!({"command": "script.run", "params": {"id": "Loosen.fcmacro"}, "shortcut": "Cmd+Alt+Shift+F12"}),
        json!({"command": "script.run", "params": {"macro": "x".repeat(2000)}, "shortcut": "Cmd+Alt+Shift+F12"}),
        json!({"command": "edit.undo", "params": {"macro": "Loosen.fcmacro"}, "shortcut": "Cmd+Alt+Shift+F12"}),
    ] {
        assert!(s.execute("settings.setShortcut", &bad).is_err(), "{bad}");
    }

    // The macro goes: its shortcut stays, is named, and can be removed.
    with_macros(&mut s, &[("Loosen.fcmacro", loosen)]);
    let list = s.query("settings.listShortcuts", &json!({})).unwrap();
    assert_eq!(row(&list, "script.run", &one)["shortcut"], "Cmd+Alt+Shift+F9");
    let problems = list["problems"].as_array().unwrap();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].as_str().unwrap().contains("Spacing/Tighten.fcmacro"), "{problems:?}");

    // An import that keeps them, as a dialog of the commands alone needs, and one that replaces everything.
    let kept = run(
        &mut s,
        "settings.importShortcuts",
        json!({"shortcuts": [{"command": "edit.undo", "shortcut": "Cmd+Alt+Shift+F10"}], "keepParams": true}),
    );
    assert_eq!(kept["imported"], 3, "the given set wins the keys of Loosen: {kept}");
    assert_eq!(resolve(&mut s, "F10")["command"], "edit.undo");
    assert_eq!(resolve(&mut s, "F9")["params"], one);
    let out = run(&mut s, "settings.removeShortcut", json!({"command": "script.run", "params": one}));
    assert_eq!(out["shortcut"], Value::Null);
    assert_eq!(resolve(&mut s, "F9")["command"], Value::Null);

    // A list from before shortcuts carried params reads as it did; one with params comes back.
    let old = json!([{"command": "edit.undo", "shortcut": "Cmd+Alt+Shift+F9"}]);
    assert_eq!(run(&mut s, "settings.importShortcuts", json!({ "shortcuts": old }))["imported"], 1);
    assert_eq!(resolve(&mut s, "F11")["command"], Value::Null);
    let new = json!([{"command": "script.run", "params": {"macro": "Loosen"}, "shortcut": "Cmd+Alt+Shift+F12"}]);
    run(&mut s, "settings.importShortcuts", json!({ "shortcuts": new }));
    assert_eq!(resolve(&mut s, "F12")["params"], two);
    let reset = run(&mut s, "settings.resetShortcut", json!({}));
    assert_eq!(reset["reset"], json!([{"command": "script.run", "params": two}]));
}

#[test]
fn a_macro_read_as_text_parses_to_the_same_steps() {
    let mut s = Session::with_document();
    let steps = json!([
        {"command": "glyph.newGlyph", "params": {"name": {"$arg": "name"}}},
        {"command": "glyph.newGlyph", "params": {"name": "two words.alt"}},
        {"command": "glyph.newGlyph"},
    ]);
    let mut m = macro_of("Make", steps);
    m["args"] = json!({"name": {"type": "string", "default": "x.alt"}});
    with_macros(&mut s, &[("Make.fcmacro", m)]);
    let out = s.query("script.readText", &json!({"macro": "Make"})).unwrap();
    assert_eq!((&out["lines"], &out["header"]["title"]), (&json!(3), &json!("Make")));
    let parsed = s.query("script.parseText", &json!({"text": out["text"], "header": out["header"]})).unwrap();
    assert_eq!(parsed["errors"], json!([]));
    let read = parsed["steps"].as_array().unwrap();
    assert_eq!(read.len(), 3);
    assert_eq!(read[0]["params"], json!({"name": {"$arg": "name"}}));
    assert_eq!(read[1]["params"], json!({"name": "two words.alt"}));
    assert_eq!(read[2]["command"], "glyph.newGlyph");
    assert!(s.query("script.readText", &json!({"macro": "Nothing"})).is_err());
}
