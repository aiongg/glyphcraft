//! The memory file store (`files.*`): documents go into the engine and come back out as bytes,
//! the way the browser host uses it, and nothing reaches the disk.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use glyphcraft_engine::Session;
use glyphcraft_testkit::{rect, temp_dir};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn listed(s: &mut Session, prefix: &std::path::Path) -> Vec<String> {
    let r = run(s, "files.list", json!({"prefix": prefix}));
    r["files"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap().to_string()).collect()
}

/// A UFO's files, as the UFO writer writes them, for a font whose `A` has an outline.
fn ufo_files() -> std::collections::BTreeMap<String, Vec<u8>> {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(60.0, 0.0, 560.0, 700.0)}));
    glyphcraft_io_ufo::ufo::write(s.font().unwrap()).unwrap()
}

#[test]
fn a_ufo_put_in_memory_opens_edits_saves_and_reads_back_without_touching_the_disk() {
    let dir = temp_dir("files-store-ufo");
    let mem = dir.join("mem");
    let files = ufo_files();
    let mut s = Session::new();
    for (rel, bytes) in &files {
        let r = run(&mut s, "files.put", json!({"path": mem.join("A.ufo").join(rel), "data": STANDARD.encode(bytes)}));
        assert_eq!(r["bytes"], bytes.len());
    }
    assert_eq!(listed(&mut s, &mem.join("A.ufo")).len(), files.len());

    let opened = run(&mut s, "file.open", json!({"path": mem.join("A.ufo")}));
    assert_eq!(opened["format"], "ufo", "{opened}");
    assert!(!s.font().unwrap().glyph("A").unwrap().layers[0].shapes.is_empty());
    run(&mut s, "path.addPath", json!({"glyph": "B", "nodes": rect(80.0, 0.0, 500.0, 700.0)}));

    run(&mut s, "files.put", json!({"path": mem.join("out"), "asFolder": true}));
    let saved = run(&mut s, "file.saveAs", json!({"path": mem.join("out/B.glyphs")}));
    assert_eq!(saved["format"], "glyphs", "{saved}");
    let got = run(&mut s, "files.get", json!({"path": mem.join("out/B.glyphs")}));
    let bytes = STANDARD.decode(got["data"].as_str().unwrap()).unwrap();
    assert_eq!(got["bytes"], bytes.len());
    assert!(bytes.starts_with(b"{"));

    // The saved bytes open again, in another session, with the edit in them.
    let mut t = Session::new();
    run(&mut t, "file.open", json!({"path": mem.join("out/B.glyphs")}));
    assert!(!t.font().unwrap().glyph("B").unwrap().layers[0].shapes.is_empty());

    assert!(std::fs::read_dir(&dir).unwrap().next().is_none(), "nothing reached the disk");
    let r = run(&mut s, "files.remove", json!({"path": &mem}));
    assert_eq!(r["removed"], files.len() + 1);
    assert!(listed(&mut s, &mem).is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn ufos_exported_into_a_memory_folder_stay_in_memory_and_open() {
    let dir = temp_dir("files-store-export");
    let out = dir.join("ufos");
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(60.0, 0.0, 560.0, 700.0)}));
    run(&mut s, "files.put", json!({"path": &out, "asFolder": true}));
    let r = run(&mut s, "file.exportUfo", json!({"destination": &out}));
    let ufo = r["files"][0]["path"].as_str().unwrap().to_string();
    assert!(listed(&mut s, std::path::Path::new(&ufo)).iter().any(|p| p.ends_with("metainfo.plist")), "{r}");
    assert!(!out.exists(), "the export stayed in memory");

    let mut t = Session::new();
    let opened = run(&mut t, "file.open", json!({"path": ufo}));
    assert_eq!(opened["format"], "ufo", "{opened}");
    assert!(!t.font().unwrap().glyph("A").unwrap().layers[0].shapes.is_empty());
    run(&mut s, "files.remove", json!({"path": &out}));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn text_files_round_trip_and_bad_requests_change_nothing() {
    let dir = temp_dir("files-store-text");
    let note = dir.join("notes/a.fea");
    let mut s = Session::new();
    run(&mut s, "files.put", json!({"path": &note, "text": "languagesystem DFLT dflt;\n"}));
    let got = run(&mut s, "files.get", json!({"path": &note}));
    assert_eq!(STANDARD.decode(got["data"].as_str().unwrap()).unwrap(), b"languagesystem DFLT dflt;\n");

    let other = dir.join("notes/b.fea");
    for bad in [
        json!({"path": &other, "data": "AAAA", "text": "x"}),
        json!({"path": &other}),
        json!({"path": &other, "data": "not base64 !"}),
        json!({"path": ""}),
        json!({"path": note.join("under-a-file.fea"), "text": "x"}),
        json!({"path": dir.join("notes"), "text": "x"}),
    ] {
        assert!(s.execute("files.put", &bad).is_err(), "{bad}");
    }
    assert!(s.execute("files.get", &json!({"path": &other})).is_err(), "nothing is held there");
    assert_eq!(listed(&mut s, &dir.join("notes")).len(), 1);

    // A file held in memory counts as existing: noClobber keeps it, and a UFO does not go in its place.
    let font = dir.join("notes/Font.ttf");
    run(&mut s, "file.new", json!({}));
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(60.0, 0.0, 560.0, 700.0)}));
    run(&mut s, "files.put", json!({"path": dir.join("notes"), "asFolder": true}));
    run(&mut s, "file.exportStatic", json!({"destination": &font, "timestamp": 0}));
    let out = dir.join("notes/Out.ttf");
    run(&mut s, "files.put", json!({"path": &out, "text": "taken"}));
    let e = s.execute("hints.remove", &json!({"input": &font, "output": &out, "noClobber": true})).unwrap_err().to_string();
    assert!(e.contains("noClobber"), "{e}");
    let e = s.execute("file.saveAs", &json!({"path": &out, "format": "ufo"})).unwrap_err().to_string();
    assert!(e.contains("it is a file"), "{e}");
    let got = run(&mut s, "files.get", json!({"path": &out}));
    assert_eq!(STANDARD.decode(got["data"].as_str().unwrap()).unwrap(), b"taken");
    for path in [&font, &out] {
        run(&mut s, "files.remove", json!({"path": path}));
    }

    run(&mut s, "files.remove", json!({"path": &note}));
    assert!(s.execute("files.get", &json!({"path": &note})).is_err());
    assert!(std::fs::read_dir(&dir).unwrap().next().is_none(), "nothing reached the disk");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_feature_file_in_memory_imports_with_its_includes() {
    let dir = temp_dir("files-store-features");
    let folder = dir.join("feat");
    let mut s = Session::with_document();
    run(&mut s, "files.put", json!({"path": folder.join("classes.fea"), "text": "@Upper = [A B C];\n"}));
    run(&mut s, "files.put", json!({"path": folder.join("main.fea"), "text": "include(classes.fea);\nfeature kern {\n  pos A V -50;\n} kern;\n"}));
    let r = run(&mut s, "file.importFeatures", json!({"file": folder.join("main.fea")}));
    assert_eq!(r["includes"], json!(["classes.fea"]), "{r}");
    assert!(r["classes"].as_array().unwrap().iter().any(|c| c == "Upper"), "{r}");
    assert!(r["features"].as_array().unwrap().iter().any(|f| f == "kern"), "{r}");
    run(&mut s, "files.remove", json!({"path": &folder}));
    assert!(std::fs::read_dir(&dir).unwrap().next().is_none(), "nothing reached the disk");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_folder_of_fonts_in_memory_is_audited() {
    let dir = temp_dir("files-store-audit");
    let folder = dir.join("fonts");
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(60.0, 0.0, 560.0, 700.0)}));
    run(&mut s, "files.put", json!({"path": &folder, "asFolder": true}));
    run(&mut s, "file.exportStatic", json!({"destination": folder.join("One.ttf"), "timestamp": 0}));
    run(&mut s, "files.put", json!({"path": folder.join("notes.txt"), "text": "not a font"}));
    let r = run(&mut s, "audit.run", json!({"target": &folder, "scope": ["binary"]}));
    assert_eq!(r["target"]["fonts"].as_array().map(Vec::len), Some(1), "{r}");
    run(&mut s, "files.remove", json!({"path": &folder}));
    assert!(std::fs::read_dir(&dir).unwrap().next().is_none(), "nothing reached the disk");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn whole_file_commands_take_folders_held_in_memory() {
    let dir = temp_dir("files-store-folders");
    let mem = dir.join("mem");
    let source = mem.join("A.ufo");
    let mut s = Session::new();
    run(&mut s, "files.put", json!({"path": &mem, "asFolder": true}));
    for (rel, bytes) in &ufo_files() {
        run(&mut s, "files.put", json!({"path": source.join(rel), "data": STANDARD.encode(bytes)}));
    }
    let is_ufo = |s: &mut Session, name: &str| listed(s, &mem.join(name)).iter().any(|p| p.ends_with("metainfo.plist"));

    // Each reads the UFO as a source and writes one beside it, in memory too.
    run(&mut s, "font.transform", json!({"font": &source, "unitsPerEm": 2000, "output": mem.join("Scaled.ufo")}));
    run(&mut s, "outlines.addExtremes", json!({"input": &source, "output": mem.join("Extremes.ufo")}));
    run(&mut s, "outlines.convertCurves", json!({"input": &source, "to": "quadratic", "output": mem.join("Quadratic.ufo")}));
    run(&mut s, "font.subset", json!({"font": &source, "keep": {"glyphs": ["A"]}, "output": mem.join("Subset.ufo")}));
    for name in ["Scaled.ufo", "Extremes.ufo", "Quadratic.ufo", "Subset.ufo"] {
        assert!(is_ufo(&mut s, name), "{name}");
    }
    let mut t = Session::new();
    run(&mut t, "file.open", json!({"path": mem.join("Scaled.ufo")}));
    assert_eq!(t.font().unwrap().units_per_em, 2000);

    // Two folders of compiled fonts are compared name by name.
    run(&mut s, "file.open", json!({"path": &source}));
    for name in ["old/Font.ttf", "new/Font.ttf", "new/More.ttf"] {
        run(&mut s, "file.exportStatic", json!({"destination": mem.join(name), "timestamp": 0}));
    }
    let r = run(&mut s, "font.diff", json!({"a": mem.join("old"), "b": mem.join("new")}));
    assert_eq!((r["pairs"].as_array().unwrap().len(), &r["pairs"][0]["identical"], &r["onlyB"]), (1, &json!(true), &json!(["More.ttf"])), "{r}");
    let r = run(&mut s, "font.diff", json!({"a": mem.join("old/Font.ttf"), "b": mem.join("new")}));
    assert_eq!(r["identical"], true, "{r}");

    // A UFO staged as a folder is kept whole, and replaces a longer one without leaving its files.
    let made = mem.join("Subset.ufo");
    run(&mut s, "files.put", json!({"path": made.join("glyphs/left_over.glif"), "text": "x"}));
    run(&mut s, "font.convert", json!({"input": mem.join("old/Font.ttf"), "to": "ufo", "output": &made}));
    let files = listed(&mut s, &made);
    assert!(files.iter().any(|p| p.ends_with("metainfo.plist")) && !files.iter().any(|p| p.ends_with("left_over.glif")), "{files:?}");
    run(&mut t, "file.open", json!({"path": &made}));

    // noClobber sees a file held in memory.
    let taken = mem.join("new/Font.ttf");
    let e = s.execute("tables.edit", &json!({"font": mem.join("old/Font.ttf"), "delete": ["name"], "output": &taken, "noClobber": true}));
    assert!(e.unwrap_err().to_string().contains("noClobber"));

    assert!(std::fs::read_dir(&dir).unwrap().next().is_none(), "nothing reached the disk");
    run(&mut s, "files.remove", json!({"path": &mem}));
    std::fs::remove_dir_all(&dir).unwrap();
}
