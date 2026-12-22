//! The shared glyph selector's `/CID` and `re:` items, the `cid` and `fd` columns of
//! `font.listGlyphs`, and `font.reportMetrics` on a source (H.cli.10).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-selectors-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn listed(r: &Value, key: &str) -> Vec<Value> {
    r["glyphs"].as_array().unwrap().iter().map(|g| g[key].clone()).collect()
}

#[test]
fn list_glyphs_reads_cids_font_dicts_and_name_patterns() {
    let dir = temp("cid");
    let mut s = Session::new();
    run(&mut s, "file.new", json!({ "familyName": "Cid Sans" }));
    run(&mut s, "cid.convertToCid", json!({ "registry": "Test", "ordering": "Identity", "supplement": 0 }));
    let path = dir.join("Cid.glyphs");
    run(&mut s, "file.saveAs", json!({ "path": path, "version": 3 }));

    let params = json!({ "columns": ["gid", "name", "cid", "fd"], "glyphs": ["/2-3", "re:[ab]"] });
    for p in [params.clone(), {
        let mut p = params.clone();
        p["font"] = json!(path);
        p
    }] {
        let r = run(&mut s, "font.listGlyphs", p);
        assert_eq!(listed(&r, "name"), [json!("A"), json!("B"), json!("a"), json!("b")], "{r}");
        assert_eq!(listed(&r, "cid")[..2], [json!(2), json!(3)]);
        assert!(listed(&r, "fd").iter().all(|fd| fd == &json!(0)), "{r}");
    }
    let one = run(&mut s, "font.listGlyphs", json!({ "columns": ["name"], "glyphs": "cid2", "excludeGlyphs": "re:.*" }));
    assert!(listed(&one, "name").is_empty(), "every glyph but .notdef is excluded, and .notdef was not chosen");
    let overlapping = run(&mut s, "font.listGlyphs", json!({ "columns": ["name"], "glyphs": "/3-4,/2-5,cid3,/2-3,B" }));
    assert_eq!(listed(&overlapping, "name"), [json!("A"), json!("B"), json!("C"), json!("D")], "each glyph once: {overlapping}");
    for bad in ["/x", "/9999", "re:(", "/5-2"] {
        assert!(s.execute("font.listGlyphs", &json!({ "glyphs": bad })).is_err(), "{bad}");
    }

    // An ordinary font has no CIDs: the column is null and CID items are refused.
    let mut plain = Session::with_document();
    let r = run(&mut plain, "font.listGlyphs", json!({ "columns": ["cid", "fd"], "glyphs": "re:[A-C]" }));
    assert_eq!(listed(&r, "cid"), [Value::Null, Value::Null, Value::Null]);
    let e = plain.execute("font.listGlyphs", &json!({ "glyphs": "/1" })).unwrap_err().to_string();
    assert!(e.contains("CID-keyed"), "{e}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn report_metrics_compiles_a_source_in_memory() {
    let dir = temp("source");
    let mut s = Session::with_document();
    let path = dir.join("Untitled.glyphs");
    run(&mut s, "file.saveAs", json!({ "path": path }));
    let r = run(&mut s, "font.reportMetrics", json!({ "font": path, "format": "json", "glyphs": "re:A|B" }));
    assert_eq!(listed(&r, "name"), [json!("A"), json!("B")], "{r}");
    assert_eq!(r["glyphs"][0]["advance"], json!(600.0));
    assert!(s.execute("font.reportMetrics", &json!({ "font": path, "face": 1 })).is_err(), "a source has no faces");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Only .notdef cannot be excluded: the first glyph of a font without one can.
#[test]
fn the_first_glyph_of_a_font_without_notdef_can_be_excluded() {
    let mut s = Session::with_document();
    let kept = run(&mut s, "font.listGlyphs", json!({ "columns": ["name"], "excludeGlyphs": "*" }));
    assert_eq!(listed(&kept, "name"), [json!(".notdef")]);
    s.edit("fixture", |f| {
        f.glyphs.retain(|g| g.name != ".notdef");
        Ok(())
    })
    .unwrap();
    let all = listed(&run(&mut s, "font.listGlyphs", json!({ "columns": ["name"] })), "name");
    let rest = listed(&run(&mut s, "font.listGlyphs", json!({ "columns": ["name"], "excludeGlyphs": [all[0]] })), "name");
    assert_eq!(rest, all[1..]);
}
