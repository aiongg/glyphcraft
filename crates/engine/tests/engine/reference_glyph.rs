//! `font.referenceGlyph`: a reference font's glyph, scaled to the edited font.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path as FsPath, PathBuf};

use glyphcraft_engine::Session;
use glyphcraft_engine::file_access::{AutomationRoots, confine};
use glyphcraft_engine::model::{Path, Shape};
use glyphcraft_geom::{BezPath, Shape as _};
use serde_json::{Value, json};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-reference-glyph-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A reference font at 2048 units per em, its glyphs squares of different sizes: A (500), B (100), B.loclDEU (200)
/// and `mark`, which has no code point (300). `a` is `size_a` wide and high.
fn write_reference(path: &FsPath, size_a: f64) {
    let mut s = Session::with_document();
    s.execute("glyph.newGlyph", &json!({"name": "B.loclDEU"})).unwrap();
    s.execute("glyph.newGlyph", &json!({"name": "mark"})).unwrap();
    s.edit("setup", |font| {
        font.units_per_em = 2048;
        for (name, size) in [("A", 500.0), ("B", 100.0), ("B.loclDEU", 200.0), ("mark", 300.0), ("a", size_a)] {
            let mut glyph = font.glyph_mut(name)?;
            let layer = glyph.layer_mut("m01").unwrap();
            layer.width = size * 2.0;
            layer.shapes = vec![Shape::Path(Path::rect(0.0, 0.0, size, size))];
        }
        Ok(())
    })
    .unwrap();
    s.execute("file.saveAs", &json!({"path": path})).unwrap();
}

/// An edited font at 1000 units per em, with `mark` and `only.here`, both without code points.
fn edited() -> Session {
    let mut s = Session::with_document();
    s.execute("glyph.newGlyph", &json!({"name": "mark"})).unwrap();
    s.execute("glyph.newGlyph", &json!({"name": "only.here"})).unwrap();
    s.edit("setup", |font| {
        font.units_per_em = 1000;
        Ok(())
    })
    .unwrap();
    s
}

fn query(s: &mut Session, p: Value) -> Value {
    s.execute("font.referenceGlyph", &p).unwrap_or_else(|e| panic!("{p}: {e}"))
}

/// The found glyph's name, and the width of its outline's box.
fn found(v: &Value) -> (String, f64) {
    let outline = BezPath::from_svg(v["outline"].as_str().unwrap()).unwrap();
    (v["found"].as_str().unwrap().to_string(), outline.bounding_box().width())
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.01
}

