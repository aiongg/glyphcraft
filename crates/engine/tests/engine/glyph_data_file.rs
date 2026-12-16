//! Custom glyph data files (M4.22): `glyphData.readFile`, `.writeFile`, `.setEntries` and
//! `.compareFiles` on small files written in the test.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-glyph-data-file-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn written_entries_read_back_equal() {
    let dir = scratch("roundtrip");
    let path = dir.join("GlyphData.xml");
    let mut s = Session::new();
    let entries = json!([
        {"name": "A.ss01", "category": "Letter", "subCategory": "Uppercase", "case": "upper", "script": "latin", "unicode": "E000",
         "altNames": ["Aalt", "Asalt"], "description": "A & \"stylistic\" <one>", "sortName": "A.zz", "anchors": "top, bottom"},
        {"name": "myMark", "category": "Mark", "subCategory": "Nonspacing", "direction": "RTL", "production": "uniE001"},
    ]);
    let out = run(&mut s, "glyphData.writeFile", json!({"path": path, "entries": entries}));
    assert_eq!(out["count"], 2);
    let read = run(&mut s, "glyphData.readFile", json!({"path": path}));
    assert_eq!(read["entries"], entries);
    assert_eq!(read["problems"], json!([]));
    // The written file is a custom file the glyph database reads.
    let bytes = std::fs::read(&path).unwrap();
    let data = glyphcraft_engine::model::glyphdata::GlyphData::with_custom_files(&[&bytes]).unwrap();
    assert_eq!(data.record("A.ss01").unwrap().unicode, Some(0xE000));
}

#[test]
fn builtin_records_start_a_file() {
    let dir = scratch("builtin");
    let path = dir.join("GlyphData.xml");
    let mut s = Session::new();
    let out = run(
        &mut s,
        "glyphData.writeFile",
        json!({"path": path, "from": "builtin", "names": ["A", "aacute"], "entries": [{"name": "aacute", "category": "Letter", "script": "latin"}]}),
    );
    assert_eq!(out["count"], 2);
    let read = run(&mut s, "glyphData.readFile", json!({"path": path}));
    assert_eq!(read["entries"][0]["unicode"], "0041");
    assert_eq!(read["entries"][0]["description"], "LATIN CAPITAL LETTER A");
    assert_eq!(read["entries"][1], json!({"name": "aacute", "category": "Letter", "script": "latin"}));
    assert!(s.execute("glyphData.writeFile", &json!({"path": path, "from": "builtin", "names": ["noSuchGlyphName"]})).is_err());
}

#[test]
fn problems_refuse_a_write_and_a_read_lists_them() {
    let dir = scratch("problems");
    let path = dir.join("GlyphData.xml");
    let mut s = Session::new();
    for entries in [
        json!([{"name": "a", "category": "Letter"}, {"name": "a", "category": "Mark"}]),
        json!([{"name": "a", "category": "Letter", "unicode": "0061"}, {"name": "b", "category": "Letter", "unicode": "0061"}]),
        json!([{"name": "a b", "category": "Letter"}]),
        json!([{"name": "a", "category": "Lettre"}]),
        json!([{"name": "a"}]),
        json!([{"name": "a", "category": "Letter", "colour": "red"}]),
        json!([{"name": "a", "category": "Letter", "unicode": "D800"}]),
    ] {
        let e = s.execute("glyphData.writeFile", &json!({"path": path, "entries": entries}));
        assert!(e.is_err(), "{entries} was written");
        assert!(!path.exists(), "{entries} left a file");
    }
    std::fs::write(
        &path,
        "<glyphData>\n<glyph name=\"a\" category=\"Letter\" unicode=\"0061\"/>\n<glyph name=\"b\" category=\"Letter\" unicode=\"0061\"/>\n</glyphData>\n",
    )
    .unwrap();
    let read = run(&mut s, "glyphData.readFile", json!({"path": path}));
    assert_eq!(read["problems"].as_array().unwrap().len(), 1);
    assert_eq!(read["problems"][0]["name"], "b");
    assert_eq!(read["problems"][0]["line"], 3);
}

