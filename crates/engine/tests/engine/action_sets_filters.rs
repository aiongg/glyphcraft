//! Action sets and the Filter menu's pre-filter helpers: `script.runActionSet`,
//! `script.repeatLastAction`, `filter.nonLinearTransform`, `filter.glyphAsImage` and
//! `path.transformations.copyPreFilterParameter`: the result, one undo step, refused calls that
//! change nothing.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;
use std::sync::Arc;

use base64::Engine as _;
use glyphcraft_engine::Session;
use glyphcraft_engine::model::plist::Value as PValue;
use glyphcraft_engine::model::{Anchor, Param};
use glyphcraft_testkit::{rect, temp_dir};
use serde_json::{Value, json};
use skrifa::MetadataProvider;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn undo_labels(s: &Session) -> Vec<String> {
    s.doc().unwrap().history.undo.iter().map(|h| h.label.to_string()).collect()
}

/// A command that must fail and leave the font and the undo list as they were; returns the message.
fn refused(s: &mut Session, id: &str, p: Value) -> String {
    let before = s.doc().unwrap().font.clone();
    let steps = undo_labels(s);
    let e = s.execute(id, &p).expect_err(id).to_string();
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "{id} {p}: a refused command changed the font");
    assert_eq!(undo_labels(s), steps, "{id} {p}: a refused command left an undo step");
    e
}

fn width(s: &Session, glyph: &str) -> f64 {
    s.font().unwrap().glyph(glyph).unwrap().layers[0].width
}

// ── Action sets ─────────────────────────────────────────────────────────────────────────────────

/// Three steps: a new glyph named `name`, a rectangle in it and its width.
fn three_steps(name: &str) -> Value {
    json!([
        {"command": "glyph.newGlyph", "params": {"name": name}},
        {"command": "path.addPath", "params": {"glyph": name, "nodes": rect(50.0, 0.0, 450.0, 600.0)}},
        {"command": "spacing.setWidth", "params": {"glyphs": [name], "value": 520}},
    ])
}

#[test]
fn an_action_set_of_three_commands_is_one_undo_step() {
    let mut s = Session::with_document();
    let start = s.font().unwrap().clone();
    let out = run(&mut s, "script.runActionSet", json!({"set": three_steps("a.alt")}));
    assert_eq!(out["steps"], 3);
    assert_eq!(out["results"].as_array().unwrap().len(), 3);
    let font = s.font().unwrap();
    assert_eq!(font.glyph("a.alt").unwrap().layers[0].width, 520.0);
    assert_eq!(undo_labels(&s).len(), 1, "the whole set is one undo step: {:?}", undo_labels(&s));
    let after = s.doc().unwrap().font.clone();
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(s.font().unwrap(), &start, "one undo takes back the three commands");
    run(&mut s, "edit.redo", json!({}));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &after));
}

#[test]
fn a_dry_run_and_a_refused_action_set_change_nothing() {
    let mut s = Session::with_document();
    let start = s.font().unwrap().clone();
    let dry = run(&mut s, "script.runActionSet", json!({"set": three_steps("a.alt"), "dryRun": true}));
    assert_eq!(dry["steps"].as_array().unwrap().len(), 3, "a dry run returns the steps");
    assert_eq!(s.font().unwrap(), &start);
    assert!(undo_labels(&s).is_empty());
    assert!(s.execute("script.repeatLastAction", &json!({})).is_err(), "a dry run is not a run");

    // The third step fails (the glyph exists): the first two do not take effect either.
    let failing = json!([
        {"command": "glyph.newGlyph", "params": {"name": "b.alt"}},
        {"command": "path.addPath", "params": {"glyph": "b.alt", "nodes": rect(50.0, 0.0, 450.0, 600.0)}},
        {"command": "glyph.newGlyph", "params": {"name": "A"}},
    ]);
    let e = refused(&mut s, "script.runActionSet", json!({"set": failing}));
    assert!(e.contains("step 3"), "{e}");
    assert!(s.font().unwrap().glyph("b.alt").is_none());

    // An unknown command anywhere refuses the set before any step runs.
    let e = refused(&mut s, "script.runActionSet", json!({"set": [{"command": "glyph.newGlyph", "params": {"name": "c"}}, {"command": "no.such"}]}));
    assert!(e.contains("step 2") && e.contains("no.such"), "{e}");
    refused(&mut s, "script.runActionSet", json!({"set": "No such set"}));
    refused(&mut s, "script.runActionSet", json!({"set": 5}));
    refused(&mut s, "script.runActionSet", json!({}));
    assert!(s.execute("script.repeatLastAction", &json!({})).is_err(), "a refused set is not the last action");
}

