//! `head.modified` of rewritten fonts and `output` naming a folder (rows `cli.global.timestamp`
//! and `cli.global.output`).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// A folder of its own with a TrueType font whose A is a square, `modified` 1970.
fn fixture(name: &str) -> (Session, PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("glyphcraft-stamp-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = Session::with_document();
    let nodes = json!([{"x": 60, "y": 0}, {"x": 560, "y": 0}, {"x": 560, "y": 700}, {"x": 60, "y": 700}]);
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": nodes}));
    let ttf = dir.join("Font.ttf");
    run(&mut s, "file.exportStatic", json!({ "destination": ttf, "timestamp": 0 }));
    (s, dir, ttf)
}

/// Seconds between 1904 and 1970.
const EPOCH_1970: i64 = 2_082_844_800;

fn modified(path: &Path) -> i64 {
    let font = glyphcraft_tables::read(&std::fs::read(path).unwrap(), 0).unwrap();
    i64::from_be_bytes(font.get(*b"head").unwrap()[28..36].try_into().unwrap())
}

#[test]
fn a_source_refuses_a_time_it_has_no_place_for() {
    let (mut s, dir, _) = fixture("source");
    let ufo = dir.join("Font.ufo");
    run(&mut s, "file.saveAs", json!({ "path": ufo }));
    for (id, params) in [
        ("font.transform", json!({"font": ufo, "scale": 2})),
        ("hints.remove", json!({"input": ufo})),
        ("font.subset", json!({"font": ufo, "keep": {"glyphs": ["A"]}})),
        ("outlines.decompose", json!({"inputs": [ufo]})),
        ("outlines.convertCurves", json!({"inputs": [ufo], "to": "quadratic"})),
    ] {
        for (n, (time, ok)) in [(json!(100), false), (json!("soon"), false), (json!("keep"), true)].into_iter().enumerate() {
            let out = dir.join(format!("{id}-{n}.ufo"));
            let mut p = params.clone();
            p["output"] = json!(out);
            p["timestamp"] = time.clone();
            let done = s.execute(id, &p);
            assert_eq!((done.is_ok(), out.exists()), (ok, ok), "{id} {time}: {done:?}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_changed_font_gets_the_time_asked_for() {
    let (mut s, dir, ttf) = fixture("changed");
    for (id, params) in [("font.transform", json!({"font": ttf, "scale": 2})), ("outlines.decompose", json!({"input": ttf}))] {
        // The default time: `SOURCE_DATE_EPOCH` or the clock, later than the fixture's 1970
        // whenever the command changed something.
        if id == "font.transform" {
            let out = dir.join("Default.ttf");
            let mut p = params.clone();
            p["output"] = json!(out);
            run(&mut s, id, p);
            if std::env::var_os("SOURCE_DATE_EPOCH").is_none() {
                assert!(modified(&out) > EPOCH_1970, "{id}");
            }
        }
        for (time, want) in [(json!("keep"), EPOCH_1970), (json!(100), EPOCH_1970 + 100)] {
            let out = dir.join(format!("{id}-{}.ttf", want - EPOCH_1970));
            let mut p = params.clone();
            p["output"] = json!(out);
            p["timestamp"] = time;
            run(&mut s, id, p);
            assert_eq!(modified(&out), want, "{id}");
        }
    }
    let bad = dir.join("Bad.ttf");
    assert!(s.execute("font.transform", &json!({"font": ttf, "scale": 2, "output": bad, "timestamp": "soon"})).is_err());
    assert!(!bad.exists(), "a refused command writes nothing");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_unchanged_font_keeps_its_time() {
    let (mut s, dir, ttf) = fixture("unchanged");
    let out = dir.join("Same.ttf");
    // The font has no hints to remove.
    run(&mut s, "hints.remove", json!({"input": ttf, "output": out}));
    run(&mut s, "hints.remove", json!({"input": out, "output": dir.join("Again.ttf")}));
    assert_eq!(std::fs::read(&out).unwrap(), std::fs::read(dir.join("Again.ttf")).unwrap());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_folder_as_output_takes_the_derived_name() {
    let (mut s, dir, ttf) = fixture("folder");
    let into = dir.join("made");
    std::fs::create_dir_all(&into).unwrap();
    let r = run(&mut s, "font.transform", json!({"font": ttf, "scale": 2, "output": into}));
    assert_eq!(r["output"], json!(into.join("Font.transformed.ttf")));
    let r = run(&mut s, "collection.pack", json!({"fonts": [ttf], "output": into}));
    assert_eq!(r["output"], json!(into.join("Font.ttc")));

    // A derived name that is the input is refused, and the input stays.
    let packed = into.join("Font.ttc");
    let before = std::fs::read(&packed).unwrap();
    assert!(s.execute("collection.pack", &json!({"fonts": [packed], "output": into})).is_err());
    assert_eq!(std::fs::read(&packed).unwrap(), before);
    let _ = std::fs::remove_dir_all(&dir);
}
