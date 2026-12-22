//! `document.setDisplayStrings` and `document.displayStrings`: the stored Edit View texts, and the
//! Write DisplayStrings parameter at save.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::PathBuf;

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-display-strings-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn display_strings_are_set_saved_and_read_back() {
    let dir = temp("round-trip");
    let mut s = Session::with_document();
    let r = run(&mut s, "document.setDisplayStrings", json!({ "strings": ["AB", "/A.alt A"] }));
    assert_eq!((r["changed"].as_bool(), r["written"].as_bool()), (Some(true), Some(true)), "{r}");
    let again = run(&mut s, "document.setDisplayStrings", json!({ "strings": ["AB", "/A.alt A"] }));
    assert_eq!(again["changed"], json!(false));
    assert_eq!(run(&mut s, "document.displayStrings", json!({}))["strings"], json!(["AB", "/A.alt A"]));
    // It is not an undo step.
    assert!(run(&mut s, "document.inspect", json!({}))["documents"][0]["undo"].as_array().unwrap().is_empty());

    for name in ["Strings.glyphs", "Strings.glyphspackage"] {
        let path = dir.join(name);
        run(&mut s, "file.saveAs", json!({ "path": path }));
        let mut back = Session::new();
        run(&mut back, "file.open", json!({ "path": path }));
        assert_eq!(back.font().unwrap().display_strings.as_slice(), ["AB", "/A.alt A"], "{name}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn undo_and_redo_keep_the_display_strings() {
    let mut s = Session::with_document();
    run(&mut s, "spacing.setWidth", json!({ "glyphs": ["A"], "value": 610 }));
    run(&mut s, "document.setDisplayStrings", json!({ "strings": ["AB"] }));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(run(&mut s, "document.displayStrings", json!({}))["strings"], json!(["AB"]));
    assert!(!s.doc().unwrap().modified(), "the document is back at the font it started with");
    run(&mut s, "document.setDisplayStrings", json!({ "strings": ["CD"] }));
    run(&mut s, "edit.redo", json!({}));
    assert_eq!(run(&mut s, "document.displayStrings", json!({}))["strings"], json!(["CD"]));
    assert_eq!(s.font().unwrap().glyph("A").unwrap().layers[0].width, 610.0);
}

#[test]
fn the_write_display_strings_parameter_keeps_them_out_of_the_file() {
    let dir = temp("withheld");
    let mut s = Session::with_document();
    run(&mut s, "document.setDisplayStrings", json!({ "strings": ["AB"] }));
    run(&mut s, "font.customParameters.add", json!({ "scope": "font", "name": "Write DisplayStrings", "value": false }));
    let r = run(&mut s, "document.displayStrings", json!({}));
    assert_eq!((r["strings"].clone(), r["written"].as_bool()), (json!(["AB"]), Some(false)), "held, not written: {r}");

    let flat = dir.join("Flat.glyphs");
    run(&mut s, "file.saveAs", json!({ "path": flat }));
    // The parameter's own name is in the file; the key is not.
    assert!(!std::fs::read_to_string(&flat).unwrap().contains("DisplayStrings = "));
    let package = dir.join("Package.glyphspackage");
    run(&mut s, "file.saveAs", json!({ "path": package }));
    assert!(!package.join("UIState.plist").exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn display_strings_over_the_limits_are_refused() {
    let mut s = Session::with_document();
    let many: Vec<String> = (0..257).map(|n| n.to_string()).collect();
    assert!(s.execute("document.setDisplayStrings", &json!({ "strings": many })).is_err());
    assert!(s.execute("document.setDisplayStrings", &json!({ "strings": ["x".repeat(64 * 1024 + 1)] })).is_err());
    assert_eq!(run(&mut s, "document.displayStrings", json!({}))["strings"], json!([]));
}
