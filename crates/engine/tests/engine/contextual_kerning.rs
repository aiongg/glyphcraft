//! Contextual kerning (6.2.10): the command with Undo, and what the text line and the exported fonts kern.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_compile::var::{VariableOptions, compile_variable};
use glyphcraft_compile::{Flavour, Options, compile};
use glyphcraft_engine::Session;
use glyphcraft_engine::model::Target;
use glyphcraft_model::{Axis, AxisRule, Instance, Layer, Master, PerAxis};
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

fn set_contexts(s: &mut Session, contexts: &[(&str, &str, &str, &[&str], f64)]) {
    for (master, first, second, after, value) in contexts {
        run(s, "kerning.setContext", json!({"first": first, "second": second, "after": after, "value": value, "master": master}));
    }
}

fn variable(font: &glyphcraft_model::Font) -> ShapingFont {
    let made = compile_variable(font, None, &Options::default(), &VariableOptions::default()).unwrap();
    assert!(!made.compiled.warnings.iter().any(|w| w.contains("kerning")), "{:?}", made.compiled.warnings);
    ShapingFont::new(Arc::from(made.compiled.bytes.as_slice()), &[]).unwrap()
}

/// A master without a context counts with what its text line shows there: another context that fits beside the same
/// letters and holds the two glyphs, else their own ordinary kerning, and so does an instance.
#[test]
fn a_master_without_a_context_has_what_its_text_line_shows_there() {
    let mut s = font();
    set_contexts(
        &mut s,
        &[
            ("m01", "O", "V", &["T"], -10.0),
            ("m01", "@O", "@V", &["T"], 70.0),
            ("bold", "@O", "@V", &["T"], 100.0),
            ("m01", "@O", "@V", &["T", "C"], 6.0),
            ("bold", "D", "@V", &["T"], 40.0),
            ("m01", "@O", "@V", &["C"], -20.0),
        ],
    );
    s.edit("instance", |font| {
        let middle = Instance { name: "Middle".into(), location: PerAxis::as_read(vec![500.0]), exports: true, ..Instance::default() };
        font.instances = Arc::new(vec![middle]);
        Ok(())
    })
    .unwrap();
    let font = Arc::clone(&s.doc().unwrap().font);
    let var = variable(&font);
    let [thin, middle, bold] = [100.0, 500.0, 900.0].map(|wght| var.at_location(&[(Tag::new(b"wght"), wght)]));
    let made = compile(&font, &Target::Instance(0), Flavour::TrueType, &Options::default()).unwrap();
    let instance = ShapingFont::new(Arc::from(made.bytes.as_slice()), &[]).unwrap();
    let mut shown = |master: &str, text: &str| {
        run(&mut s, "editView.setText", json!({"chars": text}));
        let text = s.query("editView.getText", &json!({"layout": true, "master": master})).unwrap();
        text["layout"]["placed"][1]["kern"].as_f64().unwrap() as i32
    };
    for (text, in_light, in_bold) in [
        ("OVT", -10, 100),
        ("OWT", 70, 100),
        ("DVT", 70, 40),
        ("OVTC", 6, 100),
        ("DVTC", 6, 40),
        ("OVC", -20, -60),
        ("DVC", -20, -30),
        ("DWC", -20, -60),
    ] {
        assert_eq!([shown("m01", text), shown("bold", text)], [in_light, in_bold], "the text line of {text}");
        let kerned = [&thin, &middle, &bold, &instance].map(|f| kern_of(f, text, 0));
        assert_eq!(kerned, [in_light, (in_light + in_bold) / 2, in_bold, (in_light + in_bold) / 2], "{text}");
    }
}

/// O, T and D have alternate layers from the weight 500 up, which are glyphs of their own in the variable font. A context
/// that names their glyph counts for them too, on either side of the pair, beside it, and by its group.
#[test]
fn contexts_hold_where_a_variable_font_shows_alternate_layers() {
    let mut s = font();
    for (master, value) in [("m01", -10.0), ("bold", -20.0)] {
        set_contexts(
            &mut s,
            &[
                (master, "O", "V", &["T"], value),
                (master, "T", "V", &["A"], value * 2.0),
                (master, "@O", "@V", &["C", "T", "T"], value * 3.0),
                (master, "A", "T", &["O"], value * 4.0),
            ],
        );
    }
    s.edit("alternates", |font| {
        for name in ["O", "T", "D"] {
            let mut glyph = font.glyph_mut(name)?;
            for master in ["m01", "bold"] {
                let mut layer = glyph.layer(master).unwrap().clone();
                layer.id = format!("{name} {master} heavy");
                layer.width = 1234.0;
                layer.info.attrs.axis_rules = PerAxis::as_read(vec![AxisRule { min: Some(500.0), max: None }]);
                glyph.layers.push(layer);
            }
        }
        Ok(())
    })
    .unwrap();
    let var = variable(&s.doc().unwrap().font);
    let [thin, bold] = [100.0, 900.0].map(|wght| var.at_location(&[(Tag::new(b"wght"), wght)]));
    let request = ShapeRequest { script: Some(Tag::new(b"Latn")), direction: Direction::LeftToRight, ..ShapeRequest::new("T") };
    assert_eq!(shape(&bold, &request).unwrap()[0].x_advance, 1234, "the alternate is shown");
    for (text, in_light, in_bold) in
        [("OVT", -10, -20), ("OVA", -50, -60), ("TVA", -20, -40), ("OVCTT", -30, -60), ("DWCTT", -30, -60), ("ATO", -40, -80)]
    {
        assert_eq!([&thin, &bold].map(|f| kern_of(f, text, 0)), [in_light, in_bold], "{text}");
    }
}