#[test]
fn hostile_files_fail_with_a_message() {
    let dir = scratch("hostile");
    let mut s = Session::new();
    let cases = [
        (
            "entities",
            r#"<!DOCTYPE glyphData [<!ENTITY a "aaaa"><!ENTITY b "&a;&a;">]><glyphData><glyph name="&b;" category="Letter"/></glyphData>"#
                .to_string(),
        ),
        ("deep", format!("<glyphData>{}</glyphData>", "<glyph name=\"a\" category=\"Letter\">".repeat(1000))),
        ("long", format!("<glyphData><glyph name=\"{}\" category=\"Letter\"/></glyphData>", "a".repeat(1 << 16))),
        ("not xml", "\u{0}\u{1}binary".to_string()),
    ];
    for (tag, text) in cases {
        let path = dir.join(format!("{tag}.xml"));
        std::fs::write(&path, text).unwrap();
        let e = s.execute("glyphData.readFile", &json!({"path": path})).expect_err(tag);
        assert!(e.to_string().contains("glyph data"), "{tag}: {e}");
    }
    let big = dir.join("big.xml");
    std::fs::write(&big, vec![b' '; glyphcraft_engine::model::glyphdata::xml::MAX_FILE_BYTES + 1]).unwrap();
    assert!(s.execute("glyphData.readFile", &json!({"path": big})).is_err());
    assert!(s.execute("glyphData.readFile", &json!({"path": dir.join("missing.xml")})).is_err());
}

#[test]
fn set_entries_is_all_or_nothing() {
    let dir = scratch("set");
    let path = dir.join("GlyphData.xml");
    let mut s = Session::new();
    run(
        &mut s,
        "glyphData.writeFile",
        json!({"path": path, "entries": [
            {"name": "a.alt", "category": "Letter", "script": "latin"},
            {"name": "b.alt", "category": "Letter", "unicode": "E000"},
            {"name": "c.alt", "category": "Letter"},
        ]}),
    );
    let before = std::fs::read(&path).unwrap();
    for refused in [
        json!({"remove": ["zzz"]}),
        json!({"change": [{"name": "zzz", "fields": {"script": "greek"}}]}),
        json!({"change": [{"name": "a.alt", "fields": {"category": "Lettre"}}]}),
        json!({"add": [{"name": "c.alt", "category": "Mark"}]}),
        json!({"remove": ["c.alt"], "add": [{"name": "d.alt", "category": "Letter", "unicode": "E000"}]}),
        json!({"change": [{"name": "a.alt", "fields": {"name": "b.alt"}}]}),
    ] {
        let mut params = refused.clone();
        params["path"] = json!(path);
        assert!(s.execute("glyphData.setEntries", &params).is_err(), "{refused} was accepted");
        assert_eq!(std::fs::read(&path).unwrap(), before, "{refused} changed the file");
    }
    let out = run(
        &mut s,
        "glyphData.setEntries",
        json!({"path": path, "remove": ["c.alt"], "change": [{"name": "a.alt", "fields": {"script": null, "case": "lower", "name": "a.ss01"}}],
               "add": [{"name": "d.alt", "category": "Symbol"}]}),
    );
    assert_eq!(out["count"], 3);
    let read = run(&mut s, "glyphData.readFile", json!({"path": path}));
    let names: Vec<&str> = read["entries"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["a.ss01", "b.alt", "d.alt"]);
    assert_eq!(read["entries"][0], json!({"name": "a.ss01", "category": "Letter", "case": "lower"}));
    // With `output` the input stays as it is.
    let other = dir.join("Other.xml");
    let now = std::fs::read(&path).unwrap();
    run(&mut s, "glyphData.setEntries", json!({"path": path, "remove": ["d.alt"], "output": other}));
    assert_eq!(std::fs::read(&path).unwrap(), now);
    assert_eq!(run(&mut s, "glyphData.readFile", json!({"path": other}))["entries"].as_array().unwrap().len(), 2);
}

#[test]
fn compare_lists_added_removed_and_changed_entries() {
    let dir = scratch("compare");
    let (a, b) = (dir.join("a.xml"), dir.join("b.xml"));
    let mut s = Session::new();
    run(
        &mut s,
        "glyphData.writeFile",
        json!({"path": a, "entries": [{"name": "x", "category": "Letter"}, {"name": "y", "category": "Letter", "script": "latin"}, {"name": "z", "category": "Mark"}]}),
    );
    run(
        &mut s,
        "glyphData.writeFile",
        json!({"path": b, "entries": [{"name": "y", "category": "Number", "script": "latin", "unicode": "E000"}, {"name": "z", "category": "Mark"}, {"name": "w", "category": "Symbol"}]}),
    );
    let c = run(&mut s, "glyphData.compareFiles", json!({"a": a, "b": b}));
    assert_eq!(c["added"], json!(["w"]));
    assert_eq!(c["removed"], json!(["x"]));
    assert_eq!(c["changed"], json!([{"name": "y", "fields": {"unicode": [null, "E000"], "category": ["Letter", "Number"]}}]));
}
