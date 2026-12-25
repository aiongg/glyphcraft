//! `autohint.ps.referenceFont`: sources hinted compatibly with a reference source.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::plist::openstep::parse_value;
use glyphcraft_engine::model::{AlignmentZone, Node, NodeKind, Param, Path, Shape, SourceFormat};
use serde_json::{Value, json};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-autohint-ref-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn rect(x: f64, w: f64, h: f64) -> Shape {
    let n = |x, y| Node::new(x, y, NodeKind::Line);
    Shape::Path(Path::new(true, vec![n(x, 0.0), n(x + w, 0.0), n(x + w, h), n(x, h)]))
}

/// A UFO at `path` whose `l` is a stem at `x` of width `w`; `i_shapes` are the contours of `I`.
fn write_source(path: &FsPath, x: f64, w: f64, i_shapes: Vec<Shape>, only_l: bool) {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        font.glyph_mut("l")?.layer_mut("m01").unwrap().shapes = vec![rect(x, w, 700.0)];
        font.glyph_mut("I")?.layer_mut("m01").unwrap().shapes = i_shapes;
        let master = &mut Arc::make_mut(&mut font.masters)[0];
        // The only zones: the new font's metrics give overshoot zones too, which would overlap these.
        master.metric_values.values_mut().for_each(|v| v.over = 0.0);
        master.zones = vec![AlignmentZone { pos: 0.0, size: -10.0 }, AlignmentZone { pos: 700.0, size: 10.0 }];
        for key in ["postscriptStemSnapH", "postscriptStemSnapV"] {
            master.params.0.push(Param::new(key, parse_value("(80)").unwrap()));
        }
        Ok(())
    })
    .unwrap();
    if only_l {
        s.execute("glyph.removeGlyph", &json!({"glyphs": ["I"], "confirm": false})).unwrap();
    }
    s.execute("file.saveAs", &json!({"path": path})).unwrap();
}

/// How many PostScript hints `glyph` has: an `l` gets its vertical stem and a ghost hint at each
/// zone its ends lie in.
fn stems_of(path: &FsPath, glyph: &str) -> Value {
    let mut s = Session::new();
    s.execute("file.open", &json!({"path": path, "keepGlyphNames": true})).unwrap();
    let layer = s.font().unwrap().glyph(glyph).unwrap().layer("m01").unwrap().clone();
    json!(layer.info.hints.len())
}

