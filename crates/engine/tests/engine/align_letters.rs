//! Automatic alignment places letters and numbers; punctuation, marks and symbols whose alignment is left to the layer
//! keep their place (`components.autoAlignMixed`): an edit of a base through commands, compared on every glyph with it.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Alignment, Anchor, Component, Glyph, Layer, Path, Shape};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

type Part = (&'static str, f64, f64, Alignment);

/// Adds `name`, made of `parts`, with the width 777.
fn add(s: &mut Session, name: &str, parts: &[Part]) {
    s.edit("fixture", |f| {
        let mut l = Layer::new("m01", 777.0);
        for &(glyph, x, y, alignment) in parts {
            let mut c = Component::new(glyph, x, y);
            c.info.alignment = alignment;
            l.shapes.push(Shape::Component(c));
        }
        let mut g = Glyph::new(name);
        g.layers.push(l);
        f.glyphs.push(g);
        Ok(())
    })
    .unwrap();
}

/// The width of `glyph` and the places of its components.
fn placed(s: &Session, glyph: &str) -> (f64, Vec<(f64, f64)>) {
    let l = &s.font().unwrap().glyph(glyph).unwrap().layers[0];
    let at = |shape: &Shape| {
        let Shape::Component(c) = shape else { panic!("not a component") };
        let k = c.affine().as_coeffs();
        (k[4], k[5])
    };
    (l.width, l.shapes.iter().map(at).collect())
}

/// Drawn bases: 400 wide, the outline 50 to 350.
fn session() -> Session {
    let mut s = Session::with_document();
    s.edit("bases", |f| {
        for name in ["n", "L", "a", "period", "comma", "hyphen", "quoteright", "periodcentered", "six", "acutecomb"] {
            if f.glyph(name).is_none() {
                f.glyphs.push(Glyph::new(name));
            }
            let mut g = f.glyph_mut(name)?;
            let mut l = Layer::new("m01", 400.0);
            l.shapes.push(Shape::Path(Path::rect(50.0, 0.0, 350.0, 100.0)));
            l.anchors.push(if name == "acutecomb" { Anchor::new("_top", 200.0, 500.0) } else { Anchor::new("top", 200.0, 500.0) });
            g.layers = vec![l];
        }
        Ok(())
    })
    .unwrap();
    s
}

#[test]
fn an_edit_of_a_base_moves_letters_and_leaves_punctuation() {
    use Alignment::{Default as Rule, Forced};
    let mut s = session();
    let period_users: [(&str, Vec<Part>); 4] = [
        ("colon", vec![("period", 5.0, 0.0, Rule), ("period", 5.0, 300.0, Rule)]),
        ("ellipsis", vec![("period", 5.0, 0.0, Rule), ("period", 300.0, 0.0, Rule), ("period", 600.0, 0.0, Rule)]),
        ("period.case", vec![("period", 5.0, 80.0, Rule)]),
        ("twodots", vec![("period", 0.0, 0.0, Forced), ("period", 400.0, 0.0, Forced)]),
    ];
    let letter_users: [(&str, Vec<Part>); 5] = [
        ("napostrophe", vec![("quoteright", -30.0, 0.0, Rule), ("n", 150.0, 0.0, Rule)]),
        ("n.subs", vec![("n", 0.0, -150.0, Rule)]),
        ("nacute", vec![("n", 0.0, 0.0, Rule), ("acutecomb", 0.0, 0.0, Rule)]),
        ("nn", vec![("n", 0.0, 0.0, Rule), ("n", 400.0, 0.0, Rule)]),
        ("n.locked", vec![("n", 0.0, 0.0, Rule)]),
    ];
    for (name, parts) in period_users.iter().chain(&letter_users) {
        add(&mut s, name, parts);
    }
    s.edit("lock", |f| {
        f.glyph_mut("n.locked")?.info.locked = true;
        Ok(())
    })
    .unwrap();
    let before = s.doc().unwrap().font.clone();
    run(&mut s, "spacing.setLeftSidebearing", json!({"glyphs": ["period", "n"], "value": 60}));
    // Every glyph that has a base that was edited.
    assert_eq!(placed(&s, "colon"), (777.0, vec![(5.0, 0.0), (5.0, 300.0)]));
    assert_eq!(placed(&s, "ellipsis"), (777.0, vec![(5.0, 0.0), (300.0, 0.0), (600.0, 0.0)]));
    assert_eq!(placed(&s, "period.case"), (777.0, vec![(5.0, 80.0)]));
    assert_eq!(placed(&s, "twodots"), (820.0, vec![(0.0, 0.0), (410.0, 0.0)]), "forced periods stand in the row");
    assert_eq!(placed(&s, "napostrophe"), (777.0, vec![(-30.0, 0.0), (150.0, 0.0)]), "the quote releases the letter");
    assert_eq!(placed(&s, "n.subs"), (410.0, vec![(0.0, -150.0)]), "a letter alone gives the width and keeps its height");
    assert_eq!(placed(&s, "nacute"), (410.0, vec![(0.0, 0.0), (10.0, 0.0)]));
    assert_eq!(placed(&s, "nn"), (820.0, vec![(0.0, 0.0), (410.0, 0.0)]));
    assert_eq!(placed(&s, "n.locked"), (777.0, vec![(0.0, 0.0)]));
    run(&mut s, "edit.undo", json!({}));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "one step takes everything back");
}

