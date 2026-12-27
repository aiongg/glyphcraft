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