#[test]
fn repeat_last_action_runs_the_set_again_and_a_repeat_that_fails_is_refused() {
    let mut s = Session::with_document();
    let set = json!([
        {"command": "spacing.setWidth", "params": {"glyphs": {"$arg": "glyphs"}, "value": 610}},
    ]);
    let width_of_b = width(&s, "B");
    assert_ne!(width_of_b, 610.0);
    run(&mut s, "script.runActionSet", json!({"set": set, "glyphs": ["A"]}));
    run(&mut s, "script.repeatLastAction", json!({"glyphs": ["B"]}));
    assert_eq!((width(&s, "A"), width(&s, "B")), (610.0, 610.0));
    assert_eq!(undo_labels(&s).len(), 2, "each repeat is one undo step");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(width(&s, "B"), width_of_b, "undo takes back the repeat only");
    assert_eq!(width(&s, "A"), 610.0);

    // The repeat of a set that cannot run a second time (the glyph exists now) is refused as a whole.
    let mut s = Session::with_document();
    run(&mut s, "script.runActionSet", json!({"set": three_steps("once")}));
    let e = refused(&mut s, "script.repeatLastAction", json!({}));
    assert!(e.contains("step 1"), "{e}");
    assert!(s.font().unwrap().glyph("once").is_some(), "the first run stays");
    assert_eq!(undo_labels(&s).len(), 1);
    // The refused repeat did not replace the last action: it fails the same way again.
    refused(&mut s, "script.repeatLastAction", json!({}));
}

// ── filter.nonLinearTransform ───────────────────────────────────────────────────────────────────

fn two_glyph_session() -> Session {
    let mut s = Session::with_document();
    for g in ["A", "B"] {
        run(&mut s, "path.addPath", json!({"glyph": g, "nodes": rect(100.0, 0.0, 500.0, 700.0)}));
    }
    s.edit("anchor", |font| {
        font.glyph_mut("A")?.layers[0].anchors.push(Anchor::new("top", 300.0, 700.0));
        Ok(())
    })
    .unwrap();
    s
}

#[test]
fn non_linear_transform_of_two_glyphs_is_one_undo_step() {
    let mut s = two_glyph_session();
    let before = s.doc().unwrap().font.clone();
    let steps_before = undo_labels(&s).len();
    let out = run(&mut s, "filter.nonLinearTransform", json!({"glyphs": ["A", "B"], "x": "x + 20", "y": "y"}));
    assert_eq!(out["glyphs"], json!(["A", "B"]));
    let font = s.font().unwrap();
    let x_min = |g: &str| match &font.glyph(g).unwrap().layers[0].shapes[0] {
        glyphcraft_engine::model::Shape::Path(p) => p.nodes.iter().map(|n| n.x).fold(f64::MAX, f64::min),
        other => panic!("{other:?}"),
    };
    assert_eq!((x_min("A"), x_min("B")), (120.0, 120.0));
    assert_eq!(font.glyph("A").unwrap().layers[0].anchors[0].x, 320.0, "the anchor moves too");
    assert_eq!(undo_labels(&s).len(), steps_before + 1, "{:?}", undo_labels(&s));
    run(&mut s, "edit.undo", json!({}));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "one undo restores both glyphs");
}

