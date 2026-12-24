//! The anchors a letter of parts has from its parts, in a UFO and a designspace as in the source they were made of.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyphcraft_compile::{Options, compile_ttf};
use glyphcraft_engine::Session;
use glyphcraft_model::{Anchor, Component, Font, Shape};
use glyphcraft_shaping::{Direction, ShapeRequest, ShapingFont, Tag, shape};
use serde_json::{Value, json};

const FILTERS: &str = "com.github.googlei18n.ufo2ft.filters";

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ufo-anchors-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A font with e, a dot below, an acute and ẹ made of e and the dot; ẹ has no anchor of its own.
fn dotted() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "glyph.addGlyphs", json!({"text": "dotbelowcomb acutecomb"}));
    s.edit("anchors", |font| {
        for (name, anchors) in [
            ("e", vec![("top", 250.0, 500.0), ("bottom", 250.0, 0.0)]),
            ("dotbelowcomb", vec![("_bottom", 50.0, 0.0), ("bottom", 50.0, -150.0)]),
            ("acutecomb", vec![("_top", 40.0, 480.0), ("top", 40.0, 700.0)]),
        ] {
            let mut g = font.glyph_mut(name)?;
            for l in g.layers.iter_mut() {
                l.anchors = anchors.iter().map(|(n, x, y)| Anchor::new(*n, *x, *y)).collect();
            }
        }
        Ok(())
    })
    .unwrap();
    run(&mut s, "glyph.addGlyphs", json!({"text": "\u{1EB9}"}));
    s
}

/// Where the acute stands beside its pen in ẹ with an acute, in the compiled font.
fn acute(font: &Font) -> (i32, i32) {
    let bytes = compile_ttf(font, &Options::default()).unwrap().bytes;
    let shaper = ShapingFont::new(Arc::from(bytes.as_slice()), &[]).unwrap();
    let text = "\u{1EB9}\u{301}";
    let mark = shaper.nominal(text.chars())[1].unwrap();
    let req = ShapeRequest { script: Some(Tag::new(b"Latn")), direction: Direction::LeftToRight, ..ShapeRequest::new(text) };
    let glyphs = shape(&shaper, &req).unwrap();
    glyphs.iter().find(|g| g.glyph == mark).map(|g| (g.x_offset, g.y_offset)).unwrap()
}

fn opened(path: &Path) -> Session {
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": path }));
    s
}

fn lists(s: &Session) -> Vec<bool> {
    s.font().unwrap().masters.iter().map(|m| m.user_data.get(FILTERS).is_some()).collect()
}

