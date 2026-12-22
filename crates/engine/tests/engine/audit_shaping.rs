//! `check.layout.shapingRegression`: the project's shaping test files, run on the compiled fonts.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};

use glyphcraft_engine::Session;
use glyphcraft_engine::file_access::{AutomationRoots, confine};
use glyphcraft_testkit::rect;
use serde_json::{Value, json};

const CHECK: &str = "check.layout.shapingRegression";

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-shaping-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("tests")).unwrap();
    dir
}

/// A saved source in `dir`: A (500 wide) and B (600 wide), and two combining accents whose
/// outlines lie on each other. `shapingTests` is the folder `tests` beside it.
fn source(dir: &Path) -> Session {
    let mut s = Session::with_document();
    // The compiled fonts keep the source's glyph names.
    run(&mut s, "font.customParameters.add", json!({"scope": "font", "name": "Don't use Production Names", "value": true}));
    for (glyph, width) in [("A", 500), ("B", 600)] {
        run(&mut s, "spacing.setWidth", json!({"glyphs": [glyph], "value": width}));
        run(&mut s, "path.addPath", json!({"glyph": glyph, "nodes": rect(50.0, 0.0, 250.0, 200.0)}));
    }
    for (name, unicode) in [("gravecomb", 0x300), ("acutecomb", 0x301)] {
        run(&mut s, "glyph.newGlyph", json!({"name": name, "unicodes": [unicode], "width": 0}));
        run(&mut s, "path.addPath", json!({"glyph": name, "nodes": rect(-200.0, 500.0, -100.0, 600.0)}));
        // Both anchors at one point: the second accent lands exactly on the first.
        for anchor in ["_top", "top"] {
            run(&mut s, "anchor.add", json!({"glyph": name, "name": anchor, "x": -150, "y": 500}));
        }
    }
    run(&mut s, "anchor.add", json!({"glyph": "A", "name": "top", "x": 150, "y": 500}));
    run(&mut s, "audit.config.set", json!({"values": {"shapingTests": "tests"}}));
    run(&mut s, "file.saveAs", json!({"path": dir.join("Font.glyphcraft")}));
    s
}

fn write(dir: &Path, name: &str, doc: &Value) {
    std::fs::write(dir.join("tests").join(name), doc.to_string()).unwrap();
}

fn audit(s: &mut Session, mut p: Value) -> Vec<(String, String)> {
    p["profile"] = json!("strict");
    let r = run(s, "audit.run", p);
    r["results"].as_array().unwrap().iter().map(|f| (f["code"].as_str().unwrap().to_string(), f["message"].as_str().unwrap().to_string())).collect()
}

fn codes(found: &[(String, String)]) -> Vec<&str> {
    let mut codes: Vec<&str> = found.iter().map(|f| f.0.as_str()).collect();
    codes.sort_unstable();
    codes
}

fn message<'a>(found: &'a [(String, String)], code: &str) -> &'a str {
    found.iter().find(|f| f.0 == code).map_or("", |f| f.1.as_str())
}