#[test]
fn non_linear_transform_refuses_missing_targets_and_skips_a_glyph_with_a_locked_path() {
    let mut s = two_glyph_session();
    refused(&mut s, "filter.nonLinearTransform", json!({"glyph": "nowhere", "x": "x + 1"}));
    refused(&mut s, "filter.nonLinearTransform", json!({"glyph": "A", "layer": "m99", "x": "x + 1"}));
    refused(&mut s, "filter.nonLinearTransform", json!({"glyph": "A"}));
    refused(&mut s, "filter.nonLinearTransform", json!({"glyph": "A", "x": "x +"}));
    refused(&mut s, "filter.nonLinearTransform", json!({"glyph": "A", "x": "zz"}));
    refused(&mut s, "filter.nonLinearTransform", json!({"glyph": "A", "x": "x", "tolerance": 0}));

    s.edit("lock", |font| {
        let mut g = font.glyph_mut("B")?;
        if let glyphcraft_engine::model::Shape::Path(p) = &mut g.layers[0].shapes[0] {
            p.info.locked = true;
        }
        Ok(())
    })
    .unwrap();
    let out = run(&mut s, "filter.nonLinearTransform", json!({"glyphs": ["A", "B"], "x": "x + 20"}));
    assert_eq!((&out["glyphs"], &out["skipped"][0]["glyph"]), (&json!(["A"]), &json!("B")), "{out}");
    match &s.font().unwrap().glyph("B").unwrap().layers[0].shapes[0] {
        glyphcraft_engine::model::Shape::Path(p) => {
            assert!(p.info.locked, "the path keeps its lock");
            assert_eq!(p.nodes.iter().map(|n| n.x).fold(f64::INFINITY, f64::min), 100.0);
        }
        other => panic!("{other:?}"),
    }
}

// ── filter.glyphAsImage ─────────────────────────────────────────────────────────────────────────

fn files_in(dir: &PathBuf) -> Vec<String> {
    let mut names: Vec<String> =
        std::fs::read_dir(dir).map(|d| d.map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    names.sort();
    names
}

#[test]
fn glyph_as_image_writes_what_export_artwork_writes_and_changes_no_font() {
    let dir = temp_dir("glyph-as-image");
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(60.0, 0.0, 560.0, 700.0)}));
    let before = s.doc().unwrap().font.clone();
    let steps_before = undo_labels(&s);
    let out = run(&mut s, "filter.glyphAsImage", json!({"glyphs": ["A", "space"], "format": "svg", "directory": dir.join("filter")}));
    run(&mut s, "glyph.exportArtwork", json!({"glyphs": ["A", "space"], "format": "svg", "directory": dir.join("export")}));
    assert_eq!(files_in(&dir.join("filter")), ["A.svg", "space.svg"], "{out}");
    for f in ["A.svg", "space.svg"] {
        assert_eq!(std::fs::read(dir.join("filter").join(f)).unwrap(), std::fs::read(dir.join("export").join(f)).unwrap(), "{f}");
    }
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "the pictures change no document");
    assert_eq!(undo_labels(&s), steps_before, "the pictures add no undo step");

    // Without a directory the picture comes back in the result.
    let out = run(&mut s, "filter.glyphAsImage", json!({"glyphs": ["A"], "format": "png"}));
    let data = base64::engine::general_purpose::STANDARD.decode(out["files"][0]["dataBase64"].as_str().unwrap()).unwrap();
    assert_eq!(&data[..8], b"\x89PNG\r\n\x1a\n");

    // A refused call writes nothing.
    let deeper = dir.join("none/deeper");
    for p in [
        json!({"glyphs": ["A"], "format": "gif", "directory": deeper}),
        json!({"glyphs": ["nowhere"], "format": "svg", "directory": deeper}),
        json!({"glyphs": ["A"], "directory": deeper}),
        json!({"glyphs": ["A"], "format": "svg", "layer": "m99", "directory": deeper}),
    ] {
        assert!(s.execute("filter.glyphAsImage", &p).is_err(), "{p}");
    }
    assert!(!dir.join("none").exists(), "a refused call leaves no folder behind");
    std::fs::remove_dir_all(&dir).unwrap();
}

// ── path.transformations.copyPreFilterParameter ────────────────────────────────────────────────