#[test]
fn the_glyph_is_found_by_code_point_character_name_and_language_and_scaled() {
    let dir = scratch("find");
    let path = dir.join("reference.glyphs");
    write_reference(&path, 400.0);
    let mut s = edited();
    let revision = s.doc().unwrap().revision;
    let k = 1000.0 / 2048.0;

    let v = query(&mut s, json!({"path": path, "glyph": "A"}));
    let (name, w) = found(&v);
    assert!(name == "A" && close(w, 500.0 * k), "{v}");
    assert!(close(v["width"].as_f64().unwrap(), 1000.0 * k), "{v}");
    assert_eq!(v["unitsPerEm"], 2048);

    let (name, w) = found(&query(&mut s, json!({"path": path, "glyph": "A", "character": "Bx"})));
    assert!(name == "B" && close(w, 100.0 * k), "the character's first character: {name} {w}");

    let (name, w) = found(&query(&mut s, json!({"path": path, "glyph": "B", "language": "deu"})));
    assert!(name == "B.loclDEU" && close(w, 200.0 * k), "{name} {w}");
    let (name, _) = found(&query(&mut s, json!({"path": path, "glyph": "A", "language": "DEU"})));
    assert_eq!(name, "A", "no localised form: the glyph itself");

    let (name, w) = found(&query(&mut s, json!({"path": path, "glyph": "mark"})));
    assert!(name == "mark" && close(w, 300.0 * k), "by name without a code point: {name} {w}");

    for p in [json!({"path": path, "glyph": "only.here"}), json!({"path": path, "glyph": "A", "character": "\u{4e00}"})] {
        let v = query(&mut s, p);
        assert!(v["found"].is_null() && v["width"].is_null() && v["outline"] == "", "{v}");
    }
    assert_eq!(s.doc().unwrap().revision, revision, "a query changes nothing");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_changed_file_is_read_again() {
    let dir = scratch("reread");
    let path = dir.join("reference.glyphs");
    write_reference(&path, 400.0);
    let mut s = edited();
    let (_, w) = found(&query(&mut s, json!({"path": path, "glyph": "a"})));
    assert!(close(w, 400.0 * 1000.0 / 2048.0), "{w}");
    // More digits, so the file's size differs even where its time does not.
    write_reference(&path, 1234.5);
    let (_, w) = found(&query(&mut s, json!({"path": path, "glyph": "a"})));
    assert!(close(w, 1234.5 * 1000.0 / 2048.0), "{w}");
    std::fs::remove_file(&path).unwrap();
    assert!(s.execute("font.referenceGlyph", &json!({"path": path, "glyph": "a"})).is_err(), "a removed file is not served from memory");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A designspace names its outlines' files: a change in a UFO alone counts too.
#[test]
fn a_changed_ufo_of_a_designspace_is_read_again() {
    let dir = scratch("designspace");
    let path = dir.join("reference.designspace");
    write_reference(&path, 400.0);
    let mut s = edited();
    let (_, w) = found(&query(&mut s, json!({"path": path, "glyph": "a"})));
    assert!(close(w, 400.0 * 1000.0 / 2048.0), "{w}");
    let ufo = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).find(|p| p.extension().is_some_and(|e| e == "ufo")).unwrap();
    let glif = ufo.join("glyphs/a.glif");
    let text = std::fs::read_to_string(&glif).unwrap();
    let wider = text.replace("x=\"400\"", "x=\"1234\"");
    assert_ne!(wider, text);
    std::fs::write(&glif, wider).unwrap();
    let (_, w) = found(&query(&mut s, json!({"path": path, "glyph": "a"})));
    assert!(close(w, 1234.0 * 1000.0 / 2048.0), "{w}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn bad_parameters_and_paths_outside_the_roots_are_refused() {
    let dir = scratch("refused");
    for d in ["in", "outside"] {
        std::fs::create_dir_all(dir.join(d)).unwrap();
        write_reference(&dir.join(d).join("reference.glyphs"), 400.0);
    }
    let inside = dir.join("in/reference.glyphs");
    let outside = dir.join("outside/reference.glyphs");
    let mut s = edited();
    for p in [
        json!({"glyph": "A"}),
        json!({"path": inside}),
        json!({"path": "", "glyph": "A"}),
        json!({"path": inside, "glyph": "nope"}),
        json!({"path": inside, "glyph": "A", "language": "x".repeat(65)}),
        json!({"path": inside, "glyph": "A", "character": "\n"}),
        json!({"path": dir.join("in/absent.glyphs"), "glyph": "A"}),
    ] {
        assert!(s.execute("font.referenceGlyph", &p).is_err(), "{p}");
    }
    // Kept from an unconfined call, and still refused under roots.
    query(&mut s, json!({"path": outside, "glyph": "A"}));
    let roots = AutomationRoots::new(Some(&dir.join("in")), None).unwrap().unwrap();
    confine(Some(&roots), || {
        let e = s.execute("font.referenceGlyph", &json!({"path": outside, "glyph": "A"})).unwrap_err().to_string();
        assert!(e.contains("outside the read root"), "{e}");
        assert_eq!(query(&mut s, json!({"path": inside, "glyph": "A"}))["found"], "A");
    });
    let _ = std::fs::remove_dir_all(&dir);
}
