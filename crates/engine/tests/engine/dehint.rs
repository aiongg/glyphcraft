//! Remove Hinting on compiled fonts: the TrueType font programs go, the options that keep
//! font-wide data, CFF stems removed from the glyphs, where the result goes, and refused
//! parameters that write nothing.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::PerAxis;
use std::path::{Path, PathBuf};

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn temp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-engine-dehint-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A session whose `l` is a stem 80 units wide from 0 to 700.
fn session() -> Session {
    let mut s = Session::with_document();
    let nodes = json!([{"x": 100, "y": 0}, {"x": 180, "y": 0}, {"x": 180, "y": 700}, {"x": 100, "y": 700}]);
    run(&mut s, "path.addPath", json!({"glyph": "l", "nodes": nodes}));
    s
}

/// `Hinted.ttf` in `dir`: the static export with an `fpgm` (one empty function) and a `prep`.
fn hinted_ttf(s: &mut Session, dir: &Path) -> PathBuf {
    let plain = dir.join("Plain.ttf");
    run(s, "file.exportStatic", json!({"destination": plain, "timestamp": 0}));
    let fpgm = dir.join("fpgm.bin");
    std::fs::write(&fpgm, [0xB0, 0, 0x2C, 0x2D]).unwrap();
    let prep = dir.join("prep.bin");
    std::fs::write(&prep, [0xB0, 1]).unwrap();
    let ttf = dir.join("Hinted.ttf");
    let tables = json!([{"tag": "fpgm", "file": fpgm}, {"tag": "prep", "file": prep}]);
    run(s, "tables.add", json!({"font": plain, "tables": tables, "output": ttf}));
    ttf
}

fn tags(s: &mut Session, path: &Path) -> Vec<String> {
    let list = run(s, "tables.list", json!({"font": path}));
    list["faces"][0]["tables"].as_array().unwrap().iter().map(|t| t["tag"].as_str().unwrap().to_string()).collect()
}