#[test]
fn the_copied_pre_filter_text_is_what_export_reads() {
    let settings = json!({"scale": {"x": 80}, "slant": 10, "translate": {"x": 30, "y": 0}, "origin": "baseline"});
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(100.0, 0.0, 500.0, 700.0)}));
    let copied = run(&mut s, "path.transformations.copyPreFilterParameter", settings.clone());
    assert_eq!(copied["parameter"], "PreFilter");
    let text = copied["text"].as_str().unwrap().to_string();
    assert!(text.starts_with("Transformations;") && text.ends_with(';'), "{text}");
    assert_eq!(
        run(&mut s, "path.transformations.copyFilterParameter", settings.clone())["text"],
        copied["text"],
        "the Filter and PreFilter texts agree"
    );

    // The text changes nothing by being copied.
    let before = s.doc().unwrap().font.clone();
    run(&mut s, "path.transformations.copyPreFilterParameter", settings.clone());
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before));

    // What the Transformations command makes of the copied text, on a copy. The dialog's own settings scale
    // about half the advance; a string scales about x = 0, as the export does (`filter.customParameter.transformations`).
    let mut direct = Session::with_document();
    run(&mut direct, "path.addPath", json!({"glyph": "A", "nodes": rect(100.0, 0.0, 500.0, 700.0)}));
    run(&mut direct, "path.transformations", json!({"glyphs": ["A"], "string": text}));
    let xs: Vec<f64> = match &direct.font().unwrap().glyph("A").unwrap().layers[0].shapes[0] {
        glyphcraft_engine::model::Shape::Path(p) => p.nodes.iter().map(|n| n.x).collect(),
        other => panic!("{other:?}"),
    };
    let (lo, hi) = (xs.iter().cloned().fold(f64::MAX, f64::min), xs.iter().cloned().fold(f64::MIN, f64::max));
    // Slanted by 10°, scaled to 80 %, then moved by 30.
    let right = (500.0 + 700.0 * 10f64.to_radians().tan()) * 0.8 + 30.0;
    assert!((lo - 110.0).abs() < 1e-6 && (hi - right).abs() < 1e-6, "{lo}..{hi}");

    // What the export reads from the PreFilter parameter holding the copied text.
    s.edit("parameter", |font| {
        Arc::make_mut(&mut font.info).params.0.push(Param::new("PreFilter", PValue::String(format!("{text}include:A").into())));
        Ok(())
    })
    .unwrap();
    let out = run(&mut s, "file.exportStatic", json!({"timestamp": 0}));
    assert_eq!(out["warnings"], json!([]), "{out}");
    let data = base64::engine::general_purpose::STANDARD.decode(out["fonts"][0]["files"][0]["dataBase64"].as_str().unwrap()).unwrap();
    let font = skrifa::FontRef::new(&data).unwrap();
    let glyph = font.outline_glyphs().get(font.charmap().map('A').unwrap()).unwrap();
    let mut pen = Bounds::default();
    let draw = skrifa::outline::DrawSettings::unhinted(skrifa::instance::Size::unscaled(), skrifa::instance::LocationRef::default());
    glyph.draw(draw, &mut pen).unwrap();
    assert!((f64::from(pen.lo) - lo).abs() <= 1.0 && (f64::from(pen.hi) - hi).abs() <= 1.0, "export {}..{} vs command {lo}..{hi}", pen.lo, pen.hi);
    assert!((pen.lo - 100.0).abs() > 5.0, "the PreFilter ran: {}", pen.lo);
}

#[derive(Default)]
struct Bounds {
    lo: f32,
    hi: f32,
    seen: bool,
}

impl Bounds {
    fn at(&mut self, x: f32) {
        if !self.seen || x < self.lo {
            self.lo = x;
        }
        if !self.seen || x > self.hi {
            self.hi = x;
        }
        self.seen = true;
    }
}

impl skrifa::outline::OutlinePen for Bounds {
    fn move_to(&mut self, x: f32, _: f32) {
        self.at(x);
    }
    fn line_to(&mut self, x: f32, _: f32) {
        self.at(x);
    }
    fn quad_to(&mut self, _: f32, _: f32, x: f32, _: f32) {
        self.at(x);
    }
    fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, x: f32, _: f32) {
        self.at(x);
    }
    fn close(&mut self) {}
}