/// The font's own category decides, and a change of it is followed at once, in one undo step.
#[test]
fn a_category_set_in_the_font_decides_what_follows() {
    let mut s = session();
    add(&mut s, "colon", &[("period", 5.0, 0.0, Alignment::Default), ("period", 5.0, 300.0, Alignment::Default)]);
    run(&mut s, "glyph.setCategory", json!({"glyphs": ["period"], "category": "Letter"}));
    assert_eq!(placed(&s, "colon"), (800.0, vec![(0.0, 0.0), (400.0, 0.0)]), "two letters of this font");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(placed(&s, "colon"), (777.0, vec![(5.0, 0.0), (5.0, 300.0)]));
}

/// Added punctuation begins where the layer ends; Enable Automatic Alignment sets it in the row for good.
#[test]
fn added_punctuation_stands_beside_the_rest_and_can_be_aligned() {
    let mut s = session();
    s.edit("empty", |f| {
        for name in ["ellipsis", "ndot"] {
            let mut g = Glyph::new(name);
            g.layers.push(Layer::new("m01", 600.0));
            f.glyphs.push(g);
        }
        Ok(())
    })
    .unwrap();
    for _ in 0..3 {
        run(&mut s, "glyph.addComponent", json!({"glyph": "ellipsis", "component": "period"}));
    }
    let row = (1200.0, vec![(0.0, 0.0), (400.0, 0.0), (800.0, 0.0)]);
    assert_eq!(placed(&s, "ellipsis"), row);
    run(&mut s, "glyph.setComponents", json!({"glyph": "ndot", "components": ["n", "period", "period"]}));
    assert_eq!(placed(&s, "ndot"), row);

    run(&mut s, "spacing.setLeftSidebearing", json!({"glyphs": ["period"], "value": 60}));
    assert_eq!(placed(&s, "ellipsis"), row, "it stays where it was put");
    run(&mut s, "component.enableAutomaticAlignment", json!({"glyph": "ellipsis"}));
    let l = &s.font().unwrap().glyph("ellipsis").unwrap().layers[0];
    assert!(l.shapes.iter().all(|shape| matches!(shape, Shape::Component(c) if c.info.alignment == Alignment::Forced)));
    assert_eq!(placed(&s, "ellipsis"), (1230.0, vec![(0.0, 0.0), (410.0, 0.0), (820.0, 0.0)]));
    run(&mut s, "component.enableAutomaticAlignment", json!({"glyph": "ndot", "components": [2]}));
    assert_eq!(placed(&s, "ndot"), (1200.0, vec![(0.0, 0.0), (400.0, 0.0), (800.0, 0.0)]), "the first two are still placed by hand");
}

/// Into a row that alignment sets, what is added joins it.
#[test]
fn a_period_added_to_forced_periods_joins_their_row() {
    let mut s = session();
    let forced = Alignment::Forced;
    add(&mut s, "ellipsis", &[("period", 0.0, 0.0, forced), ("period", 400.0, 0.0, forced), ("period", 800.0, 0.0, forced)]);
    for _ in 0..2 {
        run(&mut s, "glyph.addComponent", json!({"glyph": "ellipsis", "component": "period"}));
    }
    assert_eq!(placed(&s, "ellipsis"), (2000.0, (0..5).map(|i| (400.0 * f64::from(i), 0.0)).collect()));
    add(&mut s, "ndot", &[("n", 0.0, 0.0, forced)]);
    run(&mut s, "glyph.setComponents", json!({"glyph": "ndot", "components": ["n", "period", "period"]}));
    assert_eq!(placed(&s, "ndot"), (1200.0, vec![(0.0, 0.0), (400.0, 0.0), (800.0, 0.0)]));
    run(&mut s, "spacing.setLeftSidebearing", json!({"glyphs": ["period"], "value": 60}));
    assert_eq!(placed(&s, "ndot").0, 1220.0, "they follow from then on");
}

/// A number typed over the key that kept a figure from being aligned is what the layer has afterwards.
#[test]
fn a_width_typed_over_the_key_of_a_figure_stays() {
    let mut s = session();
    add(&mut s, "six.wide", &[("six", 9.0, 0.0, Alignment::Default)]);
    s.edit("key", |f| {
        f.glyph_mut("six.wide")?.info.metrics_keys.width = Some("=670".into());
        Ok(())
    })
    .unwrap();
    let out = run(&mut s, "spacing.setWidth", json!({"glyphs": ["six.wide"], "value": 600}));
    assert_eq!(out["values"]["six.wide"], json!(600.0));
    assert_eq!(placed(&s, "six.wide"), (600.0, vec![(9.0, 0.0)]));
    run(&mut s, "spacing.setLeftSidebearing", json!({"glyphs": ["six"], "value": 60}));
    assert_eq!(placed(&s, "six.wide"), (600.0, vec![(9.0, 0.0)]), "it is placed by hand");
}