/// Saved as a UFO or a designspace and opened again, the font places the acute on ẹ as before, and so does the document
/// that was saved and what it is saved as after that.
#[test]
fn a_mark_on_a_letter_of_parts_sits_the_same_after_save_as_ufo() {
    let dir = temp("round-trip");
    let before = acute(dotted().font().unwrap());
    assert_eq!(before.1, 20, "the acute sits on ẹ: {before:?}");
    for file in ["Dotted.ufo", "Dotted.ufoz", "Dotted.designspace"] {
        let path = dir.join(file);
        let mut s = dotted();
        let saved = run(&mut s, "file.saveAs", json!({ "path": path }));
        assert_eq!(saved["losses"], json!([]), "{file}");
        assert_eq!(acute(s.font().unwrap()), before, "{file}: the open document");
        let mut back = opened(&path);
        assert_eq!((acute(back.font().unwrap()), lists(&back)), (before, vec![true]), "{file}");
        // Saved again it is the same; as a .glyphs file, which passes anchors on by itself, it needs no list.
        run(&mut s, "spacing.setWidth", json!({"glyphs": ["A"], "value": 611}));
        run(&mut s, "file.save", json!({}));
        assert_eq!(acute(opened(&path).font().unwrap()), before, "{file}: saved twice");
        let glyphs = dir.join(format!("{file}.glyphs"));
        run(&mut back, "file.saveAs", json!({ "path": glyphs }));
        let again = opened(&glyphs);
        assert_eq!((acute(again.font().unwrap()), lists(&again)), (before, vec![false]), "{file}: as .glyphs");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every UFO of a family has the filter, and so have the UFOs an export writes.
#[test]
fn every_ufo_that_is_written_passes_the_anchors_on() {
    let dir = temp("family");
    let mut s = dotted();
    s.edit("a second master", |font| {
        let mut bold = font.masters[0].clone();
        let first = bold.id.clone();
        (bold.id, bold.name) = ("m02".into(), "Bold".into());
        Arc::make_mut(&mut font.masters).push(bold);
        let names: Vec<String> = font.glyphs.iter().map(|g| g.name.clone()).collect();
        for name in names {
            let mut g = font.glyph_mut(&name)?;
            let Some(mut l) = g.layer(&first).cloned() else { continue };
            (l.id, l.master) = ("m02".into(), "m02".into());
            g.layers.push(l);
        }
        Ok(())
    })
    .unwrap();
    let before = acute(s.font().unwrap());
    let out = dir.join("out");
    let exported = run(&mut s, "file.exportUfo", json!({ "destination": out }));
    let ufos: Vec<PathBuf> =
        std::fs::read_dir(&out).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|x| x == "ufo")).collect();
    assert_eq!(ufos.len(), 2, "{exported}");
    for ufo in ufos {
        assert_eq!(acute(opened(&ufo).font().unwrap()), before, "{}", ufo.display());
    }
    assert_eq!(lists(&s), [false, false], "an export leaves the document alone");
    let path = dir.join("Family.designspace");
    run(&mut s, "file.saveAs", json!({ "path": path }));
    assert_eq!(lists(&opened(&path)), [true, true]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A save moves nothing in the open document, whatever the format needs of the font: a letter of parts stays where it is
/// although alignment would place it otherwise, also when the command that saves edited another letter before.
#[test]
fn a_save_moves_no_letter_of_parts() {
    let dir = temp("in-place");
    let by_hand = (777.0, vec![(12.0, 0.0), (33.0, -40.0)]);
    let place = |s: &mut Session| {
        s.edit("placed by hand", |font| {
            let mut g = font.glyph_mut("edotbelow")?;
            for l in g.layers.iter_mut() {
                l.width = 777.0;
                l.shapes = vec![Shape::Component(Component::new("e", 12.0, 0.0)), Shape::Component(Component::new("dotbelowcomb", 33.0, -40.0))];
            }
            Ok(())
        })
        .unwrap();
    };
    let places = |s: &Session| {
        let l = &s.font().unwrap().glyph("edotbelow").unwrap().layers[0];
        let at = |shape: &Shape| match shape {
            Shape::Component(c) => (c.affine().as_coeffs()[4], c.affine().as_coeffs()[5]),
            other => panic!("not a component: {other:?}"),
        };
        (l.width, l.shapes.iter().map(at).collect::<Vec<_>>())
    };
    // Into a UFO the filter is added, out of it it goes: both change every master.
    let mut s = dotted();
    place(&mut s);
    for file in ["Placed.ufo", "Placed.glyphs", "Placed.designspace", "Placed.glyphcraft"] {
        run(&mut s, "file.saveAs", json!({ "path": dir.join(file) }));
        assert_eq!(places(&s), by_hand, "{file}");
        assert!(!s.doc().unwrap().modified(), "{file}: the document is as its file");
    }

    let mut s = dotted();
    place(&mut s);
    let steps = json!([
        {"command": "spacing.setWidth", "params": {"glyphs": ["A"], "value": 611}},
        {"command": "file.saveAs", "params": {"path": dir.join("Batch.ufo")}},
    ]);
    run(&mut s, "command.batch", json!({ "steps": steps }));
    assert_eq!((places(&s), lists(&s)), (by_hand, vec![true]), "an edit and a save in one command");
    // An edit of its base still moves it.
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["e"], "value": 640}));
    assert_eq!(places(&s).0, 640.0);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A UFO that does not pass anchors on stays without the filter, saved and saved as.
#[test]
fn a_ufo_without_the_filter_stays_without_it() {
    let dir = temp("without");
    let first = dir.join("First.ufo");
    let mut s = dotted();
    run(&mut s, "file.saveAs", json!({ "path": first }));
    // As another program writes it: no filter list.
    s.edit("no filters", |font| {
        for m in Arc::make_mut(&mut font.masters) {
            m.user_data.0.retain(|k, _| k != FILTERS);
        }
        Ok(())
    })
    .unwrap();
    run(&mut s, "file.save", json!({}));
    let mut s = opened(&first);
    assert_eq!((acute(s.font().unwrap()), lists(&s)), ((0, 0), vec![false]), "the acute is loose");
    let lib = std::fs::read_to_string(first.join("lib.plist")).unwrap();
    for file in ["Second.ufo", "Second.designspace"] {
        let path = dir.join(file);
        run(&mut s, "file.saveAs", json!({ "path": path }));
        assert_eq!(lists(&opened(&path)), [false], "{file}");
    }
    assert!(!lib.contains(FILTERS), "{lib}");
    let _ = std::fs::remove_dir_all(&dir);
}
