//! The contour direction of an opened TrueType font (FIX.32): the document has its contours the way
//! sources are drawn, and every export gives them the direction the format needs.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path as FsPath, PathBuf};

use glyphcraft_engine::Session;
use glyphcraft_engine::model::Shape;
use serde_json::{Value, json};
use skrifa::raw::TableProvider as _;
use skrifa::raw::types::Tag;
use skrifa::{FontRef, MetadataProvider as _};

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-tt-direction-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn square(x: i32, y: i32) -> Value {
    json!([{"x": x, "y": y}, {"x": x + 300, "y": y}, {"x": x + 300, "y": y + 300}, {"x": x, "y": y + 300}])
}

/// Builds the open font as `format`, its overlaps kept unless `merged`.
fn build(s: &mut Session, dir: &FsPath, name: &str, format: &str, merged: bool) -> (PathBuf, Vec<u8>) {
    let file = dir.join(name);
    run(s, "font.compile", json!({"formats": [format], "destination": file, "timestamp": 0, "outlines": {"removeOverlaps": merged}}));
    let bytes = std::fs::read(&file).unwrap();
    (file, bytes)
}

fn glyf(bytes: &[u8]) -> Vec<u8> {
    FontRef::new(bytes).unwrap().table_data(Tag::new(b"glyf")).unwrap().as_bytes().to_vec()
}

/// Twice the signed area of each contour of glyph `A`: positive when it runs counter-clockwise.
fn areas(bytes: &[u8]) -> Vec<f64> {
    #[derive(Default)]
    struct Pen(Vec<Vec<(f64, f64)>>);
    impl Pen {
        fn add(&mut self, x: f32, y: f32) {
            self.0.last_mut().unwrap().push((f64::from(x), f64::from(y)));
        }
    }
    impl skrifa::outline::OutlinePen for Pen {
        fn move_to(&mut self, x: f32, y: f32) {
            self.0.push(Vec::new());
            self.add(x, y);
        }
        fn line_to(&mut self, x: f32, y: f32) {
            self.add(x, y);
        }
        fn quad_to(&mut self, _: f32, _: f32, x: f32, y: f32) {
            self.add(x, y);
        }
        fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, x: f32, y: f32) {
            self.add(x, y);
        }
        fn close(&mut self) {}
    }
    let font = FontRef::new(bytes).unwrap();
    let glyph = font.outline_glyphs().get(font.charmap().map('A').unwrap()).unwrap();
    let mut pen = Pen::default();
    let size = skrifa::instance::Size::unscaled();
    glyph.draw(skrifa::outline::DrawSettings::unhinted(size, skrifa::instance::LocationRef::default()), &mut pen).unwrap();
    let area = |c: &Vec<(f64, f64)>| (0..c.len()).map(|i| (c[i], c[(i + 1) % c.len()])).map(|(p, q)| p.0 * q.1 - q.0 * p.1).sum();
    pen.0.iter().map(area).collect()
}

/// A font whose `A` is two overlapping squares, compiled with both kept.
fn overlapping(dir: &FsPath) -> (PathBuf, Vec<u8>) {
    let mut s = Session::with_document();
    for at in [0, 200] {
        run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": square(at, at)}));
    }
    let made = build(&mut s, dir, "first.ttf", "ttf", false);
    assert!(areas(&made.1).iter().all(|a| *a < 0.0), "a TrueType font has its outer contours clockwise");
    made
}

fn opened(path: &FsPath) -> Session {
    let mut s = Session::new();
    run(&mut s, "file.open", json!({"path": path}));
    s
}

#[test]
fn an_opened_truetype_font_exports_with_its_own_direction() {
    let dir = temp("export");
    let (ttf, first) = overlapping(&dir);
    let mut s = opened(&ttf);
    let (_, again) = build(&mut s, &dir, "again.ttf", "ttf", false);
    assert_eq!(glyf(&again), glyf(&first), "the points stay as they were, the start points too");
    for (name, format, merged, clockwise) in [
        ("merged.ttf", "ttf", true, true),
        ("variable.ttf", "variable", false, true),
        ("kept.otf", "otf", false, false),
        ("merged.otf", "otf", true, false),
        ("cff2.otf", "otf-cff2", false, false),
    ] {
        let (_, bytes) = build(&mut s, &dir, name, format, merged);
        let areas = areas(&bytes);
        assert_eq!(areas.len(), if merged { 1 } else { 2 }, "{name}");
        assert!(areas.iter().all(|a| (*a < 0.0) == clockwise), "{name}: {areas:?}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A contour drawn or pasted into an opened font is drawn as in any source, so it needs the same
/// treatment as the contours that came with the font.
#[test]
fn a_contour_added_to_an_opened_truetype_font_runs_with_the_others() {
    let dir = temp("mixed");
    let (ttf, _) = overlapping(&dir);
    let mut s = opened(&ttf);
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": square(600, 0)}));
    for (name, format, clockwise) in [("mixed.ttf", "ttf", true), ("mixed.otf", "otf", false)] {
        let (_, bytes) = build(&mut s, &dir, name, format, false);
        let areas = areas(&bytes);
        assert!(areas.len() == 3 && areas.iter().all(|a| (*a < 0.0) == clockwise), "{name}: {areas:?}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_source_saved_from_an_opened_truetype_font_exports_the_same() {
    let dir = temp("saved");
    let (ttf, first) = overlapping(&dir);
    for file in ["Saved.glyphcraft", "Saved.glyphs", "Saved.ufo"] {
        let mut s = opened(&ttf);
        run(&mut s, "file.saveAs", json!({"path": dir.join(file)}));
        let mut s = opened(&dir.join(file));
        let layer = &s.font().unwrap().glyph("A").unwrap().layers[0];
        let Shape::Path(p) = &layer.shapes[0] else { panic!("{file}: a path") };
        assert_eq!(p.nodes.iter().map(|n| (n.x, n.y)).collect::<Vec<_>>(), [(0.0, 0.0), (300.0, 0.0), (300.0, 300.0), (0.0, 300.0)], "{file}");
        let (_, bytes) = build(&mut s, &dir, "saved.ttf", "ttf", false);
        assert_eq!(areas(&bytes), areas(&first), "{file}");
    }
    let made = dir.join("Converted.ufo");
    run(&mut Session::new(), "font.convert", json!({"input": ttf, "to": "ufo", "output": made}));
    let (_, bytes) = build(&mut opened(&made), &dir, "converted.ttf", "ttf", false);
    assert_eq!(areas(&bytes), areas(&first));
    std::fs::remove_dir_all(&dir).unwrap();
}