#[test]
fn a_passing_suite_is_silent_and_a_wrong_advance_is_reported() {
    let dir = scratch("advance");
    let mut s = source(&dir);
    let q = json!({"checks": [CHECK]});
    let doc = |second: u32| {
        json!({"tests": [
            {"input": "AB", "expectation": format!("A=0+500|B=1+{second}")},
            {"input": "BA", "expectation": "B|A"},
        ]})
    };
    write(&dir, "latin.json", &doc(600));
    assert_eq!(audit(&mut s, q.clone()), [], "the suite passes");
    write(&dir, "latin.json", &doc(601));
    let found = audit(&mut s, q);
    assert_eq!(codes(&found), ["shaping-differs"]);
    assert!(found[0].1.contains("latin.json") && found[0].1.contains("B=1+600"), "{}", found[0].1);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn forbidden_glyphs_and_colliding_marks_are_reported() {
    let dir = scratch("forbidden");
    let mut s = source(&dir);
    let q = json!({"checks": [CHECK]});
    // U+4E00 is not in the font, so it shapes to .notdef.
    write(&dir, "a.json", &json!({"configuration": {"forbidden_glyphs": [".notdef"]}, "tests": [{"input": "A\u{4E00}"}, {"input": "AB"}]}));
    write(
        &dir,
        "b.json",
        &json!({"configuration": {"collidoscope": {"marks": true}}, "tests": [
            {"input": "A\u{301}\u{300}"},
            {"input": "A\u{301}\u{300}", "allowedcollisions": ["acutecomb/gravecomb"]},
            {"input": "A\u{301}B"},
        ]}),
    );
    let found = audit(&mut s, q);
    assert_eq!(codes(&found), ["collision", "forbidden-glyph"], "{found:?}");
    assert!(message(&found, "forbidden-glyph").contains(".notdef"), "{found:?}");
    assert!(message(&found, "collision").contains("acutecomb/gravecomb"), "{found:?}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_broken_suite_is_a_result_and_the_other_files_still_run() {
    let dir = scratch("broken");
    let mut s = source(&dir);
    std::fs::write(dir.join("tests/a.json"), "{\"tests\": [").unwrap();
    write(&dir, "b.json", &json!({"cases": []}));
    write(&dir, "c.json", &json!({"tests": [{"expectation": "A"}, {"input": "A", "expectation": "B"}]}));
    let found = audit(&mut s, json!({"checks": [CHECK]}));
    assert_eq!(codes(&found), ["shaping-differs", "shaping-test-file", "shaping-test-file", "shaping-test-file"], "{found:?}");
    // A path that leads nowhere is not a pass either.
    run(&mut s, "audit.config.set", json!({"values": {"shapingTests": "missing.json"}}));
    let found = audit(&mut s, json!({"checks": [CHECK]}));
    assert_eq!(codes(&found), ["shaping-test-file"], "{found:?}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn expectations_and_filters_follow_the_font_file_name() {
    let dir = scratch("names");
    let mut s = source(&dir);
    let out = dir.join("out");
    run(&mut s, "font.compile", json!({"timestamp": 0, "destination": out}));
    let built = std::fs::read_dir(&out).unwrap().flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|x| x == "ttf")).unwrap();
    for name in ["Alpha.ttf", "Beta.ttf"] {
        std::fs::copy(&built, dir.join(name)).unwrap();
    }
    write(
        &dir,
        "names.json",
        &json!({"tests": [
            {"input": "A", "expectation": {"Alpha.ttf": "B", "default": "A"}},
            {"input": "B", "expectation": "A", "only": ["Beta.ttf"]},
            {"input": "B", "expectation": "A", "exclude": ["Alpha.ttf", "Beta.ttf"]},
        ]}),
    );
    let at =
        |s: &mut Session, font: &str| audit(s, json!({"target": dir.join(font), "checks": [CHECK], "values": {"shapingTests": "tests/names.json"}}));
    let alpha = at(&mut s, "Alpha.ttf");
    assert_eq!(alpha.len(), 1, "{alpha:?}");
    assert!(alpha[0].1.contains("shaping `A`"), "{}", alpha[0].1);
    let beta = at(&mut s, "Beta.ttf");
    assert_eq!(beta.len(), 1, "{beta:?}");
    assert!(beta[0].1.contains("shaping `B`"), "{}", beta[0].1);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn test_files_outside_the_read_root_are_refused() {
    let base = scratch("roots");
    let (inside, outside) = (base.join("in"), base.join("outside"));
    for d in [&inside, &outside] {
        std::fs::create_dir_all(d.join("tests")).unwrap();
    }
    let mut s = source(&inside);
    write(&outside, "secret.json", &json!({"tests": [{"input": "A", "expectation": "B"}]}));
    let roots = AutomationRoots::new(Some(&inside), Some(&inside)).unwrap().unwrap();
    run(&mut s, "audit.config.set", json!({"values": {"shapingTests": outside.join("tests")}}));
    let found = confine(Some(&roots), || audit(&mut s, json!({"checks": [CHECK]})));
    assert_eq!(codes(&found), ["shaping-test-file"], "{found:?}");
    assert!(found[0].1.contains("outside the read root"), "{}", found[0].1);
    let _ = std::fs::remove_dir_all(base);
}

/// A font without glyph names: glyph 0 is still .notdef, and other names cannot be looked for.
#[test]
fn a_font_without_glyph_names_is_tested_for_notdef() {
    let dir = scratch("nameless");
    let mut s = source(&dir);
    let out = dir.join("out");
    run(&mut s, "font.compile", json!({"timestamp": 0, "destination": out, "formats": ["ttf"], "postFormat": 3}));
    let built = std::fs::read_dir(&out).unwrap().flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|x| x == "ttf")).unwrap();
    let mut at = |forbidden: Value| {
        write(&dir, "a.json", &json!({"configuration": {"forbidden_glyphs": forbidden}, "tests": [{"input": "A\u{4E00}"}]}));
        audit(&mut s, json!({"target": built, "checks": [CHECK], "values": {"shapingTests": dir.join("tests")}}))
    };
    assert_eq!(codes(&at(json!([".notdef"]))), ["forbidden-glyph"]);
    let found = at(json!(["A"]));
    assert_eq!(codes(&found), ["shaping-test-file"], "{found:?}");
    assert!(found[0].1.contains("no glyph names"), "{}", found[0].1);
    let _ = std::fs::remove_dir_all(dir);
}