/// An offset typed over the key that keeps a figure from being aligned takes the key's place: the width is that of the figure
/// and the offset.
#[test]
fn an_offset_typed_over_the_key_of_a_figure_aligns_it() {
    let mut s = session();
    add(&mut s, "six.wide", &[("six", 9.0, 0.0, Alignment::Default)]);
    s.edit("key", |f| {
        f.glyph_mut("six.wide")?.info.metrics_keys.right = Some("=n".into());
        Ok(())
    })
    .unwrap();
    let six = s.doc().unwrap().font.glyph("six").unwrap().layers[0].width;
    run(&mut s, "spacing.setRightSidebearing", json!({"glyphs": ["six.wide"], "value": "=+10"}));
    assert_eq!(placed(&s, "six.wide"), (six + 10.0, vec![(0.0, 0.0)]));
    assert_eq!(s.doc().unwrap().font.glyph("six.wide").unwrap().info.metrics_keys.right.as_deref(), Some("=+10"));
}

/// An offset beside a component that keeps its place is refused, and changes nothing.
#[test]
fn an_offset_has_nothing_to_add_to_beside_punctuation() {
    let mut s = session();
    add(&mut s, "Ldot", &[("L", 0.0, 0.0, Alignment::Default), ("periodcentered", 300.0, 40.0, Alignment::Default)]);
    let before = s.doc().unwrap().font.clone();
    let e = s.execute("spacing.setRightSidebearing", &json!({"glyphs": ["Ldot"], "value": "=+10"})).unwrap_err().to_string();
    assert!(e.contains("in their place"), "{e}");
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before));
}

/// The kerning between two letters of a row counts as in a line of text: the row follows an edit of the pair and of a letter, in the same step.
#[test]
fn kerning_moves_the_letters_of_a_row() {
    let rule = Alignment::Default;
    let mut s = session();
    add(&mut s, "L_n", &[("L", 0.0, 0.0, rule), ("n", 400.0, 0.0, rule)]);
    s.edit("width", |f| {
        f.glyph_mut("L_n")?.layers[0].width = 800.0;
        Ok(())
    })
    .unwrap();
    let plain = s.doc().unwrap().font.clone();
    let kern = |value: f64| json!({"left": "L", "right": "n", "value": value});
    run(&mut s, "kerning.setPair", kern(-40.0));
    assert_eq!(placed(&s, "L_n"), (760.0, vec![(0.0, 0.0), (360.0, 0.0)]));
    run(&mut s, "edit.undo", json!({}));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &plain), "the pair and the row are one step");
    run(&mut s, "edit.redo", json!({}));

    // Drag of the pair, then of a letter.
    s.begin("kern").unwrap();
    for value in [-45.0, -50.0] {
        s.preview("kerning.setPair", &kern(value)).unwrap();
        assert_eq!(placed(&s, "L_n"), (800.0 + value, vec![(0.0, 0.0), (400.0 + value, 0.0)]));
    }
    assert!(s.commit().unwrap());
    run(&mut s, "edit.undo", json!({}));
    let wider = json!({"glyphs": ["L"], "value": 60.0});
    run(&mut s, "spacing.setLeftSidebearing", wider);
    assert_eq!(placed(&s, "L_n"), (770.0, vec![(0.0, 0.0), (370.0, 0.0)]));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(run(&mut s, "spacing.getDerivedMetrics", json!({"glyph": "L_n"}))["width"], json!(760.0));

    // Enable Automatic Alignment sets the same places, and the reply of an edit of one letter says them.
    run(&mut s, "component.enableAutomaticAlignment", json!({"glyph": "L_n"}));
    assert_eq!(placed(&s, "L_n"), (760.0, vec![(0.0, 0.0), (360.0, 0.0)]));
    let reply = run(&mut s, "component.setTransform", json!({"glyph": "L_n", "component": 1, "scaleY": 110}));
    assert_eq!((reply["x"].clone(), placed(&s, "L_n").1[1].0), (json!(360.0), 360.0));
    run(&mut s, "font.info.scaleToUnitsPerEm", json!({"unitsPerEm": 2000}));
    assert_eq!(placed(&s, "L_n"), (1520.0, vec![(0.0, 0.0), (720.0, 0.0)]));

    // A locked glyph keeps its letters where they are.
    s.edit("lock", |f| {
        f.glyph_mut("L_n")?.info.locked = true;
        Ok(())
    })
    .unwrap();
    run(&mut s, "kerning.setPair", kern(-10.0));
    assert_eq!(placed(&s, "L_n"), (1520.0, vec![(0.0, 0.0), (720.0, 0.0)]));
}
