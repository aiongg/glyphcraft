//! Contextual kerning (6.2.10): the command with Undo, and what the text line and the exported fonts kern.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_compile::var::{VariableOptions, compile_variable};
use glyphcraft_compile::{Flavour, Options, compile};
use glyphcraft_engine::Session;
use glyphcraft_engine::model::Target;
use glyphcraft_model::{Axis, Layer, Master, PerAxis};
use glyphcraft_shaping::{Direction, ShapeRequest, ShapingFont, Tag, shape};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// A light and a bold master; the right group O (O D), the left group V (V W); the pairs @O @V and, as an exception, D V.
fn font() -> Session {
    let mut s = Session::with_document();
    s.edit("masters", |font| {
        font.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
        let masters = Arc::make_mut(&mut font.masters);
        masters[0].location = PerAxis::as_read(vec![100.0]);
        let light = masters[0].id.clone();
        masters.push(Master { id: "bold".into(), name: "Bold".into(), location: PerAxis::as_read(vec![900.0]), ..masters[0].clone() });
        for at in 0..font.glyphs.len() {
            let mut glyph = font.glyphs.get_mut_at(at).unwrap();
            let layer = glyph.layer_mut(&light).unwrap().clone();
            glyph.layers.push(Layer { id: "bold".into(), master: "bold".into(), ..layer });
        }
        Ok(())
    })
    .unwrap();
    run(&mut s, "kerning.setRightGroup", json!({"glyphs": ["O", "D"], "group": "O"}));
    run(&mut s, "kerning.setLeftGroup", json!({"glyphs": ["V", "W"], "group": "V"}));
    for (master, left, right, value) in [("m01", "@O", "@V", -50), ("bold", "@O", "@V", -60), ("m01", "D", "V", -32), ("bold", "D", "V", -30)] {
        run(&mut s, "kerning.setPair", json!({"left": left, "right": right, "value": value, "master": master}));
    }
    s
}

#[test]
fn a_context_is_set_shortened_and_deleted_and_undo_brings_it_back() {
    let mut s = font();
    run(&mut s, "kerning.setContext", json!({"first": "@O", "second": "@V", "after": ["T", "C"], "value": -10}));
    let made = run(&mut s, "kerning.contexts", json!({}));
    assert_eq!(
        made["contexts"],
        json!([{"context": "@MMK_L_O @MMK_R_V | T C", "first": "@O", "second": "@V", "before": [], "after": ["T", "C"], "value": -10.0}])
    );
    run(&mut s, "editView.setText", json!({"glyphs": ["O", "V", "T", "C"]}));
    let kern = |s: &mut Session| {
        let text = s.query("editView.getText", &json!({"layout": true})).unwrap();
        let v = &text["layout"]["placed"][1];
        (v["kern"].as_f64().unwrap(), v["contextual"].as_bool().unwrap())
    };
    assert_eq!(kern(&mut s), (-10.0, true));
    run(&mut s, "kerning.setContext", json!({"first": "@O", "second": "@V", "after": ["T"], "from": {"after": ["T", "C"]}}));
    run(&mut s, "glyph.rename", json!({"glyph": "T", "newName": "T.alt"}));
    assert_eq!(run(&mut s, "kerning.contexts", json!({}))["contexts"][0]["after"], json!(["T.alt"]));
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "kerning.setContext", json!({"first": "@O", "second": "@V", "after": ["T"], "value": null}));
    assert_eq!(kern(&mut s), (-50.0, false));
    for _ in 0..2 {
        run(&mut s, "edit.undo", json!({}));
    }
    assert_eq!(run(&mut s, "kerning.contexts", json!({}))["contexts"], made["contexts"]);
}

/// The advance of the glyph at `at` in `text` less the one it has alone.
fn kern_of(font: &ShapingFont, text: &str, at: usize) -> i32 {
    let advance = |text: &str, at: usize| {
        let request = ShapeRequest { script: Some(Tag::new(b"Latn")), direction: Direction::LeftToRight, ..ShapeRequest::new(text) };
        shape(font, &request).unwrap()[at].x_advance
    };
    advance(text, at) - advance(&text[at..=at], 0)
}

#[test]
fn exported_fonts_kern_a_context_instead_of_the_pair() {
    let mut s = font();
    for (master, value) in [("m01", -10), ("bold", -20)] {
        run(&mut s, "kerning.setContext", json!({"first": "@O", "second": "@V", "after": ["T"], "value": value, "master": master}));
    }
    // Longer, so it goes first; the bold has only the shorter one.
    run(&mut s, "kerning.setContext", json!({"first": "@O", "second": "@V", "before": ["C"], "after": ["T"], "value": 5}));
    let font = Arc::clone(&s.doc().unwrap().font);

    let made = compile(&font, &Target::Master("m01".into()), Flavour::TrueType, &Options::default()).unwrap();
    assert!(!made.warnings.iter().any(|w| w.contains("kerning")), "{:?}", made.warnings);
    let light = ShapingFont::new(Arc::from(made.bytes.as_slice()), &[]).unwrap();
    let var = compile_variable(&font, None, &Options::default(), &VariableOptions::default()).unwrap();
    let var = ShapingFont::new(Arc::from(var.compiled.bytes.as_slice()), &[]).unwrap();
    let [thin, bold] = [100.0, 900.0].map(|wght| var.at_location(&[(Tag::new(b"wght"), wght)]));
    for (text, at, in_light, in_bold) in [
        ("OV", 0, -50, -60),
        ("DV", 0, -32, -30),
        ("OVC", 0, -50, -60),
        ("OVT", 0, -10, -20),
        ("DVT", 0, -10, -20),
        ("DWT", 0, -10, -20),
        ("CDVT", 1, 5, -20),
    ] {
        assert_eq!([&light, &thin, &bold].map(|f| kern_of(f, text, at)), [in_light, in_light, in_bold], "{text}");
    }
}

/// The place of the middle master, 0.3, is no whole number of the font's steps.
#[test]
fn a_context_replaces_the_pair_at_a_master_in_the_middle_of_the_axis_too() {
    let mut s = font();
    s.edit("middle master", |font| {
        let light = font.masters[0].clone();
        let id = light.id.clone();
        Arc::make_mut(&mut font.masters).push(Master { id: "mid".into(), name: "Middle".into(), location: PerAxis::as_read(vec![340.0]), ..light });
        for at in 0..font.glyphs.len() {
            let mut glyph = font.glyphs.get_mut_at(at).unwrap();
            let layer = glyph.layer_mut(&id).unwrap().clone();
            glyph.layers.push(Layer { id: "mid".into(), master: "mid".into(), ..layer });
        }
        Ok(())
    })
    .unwrap();
    run(&mut s, "kerning.setPair", json!({"left": "D", "right": "V", "value": -95, "master": "mid"}));
    for (master, value) in [("m01", -10), ("mid", 25), ("bold", -20)] {
        run(&mut s, "kerning.setContext", json!({"first": "D", "second": "V", "after": ["T"], "value": value, "master": master}));
    }
    let font = Arc::clone(&s.doc().unwrap().font);
    let var = compile_variable(&font, None, &Options::default(), &VariableOptions::default()).unwrap();
    let var = ShapingFont::new(Arc::from(var.compiled.bytes.as_slice()), &[]).unwrap();
    let middle = var.at_location(&[(Tag::new(b"wght"), 340.0)]);
    assert_eq!([kern_of(&middle, "DV", 0), kern_of(&middle, "DVT", 0)], [-95, 25]);
}