#[test]
fn remove_hinting_drops_the_font_programs_unless_asked_to_keep_them() {
    let dir = temp("ttf");
    let mut s = session();
    let ttf = hinted_ttf(&mut s, &dir);
    let before = std::fs::read(&ttf).unwrap();
    let docs = s.documents().len();

    let r = run(&mut s, "hints.remove", json!({"input": ttf}));
    let output = dir.join("Hinted.dehinted.ttf");
    assert_eq!(r["output"], json!(output.display().to_string()), "the default output beside the input");
    assert_eq!(r["tablesRemoved"], json!(["fpgm", "prep"]));
    let left = tags(&mut s, &output);
    assert!(!left.iter().any(|t| t == "fpgm" || t == "prep") && left.iter().any(|t| t == "glyf"), "{left:?}");
    assert_eq!(std::fs::read(&ttf).unwrap(), before, "the input is never changed without inPlace");
    assert_eq!(s.documents().len(), docs, "no document is opened");

    let kept = dir.join("Kept.ttf");
    let r = run(&mut s, "hints.remove", json!({"input": ttf, "keepFontHints": true, "output": kept}));
    assert_eq!(r["tablesRemoved"], json!([]), "{r}");
    assert!(tags(&mut s, &kept).iter().any(|t| t == "fpgm"));

    let only_prep = dir.join("OnlyPrep.ttf");
    let r = run(&mut s, "hints.remove", json!({"input": ttf, "hintingTables": ["prep"], "output": only_prep}));
    assert_eq!(r["tablesRemoved"], json!(["prep"]), "{r}");

    let partial = dir.join("Partial.ttf");
    let r = run(&mut s, "hints.remove", json!({"input": ttf, "glyphs": ["l"], "output": partial}));
    assert_eq!(r["tablesRemoved"], json!([]), "a glyph selection keeps font-wide data: {r}");
    let r = run(&mut s, "hints.remove", json!({"input": ttf, "excludeGlyphs": ["l"], "output": partial}));
    assert_eq!(r["tablesRemoved"], json!([]), "{r}");

    let r = run(&mut s, "hints.remove", json!({"input": ttf, "inPlace": true}));
    assert_eq!(r["output"], json!(ttf.display().to_string()), "{r}");
    assert!(!tags(&mut s, &ttf).iter().any(|t| t == "fpgm"), "inPlace replaces the input");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn remove_hinting_clears_cff_stems() {
    let dir = temp("otf");
    let mut s = session();
    let otf = dir.join("Hinted.otf");
    run(&mut s, "file.exportStatic", json!({"destination": otf, "outlines": "cff", "autohint": true, "timestamp": 0}));
    let hinted = std::fs::read(&otf).unwrap();
    let r = run(&mut s, "hints.remove", json!({"input": otf}));
    let output = dir.join("Hinted.dehinted.otf");
    assert!(r["glyphsChanged"].as_u64() > Some(0), "the stems of l are removed: {r}");
    assert_ne!(std::fs::read(&output).unwrap(), hinted, "{r}");
    let again = run(&mut s, "hints.remove", json!({"input": output, "output": dir.join("Again.otf")}));
    assert_eq!(again["glyphsChanged"], 0, "nothing left to remove: {again}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn refused_parameters_write_nothing() {
    let dir = temp("refused");
    let mut s = session();
    let ttf = hinted_ttf(&mut s, &dir);
    let out = dir.join("Out.ttf");
    for p in [
        json!({"input": ttf, "gasp": "sometimes", "output": out}),
        json!({"input": ttf, "glyphs": ["nosuch"], "output": out}),
        json!({"input": ttf, "output": out, "inPlace": true}),
        json!({"input": dir.join("missing.ttf"), "output": out}),
    ] {
        assert!(s.execute("hints.remove", &p).is_err(), "{p}");
        assert!(!out.exists(), "{p}: nothing is written");
    }
    std::fs::write(&out, b"taken").unwrap();
    assert!(s.execute("hints.remove", &json!({"input": ttf, "output": out, "noClobber": true})).is_err());
    assert_eq!(std::fs::read(&out).unwrap(), b"taken", "noClobber leaves an existing output");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A command that reads one font of a collection and writes one font does not replace the collection with it.
#[test]
fn in_place_on_a_collection_is_refused() {
    let dir = temp("collection");
    let mut s = session();
    let ttf = hinted_ttf(&mut s, &dir);
    let ttc = dir.join("Two.ttc");
    run(&mut s, "collection.pack", json!({"fonts": [ttf, ttf], "output": ttc}));
    let before = std::fs::read(&ttc).unwrap();
    for (id, p) in [
        ("hints.remove", json!({"input": ttc, "inPlace": true})),
        ("font.subset", json!({"font": ttc, "keep": {"text": "l"}, "inPlace": true})),
        ("font.freezeFeatures", json!({"font": ttc, "features": ["smcp"], "inPlace": true})),
        ("font.transform", json!({"font": ttc, "unitsPerEm": 2000, "inPlace": true})),
        ("font.instantiate", json!({"input": ttc, "inPlace": true})),
        ("outlines.componentize", json!({"font": ttc, "detect": true, "inPlace": true})),
    ] {
        let e = s.execute(id, &p).unwrap_err().to_string();
        assert!(e.contains("is a collection"), "{id}: {e}");
        assert_eq!(std::fs::read(&ttc).unwrap(), before, "{id} changed the collection");
    }
    let one = dir.join("One.ttf");
    run(&mut s, "hints.remove", json!({"input": ttc, "face": 1, "output": one}));
    assert!(!tags(&mut s, &one).iter().any(|t| t == "fpgm"), "another output takes the one font");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A locked glyph is left as it is and listed, whether `glyphs` names it or `excludeGlyphs` leaves it in.
#[test]
fn removing_hints_from_a_source_leaves_the_locked_glyphs_alone() {
    let dir = temp("locked");
    let mut s = session();
    let nodes = json!([{"x": 100, "y": 0}, {"x": 180, "y": 0}, {"x": 180, "y": 700}, {"x": 100, "y": 700}]);
    for glyph in ["i", "j"] {
        run(&mut s, "path.addPath", json!({"glyph": glyph, "nodes": nodes}));
    }
    run(&mut s, "hint.ps.autohintGlyph", json!({"glyphs": ["l", "i", "j"]}));
    run(&mut s, "glyph.toggleLocked", json!({"glyph": "i", "locked": true}));
    let source = dir.join("Locked.glyphcraft");
    run(&mut s, "file.saveAs", json!({"path": source}));

    let out = dir.join("Out.glyphcraft");
    let r = run(&mut s, "hints.remove", json!({"input": source, "excludeGlyphs": ["j"], "output": out}));
    assert_eq!((&r["glyphsChanged"], &r["locked"]), (&json!(1), &json!(["i"])), "only l loses its stems: {r}");
    let r = run(&mut s, "hints.remove", json!({"input": source, "glyphs": ["i", "j"], "output": dir.join("Named.glyphcraft")}));
    assert_eq!((&r["glyphsChanged"], &r["locked"]), (&json!(1), &json!(["i"])), "only j loses its stems: {r}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The instructions of every hint master go: the italic's own, and the roman's, which the italic
/// would fall back to. A glyph without an italic layer is no obstacle.
#[test]
fn removing_the_hints_of_a_source_clears_the_hint_master_of_each_discrete_value() {
    use std::sync::Arc;

    use glyphcraft_engine::model::Axis;
    use glyphcraft_hinting::{Direction, NodeRef, TtInstruction, TtKind, TtPoint, ZoneRef, set_tt_instructions, tt_instructions};

    let dir = temp("italic");
    let mut s = session();
    let nodes = json!([{"x": 100, "y": 0}, {"x": 180, "y": 0}, {"x": 180, "y": 700}, {"x": 100, "y": 700}]);
    run(&mut s, "path.addPath", json!({"glyph": "i", "nodes": nodes}));
    s.edit("italic", |font| {
        font.axes = vec![Axis { name: "Italic".into(), tag: "ital".into(), values: vec![0.0, 1.0], ..Default::default() }].into();
        let masters = Arc::make_mut(&mut font.masters);
        masters[0].location = PerAxis::as_read(vec![0.0]);
        let mut italic = masters[0].clone();
        (italic.id, italic.name, italic.location) = ("m02".into(), "Italic".into(), PerAxis::as_read(vec![1.0]));
        masters.push(italic);
        let snap = |node| TtInstruction::new(TtKind::Snap { zone: ZoneRef::Auto }, Direction::Vertical, TtPoint::Node(NodeRef::new(0, node)));
        set_tt_instructions(font.glyph_mut("i")?.layer_mut("m01").unwrap(), &[snap(0)]).unwrap();
        let mut l = font.glyph_mut("l")?;
        set_tt_instructions(l.layer_mut("m01").unwrap(), &[snap(0)]).unwrap();
        let mut layer = l.layer("m01").unwrap().clone();
        (layer.id, layer.master) = ("m02".into(), "m02".into());
        set_tt_instructions(&mut layer, &[snap(0), snap(2)]).unwrap();
        l.layers.push(layer);
        Ok(())
    })
    .unwrap();
    let source = dir.join("Italic.glyphcraft");
    run(&mut s, "file.saveAs", json!({"path": source}));

    let out = dir.join("Out.glyphcraft");
    let r = run(&mut s, "hints.remove", json!({"input": source, "output": out}));
    assert_eq!((&r["instructionsRemoved"], &r["glyphsChanged"]), (&json!(4), &json!(2)), "{r}");
    let (font, _) = glyphcraft_engine::io::open(&out, None).unwrap();
    for (glyph, master) in [("l", "m01"), ("l", "m02"), ("i", "m01")] {
        assert!(tt_instructions(font.glyph(glyph).unwrap().layer(master).unwrap()).unwrap().is_empty(), "{glyph} {master}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