#[test]
fn fonts_are_hinted_with_the_reference_and_a_mismatched_glyph_is_reported() {
    let dir = scratch("together");
    let (reference, other) = (dir.join("Ref.ufo"), dir.join("Other.ufo"));
    write_source(&reference, 100.0, 80.0, vec![rect(100.0, 80.0, 700.0)], false);
    // `I` has two contours here and one in the reference.
    write_source(&other, 120.0, 90.0, vec![rect(100.0, 80.0, 700.0), rect(300.0, 80.0, 700.0)], false);
    let mut s = Session::new();
    let before = std::fs::read_dir(&other).unwrap().count();
    assert!(
        s.execute("autohint.ps.referenceFont", &json!({"reference": reference, "fonts": [reference]})).is_err(),
        "the reference is not also an input"
    );
    assert!(s.execute("autohint.ps.referenceFont", &json!({"reference": reference, "fonts": []})).is_err());
    assert!(s.execute("autohint.ps.referenceFont", &json!({"reference": reference, "fonts": [other], "outputs": []})).is_err());
    assert!(!dir.join("Ref.autohinted.ufo").exists(), "a refusal writes nothing");

    let r = s.execute("autohint.ps.referenceFont", &json!({"reference": reference, "fonts": [other], "glyphs": ["l", "I"]})).unwrap();
    assert_eq!(r["written"], true, "{r}");
    let files = r["files"].as_array().unwrap();
    assert_eq!(files[0]["role"], "reference");
    for f in files {
        assert_eq!(f["hinted"].as_array().unwrap().len(), 1, "only `l` is hinted: {r}");
        assert_eq!(f["hinted"][0]["glyph"], "l");
        assert_eq!(f["skipped"][0]["glyph"], "I", "{r}");
    }
    assert_eq!(stems_of(&dir.join("Ref.autohinted.ufo"), "l"), json!(3));
    assert_eq!(stems_of(&dir.join("Other.autohinted.ufo"), "l"), json!(3));
    assert_eq!(stems_of(&dir.join("Other.autohinted.ufo"), "I"), json!(0));
    assert_eq!(std::fs::read_dir(&other).unwrap().count(), before, "the input is untouched");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fonts_first_opened_from_truetype_are_hinted_by_their_ink() {
    // Native files that hold a TrueType font's outlines, clockwise around the ink.
    let dir = scratch("clockwise");
    let write = |name: &str, x: f64, w: f64| {
        let (ufo, native) = (dir.join(format!("{name}.ufo")), dir.join(format!("{name}.glyphcraft")));
        write_source(&ufo, x, w, Vec::new(), false);
        let mut s = Session::new();
        s.execute("file.open", &json!({"path": ufo, "keepGlyphNames": true})).unwrap();
        s.edit("clockwise", |font| {
            let mut g = font.glyph_mut("l")?;
            let Shape::Path(p) = &mut g.layer_mut("m01").unwrap().shapes[0] else { panic!() };
            p.nodes.reverse();
            drop(g);
            font.source.format = SourceFormat::Binary;
            Ok(())
        })
        .unwrap();
        s.execute("file.saveAs", &json!({"path": native})).unwrap();
        native
    };
    let (reference, other) = (write("Ref", 100.0, 80.0), write("Other", 120.0, 90.0));
    let mut s = Session::new();
    let r = s.execute("autohint.ps.referenceFont", &json!({"reference": reference, "fonts": [other], "glyphs": ["l"]})).unwrap();
    for f in r["files"].as_array().unwrap() {
        assert_eq!(f["hinted"][0]["vertical"], json!(1), "{r}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_font_with_fewer_glyphs_is_hinted_and_outputs_can_be_named() {
    let dir = scratch("sparse");
    let (reference, sparse) = (dir.join("Ref.ufo"), dir.join("Sparse.ufo"));
    write_source(&reference, 100.0, 80.0, vec![rect(100.0, 80.0, 700.0)], false);
    write_source(&sparse, 110.0, 80.0, Vec::new(), true);
    let mut s = Session::new();
    let (out, ref_out) = (dir.join("out").join("S.ufo"), dir.join("R.ufo"));
    let r = s
        .execute(
            "autohint.ps.referenceFont",
            &json!({"reference": reference, "fonts": [sparse], "outputs": [out], "referenceOutput": ref_out, "glyphs": ["l", "I"]}),
        )
        .unwrap();
    assert_eq!(r["files"][1]["output"], out.to_string_lossy().as_ref());
    assert_eq!(r["files"][1]["hinted"][0]["glyph"], "l", "{r}");
    assert_eq!(r["files"][0]["hinted"].as_array().unwrap().len(), 2, "the reference's own glyph is hinted too: {r}");
    assert_eq!(stems_of(&out, "l"), json!(3));
    assert_eq!(stems_of(&ref_out, "l"), json!(3));
    // Hinted glyphs are left alone without hintAll.
    let again = s.execute("autohint.ps.referenceFont", &json!({"reference": ref_out, "fonts": [out], "dryRun": true, "glyphs": ["l"]})).unwrap();
    assert_eq!(again["written"], false);
    assert_eq!(again["files"][0]["hinted"].as_array().unwrap().len(), 0, "{again}");
    assert_eq!(again["files"][0]["skipped"][0]["glyph"], "l");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_output_that_cannot_be_saved_refuses_the_run_before_the_reference_is_written() {
    let dir = scratch("preflight");
    let (reference, other) = (dir.join("Ref.ufo"), dir.join("Other.ufo"));
    write_source(&reference, 100.0, 80.0, vec![rect(100.0, 80.0, 700.0)], false);
    write_source(&other, 120.0, 90.0, vec![rect(100.0, 80.0, 700.0)], false);
    let written = dir.join("R.ufo");
    let mut s = Session::new();
    let mut refused = |extra: Value| {
        let mut p = json!({"reference": reference, "fonts": [other], "referenceOutput": written, "glyphs": ["l"]});
        p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        assert!(s.execute("autohint.ps.referenceFont", &p).is_err(), "{p}");
        assert!(!written.exists(), "nothing is written: {p}");
    };
    refused(json!({"outputs": [dir.join("Other.txt")]}));
    refused(json!({"outputs": [dir.join("Other.glyphs")], "writeLayer": "processed"}));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The second output passes the check and cannot be written: the first is taken back, and the folder made for it.
#[test]
fn a_font_that_cannot_be_written_takes_back_the_reference_written_before_it() {
    let dir = scratch("write-fails");
    let (reference, other, blocked) = (dir.join("Ref.ufo"), dir.join("Other.ufo"), dir.join("Blocked.ufo"));
    write_source(&reference, 100.0, 80.0, vec![rect(100.0, 80.0, 700.0)], false);
    write_source(&other, 120.0, 90.0, vec![rect(100.0, 80.0, 700.0)], false);
    std::fs::create_dir_all(&blocked).unwrap();
    std::fs::write(blocked.join("notes.txt"), b"no UFO").unwrap();
    let p =
        json!({"reference": reference, "fonts": [other], "referenceOutput": dir.join("new").join("R.ufo"), "outputs": [blocked], "glyphs": ["l"]});
    assert!(Session::new().execute("autohint.ps.referenceFont", &p).is_err());
    assert!(!dir.join("new").exists());
    assert_eq!(std::fs::read(blocked.join("notes.txt")).unwrap(), b"no UFO");
    let _ = std::fs::remove_dir_all(&dir);
}
