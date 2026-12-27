//! The file picker a command asks for, and what opening a path does (H11.file.1):
//! `file.pickerRequest` and `file.classifyPath`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_testkit::{rect, temp_dir};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn query(s: &mut Session, id: &str, p: Value) -> Value {
    s.query(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn picker(s: &mut Session, command: &str) -> Value {
    query(s, "file.pickerRequest", json!({"command": command}))
}

#[test]
fn save_as_offers_the_title_with_the_format_the_document_was_saved_in() {
    let dir = temp_dir("file-picker-glyphs");
    let mut s = Session::with_document();
    run(&mut s, "file.saveAs", json!({"path": dir.join("Title.glyphs")}));

    let r = picker(&mut s, "file.saveAs");
    assert_eq!(r["mode"], "save", "{r}");
    assert_eq!(r["param"], "path", "{r}");
    assert_eq!(r["fileName"], "Title.glyphs", "{r}");
    assert_eq!(r["suggestedExtension"], "glyphs", "{r}");
    assert_eq!(r["fill"], "one", "{r}");
    // Each format is a type of its own, the document's first: the panel starts with it.
    assert_eq!(r["filters"][0], json!({"name": "Glyphs", "extensions": ["glyphs"]}), "{r}");
    let offered: Vec<&str> = r["filters"].as_array().unwrap().iter().filter_map(|f| f["extensions"][0].as_str()).collect();
    assert_eq!(offered, ["glyphs", "glyphcraft", "glyphspackage", "ufo", "ufoz", "designspace"], "{r}");

    // Save writes the file back without asking, and a command given its path runs as given.
    assert!(picker(&mut s, "file.save").is_null());
    let given = query(&mut s, "file.pickerRequest", json!({"command": "file.saveAs", "params": {"path": dir.join("Other.glyphs")}}));
    assert!(given.is_null(), "{given}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn save_of_a_compiled_font_asks_as_save_as_for_a_native_file() {
    let dir = temp_dir("file-picker-ttf");
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(60.0, 0.0, 560.0, 700.0)}));
    let ttf = dir.join("Compiled.ttf");
    run(&mut s, "file.exportStatic", json!({"destination": ttf, "timestamp": 0}));

    let mut opened = Session::new();
    run(&mut opened, "file.open", json!({"path": ttf}));
    let r = picker(&mut opened, "file.save");
    assert_eq!((&r["mode"], &r["title"], &r["param"]), (&json!("save"), &json!("Save"), &json!("path")), "{r}");
    assert_eq!(r["suggestedExtension"], "glyphcraft", "{r}");
    assert!(r["fileName"].as_str().unwrap().ends_with(".glyphcraft"), "{r}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn open_asks_for_many_files_with_the_fonts_filter() {
    let mut s = Session::new();
    let r = picker(&mut s, "file.open");
    assert_eq!((&r["mode"], &r["fill"], &r["param"]), (&json!("openMany"), &json!("each"), &json!("path")), "{r}");
    let filters = r["filters"].as_array().unwrap();
    let fonts = filters.iter().find(|f| f["name"] == "Fonts").expect("a Fonts filter");
    let extensions: Vec<&str> = fonts["extensions"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(["glyphs", "ufo", "ttf", "otf", "pcf", "gz"].iter().all(|e| extensions.contains(e)), "{extensions:?}");
    let all = &filters[0]["extensions"];
    assert!(all.as_array().unwrap().iter().any(|e| e == "fcmacro"), "the first filter offers macros too: {all}");

    // A command that never asks for a file needs no picker.
    assert!(picker(&mut s, "glyph.newGlyph").is_null());
}

#[test]
fn classify_path_says_what_opening_a_file_does() {
    let mut s = Session::new();
    let mut classify = |path: &str| query(&mut s, "file.classifyPath", json!({"path": path}));

    let r = classify("/fonts/x.pcf.gz");
    assert_eq!((&r["opensAs"], &r["format"]), (&json!("font"), &json!("pcf.gz")), "{r}");
    assert!(r.get("saveFormat").is_none(), "{r}");
    let r = classify("/plugins/y.wasm");
    assert_eq!(r["opensAs"], "extension", "{r}");
    let r = classify("z.svg");
    assert_eq!(r["opensAs"], "image", "{r}");
    let r = classify("Tighten.FCMACRO");
    assert_eq!(r["opensAs"], "macro", "{r}");
    let r = classify("/tex/cmr10.600pk");
    assert_eq!((&r["opensAs"], &r["format"]), (&json!("font"), &json!("pk")), "{r}");
    let r = classify("/sources/Font.UFO/");
    assert_eq!((&r["opensAs"], &r["saveFormat"]), (&json!("font"), &json!("ufo")), "{r}");
    let r = classify("Family.glyphcraftproject");
    assert_eq!(r["opensAs"], "project", "{r}");
    assert_eq!(classify("notes.gz")["opensAs"], "none");
    assert_eq!(classify("README")["opensAs"], "none");
}

/// The next save of a font whose file was moved or deleted asks where to, and writes nothing at the old place by itself.
#[test]
fn save_of_a_font_whose_file_is_gone_asks_for_a_place() {
    let dir = temp_dir("file-picker-gone");
    let (old, new) = (dir.join("Old.glyphcraft"), dir.join("New.glyphcraft"));
    let mut s = Session::with_document();
    run(&mut s, "file.saveAs", json!({"path": old}));
    assert!(picker(&mut s, "file.save").is_null());
    std::fs::rename(&old, &new).unwrap();
    run(&mut s, "glyph.newGlyph", json!({"name": "A.alt"}));

    let asked = query(&mut s, "file.questions", json!({"command": "file.save"}));
    assert_eq!(asked["questions"], json!([]), "{asked}");
    assert_eq!(picker(&mut s, "file.save")["mode"], "save");
    let e = s.execute("file.save", &json!({})).unwrap_err().to_string();
    assert!(e.contains("Old.glyphcraft") && !old.exists(), "{e}");
    assert!(s.doc().unwrap().modified(), "the work is still unsaved");

    run(&mut s, "file.save", json!({"force": true}));
    assert!(old.exists());

    // Recovered work whose file is gone as well.
    std::fs::remove_file(&old).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.openRecovered", json!({"path": new, "original": old}));
    assert_eq!(picker(&mut s, "file.save")["mode"], "save");
    assert!(s.execute("file.save", &json!({})).is_err() && !old.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn save_writes_no_source_under_the_name_of_a_finished_font() {
    let dir = temp_dir("file-picker-ending");
    let mut s = Session::with_document();
    for name in ["x.ttf", "x.OTF", "x.txt"] {
        let path = dir.join(name);
        assert!(s.execute("file.save", &json!({"path": path})).is_err(), "{name}");
        assert!(!path.exists(), "{name}");
    }
    run(&mut s, "file.save", json!({"path": dir.join("Plain")}));
    // A document goes on in its own file, whatever that is called.
    std::fs::rename(dir.join("Plain"), dir.join("Copy.old")).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({"path": dir.join("Copy.old")}));
    run(&mut s, "file.save", json!({"path": dir.join("Copy.old")}));
    let _ = std::fs::remove_dir_all(&dir);
}
