//! `glyph.makeLigature`, `glyph.setLigatureFeature`, `glyph.ligature` and the ligature rules of `glyph.addGlyphs`: the glyph,
//! its components and kerning, the feature code, and what a shaper does with it.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_compile::preview::{PreviewKind, layout_font};
use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Glyph, Layer, Shape};
use glyphcraft_shaping::{Direction, FeatureSetting, ShapeRequest, ShapingFont, Tag, shape};
use glyphcraft_spacing::kerning::{Direction as Kerned, KernIndex};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn make(s: &mut Session, letters: &[&str]) -> Value {
    run(s, "glyph.makeLigature", json!({"letters": letters}))
}

/// A new document (A to Z and a to z, 600 wide) with the glyphs of `more` added empty.
fn font(more: &[&str]) -> Session {
    let mut s = Session::with_document();
    for name in more {
        run(&mut s, "glyph.newGlyph", json!({"name": name}));
    }
    s
}

fn glyph(s: &Session, name: &str) -> Arc<Glyph> {
    s.font().unwrap().glyph(name).unwrap_or_else(|| panic!("no glyph {name}")).clone()
}

/// The components of `name` in `master`, each with its x, and the width.
fn parts(s: &Session, name: &str, master: &str) -> (Vec<(String, f64)>, f64) {
    let g = glyph(s, name);
    let layer = g.layer(master).unwrap();
    let parts = layer.shapes.iter().filter_map(|shape| match shape {
        Shape::Component(c) => Some((c.glyph.clone(), c.affine().as_coeffs()[4])),
        _ => None,
    });
    (parts.collect(), layer.width)
}

fn component_names(s: &Session, name: &str) -> Vec<String> {
    parts(s, name, "m01").0.into_iter().map(|(n, _)| n).collect()
}

/// The code of every entry of the feature `tag`, in order, as (generated, code).
fn code(s: &Session, tag: &str) -> Vec<(bool, String)> {
    s.font().unwrap().features.features.iter().filter(|e| e.name == tag).map(|e| (e.automatic, e.code.clone())).collect()
}

fn all_code(s: &Session, tag: &str) -> String {
    code(s, tag).into_iter().map(|(_, c)| c).collect()
}

fn steps(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

/// Runs `id`, which has to take exactly one undo step that gives back the very font, and runs it again.
fn one_step(s: &mut Session, id: &str, p: Value) -> Value {
    let before = s.doc().unwrap().font.clone();
    let count = steps(s);
    run(s, id, p.clone());
    assert_eq!(steps(s), count + 1, "{id} {p}");
    run(s, "edit.undo", json!({}));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "{id} {p}: one undo did not give back the font");
    run(s, id, p)
}

fn refused(s: &mut Session, id: &str, p: Value) {
    let before = s.doc().unwrap().font.clone();
    let count = steps(s);
    assert!(s.execute(id, &p).is_err(), "{id} {p} was taken");
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before) && steps(s) == count, "{id} {p} changed the font");
}

/// The glyphs `text` becomes with the features `on` beside the ones a program applies by default.
fn shaped(s: &Session, text: &str, on: &[&[u8; 4]]) -> Vec<String> {
    let font = Arc::clone(&s.doc().unwrap().font);
    let master = font.masters.first().map(|m| m.id.clone()).unwrap();
    let built = layout_font(&font, &master, PreviewKind::GsubOnly).unwrap();
    let shaper = ShapingFont::new(Arc::from(built.bytes.as_slice()), &built.private_use).unwrap();
    let features: Vec<FeatureSetting> = on.iter().map(|tag| FeatureSetting::global(Tag::new(tag), true)).collect();
    let ask = ShapeRequest { script: Some(Tag::new(b"latn")), direction: Direction::LeftToRight, features: &features, ..ShapeRequest::new(text) };
    shape(&shaper, &ask).unwrap().iter().map(|g| built.glyph_order[usize::from(g.glyph)].clone()).collect()
}

#[test]
fn two_letters_make_a_glyph_and_its_rule_in_one_step_and_once() {
    let mut s = font(&[]);
    let r = one_step(&mut s, "glyph.makeLigature", json!({"letters": ["t", "t"]}));
    assert_eq!(r["glyph"], "t_t.liga");
    assert_eq!(r["letters"], json!(["t", "t"]));
    assert_eq!((&r["feature"], &r["made"], &r["ruled"], &r["off"]), (&json!("liga"), &json!(true), &json!(true), &json!(false)));
    assert_eq!(component_names(&s, "t_t.liga"), ["t", "t"]);
    assert_eq!(parts(&s, "t_t.liga", "m01").1, 1200.0);
    assert!(all_code(&s, "liga").contains("sub t t by t_t.liga;"), "{:?}", code(&s, "liga"));
    assert_eq!(shaped(&s, "tt", &[b"liga"]), ["t_t.liga"]);

    let before = s.doc().unwrap().font.clone();
    let again = make(&mut s, &["t", "t"]);
    assert_eq!((&again["glyph"], &again["made"], &again["ruled"]), (&json!("t_t.liga"), &json!(false), &json!(false)));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before));
}

#[test]
fn the_name_says_the_letters_and_a_ligature_counts_as_its_letters() {
    for (letters, name) in [(vec!["f", "f", "i"], "f_f_i"), (vec!["f", "i"], "fi")] {
        let mut s = font(&[]);
        assert_eq!(make(&mut s, &letters)["glyph"], name);
        assert_eq!(component_names(&s, name), letters);
        assert!(all_code(&s, "liga").contains(&format!("sub {} by {name};", letters.join(" "))), "{:?}", code(&s, "liga"));
    }
    let mut s = font(&[]);
    make(&mut s, &["t", "t"]);
    let r = make(&mut s, &["t_t.liga", "t"]);
    assert_eq!(r["letters"], json!(["t", "t", "t"]));
    assert_eq!(r["glyph"], "t_t_t.liga");

    let mut s = font(&["odieresis"]);
    assert_eq!(make(&mut s, &["f", "odieresis"])["glyph"], "f_odieresis.liga");
    assert_eq!(component_names(&s, "f_odieresis.liga"), ["f", "odieresis"]);
}

/// What was drawn in a ligature shows in a longer one that is made with it, and the rule still takes the letters.
#[test]
fn a_longer_ligature_is_built_from_the_drawn_shorter_one() {
    let mut s = font(&[]);
    for (name, width) in [("t", 300), ("e", 400)] {
        run(&mut s, "path.addRectangle", json!({"glyph": name, "x": 50, "y": 0, "width": width, "height": 500}));
    }
    make(&mut s, &["t", "t"]);
    run(&mut s, "path.addRectangle", json!({"glyph": "t_t.liga", "x": 100, "y": 400, "width": 900, "height": 40}));
    let r = one_step(&mut s, "glyph.makeLigature", json!({"letters": ["t_t.liga", "e"]}));
    assert_eq!((&r["glyph"], &r["letters"]), (&json!("t_t_e.liga"), &json!(["t", "t", "e"])));
    assert_eq!(parts(&s, "t_t_e.liga", "m01"), (vec![("t_t.liga".to_string(), 0.0), ("e".to_string(), 1200.0)], 1800.0));
    assert!(all_code(&s, "liga").contains("sub t t e by t_t_e.liga;"), "{:?}", code(&s, "liga"));
    assert_eq!(shaped(&s, "tte", &[b"liga"]), ["t_t_e.liga"]);
}

/// A ligature nobody has drawn would leave a gap: its letters stand for it.
#[test]
fn a_ligature_with_nothing_to_show_gives_its_letters() {
    let mut s = font(&["t_t.liga"]);
    run(&mut s, "path.addRectangle", json!({"glyph": "t", "x": 50, "y": 0, "width": 300, "height": 500}));
    make(&mut s, &["t", "t"]);
    make(&mut s, &["t_t.liga", "e"]);
    assert_eq!(component_names(&s, "t_t_e.liga"), ["t", "t", "e"]);
}

#[test]
fn a_glyph_without_a_rule_gets_it_where_its_name_says() {
    let mut s = font(&["t_t"]);
    let read = run(&mut s, "glyph.ligature", json!({"letters": ["t", "t"]}));
    assert_eq!((&read["ligature"]["glyph"], &read["ligature"]["written"]), (&json!("t_t"), &json!(false)));
    let r = one_step(&mut s, "glyph.makeLigature", json!({"letters": ["t", "t"]}));
    assert_eq!((&r["glyph"], &r["feature"]), (&json!("t_t"), &json!("dlig")));
    assert_eq!((&r["made"], &r["ruled"], &r["off"]), (&json!(false), &json!(true), &json!(true)));
    assert!(all_code(&s, "dlig").contains("sub t t by t_t;"), "{:?}", code(&s, "dlig"));
}

#[test]
fn code_by_hand_wins_or_stays() {
    // A rule for the same letters, in another feature.
    let mut s = font(&["tt"]);
    run(&mut s, "font.features.addFeature", json!({"tag": "dlig", "code": "sub t t by tt;"}));
    let before = s.doc().unwrap().font.clone();
    let r = make(&mut s, &["t", "t"]);
    assert_eq!((&r["glyph"], &r["feature"], &r["made"], &r["ruled"]), (&json!("tt"), &json!("dlig"), &json!(false), &json!(false)));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before));

    // Other rules in the feature.
    let mut s = font(&["x.alt"]);
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub f i by x.alt;"}));
    one_step(&mut s, "glyph.makeLigature", json!({"letters": ["t", "t"]}));
    let liga = code(&s, "liga");
    assert_eq!(liga.len(), 1, "{liga:?}");
    assert!(!liga[0].0 && liga[0].1.contains("sub f i by x.alt;") && liga[0].1.contains("sub t t by t_t.liga;"), "{liga:?}");
}

#[test]
fn what_no_ligature_can_hold_is_refused() {
    let mut s = font(&["acutecomb"]);
    let seventeen = vec!["t"; 17];
    for letters in [vec!["t", "space"], vec!["t", "acutecomb"], vec!["t"], vec!["t", "nothing"], seventeen] {
        refused(&mut s, "glyph.makeLigature", json!({"letters": letters}));
    }
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub f i by x;"}));
    run(&mut s, "font.features.setDisabled", json!({"entries": [{"kind": "feature", "name": "liga"}], "disabled": true}));
    refused(&mut s, "glyph.makeLigature", json!({"letters": ["t", "t"]}));
}

#[test]
fn a_ligature_of_alternates_applies_to_the_alternates() {
    let mut s = font(&["t.ss01"]);
    run(&mut s, "font.features.addFeature", json!({"tag": "ss01", "code": "sub t by t.ss01;"}));
    let r = make(&mut s, &["t.ss01", "t.ss01"]);
    let name = r["glyph"].as_str().unwrap().to_string();
    assert_eq!(component_names(&s, &name), ["t.ss01", "t.ss01"]);
    assert_eq!(shaped(&s, "tt", &[b"liga", b"ss01"]), [name.as_str()]);
    assert_eq!(shaped(&s, "tt", &[b"liga"]), ["t", "t"]);
}

#[test]
fn kerned_letters_stand_at_the_kerned_distance_of_every_master() {
    let mut s = font(&[]);
    s.edit("fixture", |f| {
        let mut bold = f.masters[0].clone();
        bold.id = "m02".into();
        bold.name = "Bold".into();
        Arc::make_mut(&mut f.masters).push(bold);
        let names: Vec<String> = f.glyphs.iter().map(|g| g.name.clone()).collect();
        for name in names {
            let mut g = f.glyph_mut(&name)?;
            g.layers.push(Layer::new("m02", 640.0));
        }
        for (master, width) in [("m01", 310.0), ("m02", 370.0)] {
            f.glyph_mut("t")?.layer_mut(master).unwrap().width = width;
        }
        Ok(())
    })
    .unwrap();
    for (master, value) in [("m01", -20), ("m02", -45)] {
        run(&mut s, "kerning.setPair", json!({"left": "t", "right": "t", "value": value, "master": master}));
    }
    make(&mut s, &["t", "t"]);
    let t = |x: f64| ("t".to_string(), x);
    assert_eq!(parts(&s, "t_t.liga", "m01"), (vec![t(0.0), t(290.0)], 600.0));
    assert_eq!(parts(&s, "t_t.liga", "m02"), (vec![t(0.0), t(325.0)], 695.0));
}

/// The kerning of the pair in the first master.
fn kern(s: &Session, first: &str, second: &str) -> Option<f64> {
    let font = s.font().unwrap();
    KernIndex::new(font).lookup(Kerned::Ltr, "m01", first, second).unwrap().map(|a| a.value)
}

#[test]
fn the_ligature_kerns_as_its_first_and_last_letter() {
    // Groups, and an exception of the last letter.
    let mut s = font(&[]);
    run(&mut s, "kerning.setLeftGroup", json!({"glyphs": ["T"], "group": "stem"}));
    run(&mut s, "kerning.setRightGroup", json!({"glyphs": ["o"], "group": "round"}));
    for (left, right, value) in [("A", "@stem", -25), ("@round", "V", -50), ("@round", "Y", -7), ("o", "V", -12)] {
        run(&mut s, "kerning.setPair", json!({"left": left, "right": right, "value": value}));
    }
    let name = make(&mut s, &["T", "o"])["glyph"].as_str().unwrap().to_string();
    let groups = glyph(&s, &name).kern_groups.clone();
    assert_eq!((groups.left.as_deref(), groups.right.as_deref()), (Some("stem"), Some("round")));
    assert_eq!(kern(&s, "A", &name), Some(-25.0));
    assert_eq!(kern(&s, &name, "V"), Some(-12.0));
    assert_eq!(kern(&s, &name, "Y"), Some(-7.0));

    // Pairs of letters that have no group.
    let mut s = font(&[]);
    run(&mut s, "kerning.setPair", json!({"left": "V", "right": "f", "value": -10}));
    run(&mut s, "kerning.setPair", json!({"left": "i", "right": "V", "value": -33}));
    one_step(&mut s, "glyph.makeLigature", json!({"letters": ["f", "i"]}));
    let (f, i, fi) = (glyph(&s, "f"), glyph(&s, "i"), glyph(&s, "fi"));
    assert!(f.kern_groups.left.is_some() && f.kern_groups.left == fi.kern_groups.left);
    assert!(i.kern_groups.right.is_some() && i.kern_groups.right == fi.kern_groups.right);
    assert_eq!((kern(&s, "V", "fi"), kern(&s, "V", "f")), (Some(-10.0), Some(-10.0)));
    assert_eq!((kern(&s, "fi", "V"), kern(&s, "i", "V")), (Some(-33.0), Some(-33.0)));
}

#[test]
fn right_to_left_letters_stand_from_the_last_one_on() {
    let cases =
        [([("lam-ar", 0x644), ("alef-ar", 0x627)], "lam_alef-ar", "rlig"), ([("alef-hb", 0x5D0), ("lamed-hb", 0x5DC)], "alef_lamed-hb.liga", "liga")];
    for (letters, name, feature) in cases {
        let mut s = font(&[]);
        s.edit("fixture", |f| {
            for (letter, code) in letters {
                f.add_glyph(letter, vec![code], 500.0)?;
            }
            Ok(())
        })
        .unwrap();
        let r = make(&mut s, &[letters[0].0, letters[1].0]);
        assert_eq!((&r["glyph"], &r["feature"]), (&json!(name), &json!(feature)));
        assert_eq!(component_names(&s, name), [letters[1].0, letters[0].0]);
        assert!(all_code(&s, feature).contains(&format!("sub {} {} by {name};", letters[0].0, letters[1].0)), "{:?}", code(&s, feature));
    }
}

#[test]
fn a_ligature_moves_to_another_feature_and_back() {
    let mut s = font(&[]);
    make(&mut s, &["t", "t"]);
    let r = one_step(&mut s, "glyph.setLigatureFeature", json!({"glyph": "t_t.liga", "feature": "dlig"}));
    assert_eq!((&r["glyph"], &r["was"], &r["from"], &r["off"]), (&json!("t_t"), &json!("t_t.liga"), &json!("liga"), &json!(true)));
    assert!(s.font().unwrap().glyph("t_t.liga").is_none());
    assert!(all_code(&s, "dlig").contains("sub t t by t_t;"), "{:?}", code(&s, "dlig"));
    assert!(!all_code(&s, "liga").contains("sub t t"), "{:?}", code(&s, "liga"));

    let r = one_step(&mut s, "glyph.setLigatureFeature", json!({"glyph": "t_t", "feature": "liga"}));
    assert_eq!((&r["glyph"], &r["from"]), (&json!("t_t.liga"), &json!("dlig")));
    assert!(all_code(&s, "liga").contains("sub t t by t_t.liga;"), "{:?}", code(&s, "liga"));
    assert!(!all_code(&s, "dlig").contains("sub t t"), "{:?}", code(&s, "dlig"));

    run(&mut s, "glyph.newGlyph", json!({"name": "t_t"}));
    refused(&mut s, "glyph.setLigatureFeature", json!({"glyph": "t_t.liga", "feature": "dlig"}));
}

#[test]
fn a_ligature_is_read_by_its_glyph_or_its_letters() {
    let mut s = font(&[]);
    make(&mut s, &["t", "t"]);
    let by_glyph = run(&mut s, "glyph.ligature", json!({"glyph": "t_t.liga"}));
    let read = &by_glyph["ligature"];
    assert_eq!((&read["letters"], &read["feature"]), (&json!(["t", "t"]), &json!("liga")));
    assert_eq!((&read["written"], &read["origin"], &read["off"]), (&json!(true), &json!("generated"), &json!(false)));
    assert_eq!(run(&mut s, "glyph.ligature", json!({"letters": ["t", "t"]})), by_glyph);
    assert_eq!(run(&mut s, "glyph.ligature", json!({"glyph": "t"}))["ligature"], Value::Null);
    assert_eq!(run(&mut s, "glyph.ligature", json!({"letters": ["f", "t"]}))["ligature"], Value::Null);
}

/// A letter in a line where the feature is off: the longest ligature around it that a rule makes.
#[test]
fn a_letter_of_a_line_finds_the_longest_ligature_around_it() {
    let mut s = font(&[]);
    make(&mut s, &["t", "t"]);
    make(&mut s, &["o", "t", "t"]);
    let mut at = |letters: &[&str], at: usize| run(&mut s, "glyph.ligature", json!({"letters": letters, "at": at}))["ligature"]["glyph"].clone();
    for place in 1..4 {
        assert_eq!(at(&["p", "o", "t", "t", "e"], place), "o_t_t.liga", "{place}");
    }
    assert_eq!(at(&["i", "t", "t", "l"], 2), "t_t.liga");
    for (letters, place) in
        [(&["p", "o", "t", "t", "e"], 0), (&["p", "o", "t", "t", "e"], 4), (&["o", "t", "", "t", "e"], 1), (&["o", "t", "t", "e", "e"], 9)]
    {
        assert_eq!(at(letters, place), Value::Null, "{letters:?} {place}");
    }
}

#[test]
fn added_glyphs_get_their_ligature_rules_when_asked() {
    let mut s = font(&[]);
    run(&mut s, "glyph.addGlyphs", json!({"text": "t_t"}));
    assert!(code(&s, "dlig").is_empty());

    let mut s = font(&[]);
    let r = one_step(&mut s, "glyph.addGlyphs", json!({"text": "t_t f_f_i", "ligatures": true}));
    assert_eq!(r["offByDefault"], json!(["t_t"]));
    assert!(all_code(&s, "dlig").contains("sub t t by t_t;"), "{:?}", code(&s, "dlig"));
    assert!(all_code(&s, "liga").contains("sub f f i by f_f_i;"), "{:?}", code(&s, "liga"));
}

/// With `t t` joined by an earlier lookup, a rule for `t t t` never meets three of them: it needs one for `t_t t`.
#[test]
fn a_longer_ligature_applies_behind_a_shorter_one() {
    let both: &[&[u8; 4]] = &[b"liga", b"dlig"];
    // The short one is there first, in a feature that comes earlier.
    let mut s = font(&["t_t"]);
    run(&mut s, "font.features.addFeature", json!({"tag": "dlig", "code": "sub t t by t_t;"}));
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub f i by x;"}));
    let r = one_step(&mut s, "glyph.makeLigature", json!({"letters": ["t", "t", "t"]}));
    let long = r["glyph"].as_str().unwrap().to_string();
    assert_eq!(shaped(&s, "ttt", both), [long.as_str()], "{:?}", s.font().unwrap().features);
    assert_eq!(shaped(&s, "ttt", &[b"liga"]), [long.as_str()]);
    assert_eq!(shaped(&s, "tt", both), ["t_t"]);
    // Asked again, it is there, and its letters are the three.
    let again = make(&mut s, &["t", "t", "t"]);
    assert_eq!((&again["glyph"], &again["made"]), (&json!(long), &json!(false)));
    assert_eq!(run(&mut s, "glyph.ligature", json!({"glyph": long}))["ligature"]["letters"], json!(["t", "t", "t"]));

    // The long one is there first, and the new short one comes before it.
    let mut s = font(&["x.long"]);
    run(&mut s, "font.features.addFeature", json!({"tag": "dlig", "code": "sub f i by x;"}));
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub t t t by x.long;"}));
    run(&mut s, "glyph.makeLigature", json!({"letters": ["t", "t"], "feature": "dlig"}));
    assert_eq!(shaped(&s, "tt", both), ["t_t"], "{:?}", s.font().unwrap().features);
    assert_eq!(shaped(&s, "ttt", both), ["x.long"], "{:?}", s.font().unwrap().features);

    // In one lookup the longest one wins by itself, and no rule is written for it.
    let mut s = font(&[]);
    make(&mut s, &["f", "f"]);
    make(&mut s, &["f", "f", "i"]);
    assert_eq!(shaped(&s, "ffi", &[b"liga"]), ["f_f_i"]);
    assert!(!all_code(&s, "liga").contains("sub f_f"), "{:?}", code(&s, "liga"));
}

#[test]
fn a_ligature_with_an_alternate_applies_behind_one_of_its_plain_letters() {
    let on: &[&[u8; 4]] = &[b"liga", b"ss01"];
    let mut s = font(&["t.ss01"]);
    make(&mut s, &["f", "f"]);
    run(&mut s, "font.features.addFeature", json!({"tag": "ss01", "code": "sub t by t.ss01;"}));
    let name = make(&mut s, &["f", "f", "t.ss01"])["glyph"].as_str().unwrap().to_string();
    assert_eq!(shaped(&s, "fft", on), [name.as_str()], "{:?}", s.font().unwrap().features);

    // `f t` is one glyph before the alternate is made: nothing can join `f t.ss01`.
    let mut s = font(&["t.ss01", "x.alt"]);
    make(&mut s, &["f", "t"]);
    run(&mut s, "font.features.addFeature", json!({"tag": "ss01", "code": "sub t by t.ss01;"}));
    refused(&mut s, "glyph.makeLigature", json!({"letters": ["f", "t.ss01"]}));

    // The same for one that would move to a feature that joins them.
    let mut s = font(&["t.ss01", "x.alt"]);
    run(&mut s, "font.features.addFeature", json!({"tag": "dlig", "code": "sub f t by x;"}));
    run(&mut s, "font.features.addFeature", json!({"tag": "ss01", "code": "sub t by t.ss01;"}));
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub f t.ss01 by x.alt;"}));
    refused(&mut s, "glyph.setLigatureFeature", json!({"glyph": "x.alt", "feature": "dlig"}));
}

#[test]
fn moving_a_ligature_keeps_every_letter_its_rule_takes_and_the_longer_ones() {
    let both: &[&[u8; 4]] = &[b"liga", b"dlig"];
    let mut s = font(&["x.alt"]);
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub [f k] i by x.alt;"}));
    one_step(&mut s, "glyph.setLigatureFeature", json!({"glyph": "x.alt", "feature": "dlig"}));
    for text in ["fi", "ki"] {
        assert_eq!(shaped(&s, text, both), ["x.alt"], "{text}: {:?}", code(&s, "dlig"));
        assert_eq!(shaped(&s, text, &[b"liga"]).len(), 2, "{text}: {:?}", code(&s, "liga"));
    }

    // Discretionary comes first here.
    let mut s = font(&[]);
    run(&mut s, "font.features.addFeature", json!({"tag": "dlig", "code": "sub f i by x;"}));
    make(&mut s, &["t", "t"]);
    make(&mut s, &["t", "t", "t"]);
    run(&mut s, "glyph.setLigatureFeature", json!({"glyph": "t_t.liga", "feature": "dlig"}));
    assert_eq!(shaped(&s, "ttt", both), ["t_t_t.liga"], "{:?}", s.font().unwrap().features);
    assert_eq!(shaped(&s, "tt", both), ["t_t"]);

    // Two short ones take the letters of one place.
    let mut s = font(&["x.long"]);
    run(&mut s, "font.features.addFeature", json!({"tag": "dlig", "code": "sub f i by x; sub k i by y;"}));
    run(&mut s, "font.features.addFeature", json!({"tag": "hlig", "code": "sub [f k] i i by x.long;"}));
    run(&mut s, "glyph.setLigatureFeature", json!({"glyph": "x.long", "feature": "liga"}));
    for text in ["fii", "kii"] {
        assert_eq!(shaped(&s, text, both), ["x.long"], "{text}: {:?}", s.font().unwrap().features);
        assert_eq!(shaped(&s, text, &[b"liga"]), ["x.long"], "{text}: {:?}", code(&s, "liga"));
    }

    // A rule for certain places only would stay behind, or count everywhere.
    for rule in ["script latn;\nsub t t by x.alt;", "sub t' t' o by x.alt;", "sub t t by x.alt;\nscript latn;\nlanguage DEU;\nsub f i by x.alt;"] {
        let mut s = font(&["x.alt"]);
        run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": rule}));
        refused(&mut s, "glyph.setLigatureFeature", json!({"glyph": "x.alt", "feature": "dlig"}));
    }
}

#[test]
fn added_ligatures_leave_rules_by_hand_and_come_in_all_at_once() {
    // A rule by hand joins the letters already.
    let mut s = font(&[]);
    run(&mut s, "font.features.addFeature", json!({"tag": "hlig", "code": "sub T h by x;"}));
    run(&mut s, "glyph.addGlyphs", json!({"text": "T_h", "ligatures": true}));
    assert!(code(&s, "dlig").is_empty(), "{:?}", code(&s, "dlig"));

    // Many, into code written by hand.
    let names: Vec<String> = ('a'..='z').flat_map(|a| ('a'..='l').map(move |b| format!("{a}_{b}.liga"))).collect();
    let mut s = font(&[]);
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub X Y by Z;"}));
    let r = one_step(&mut s, "glyph.addGlyphs", json!({"text": names.join(" "), "ligatures": true}));
    assert_eq!(r["added"].as_array().unwrap().len(), names.len());
    let liga = code(&s, "liga");
    assert_eq!((liga.len(), liga[0].1.matches("sub ").count()), (1, names.len() + 1));
    assert!(liga[0].1.contains("sub X Y by Z;"));
    assert_eq!(shaped(&s, "zl", &[b"liga"]), ["z_l.liga"]);

    // A feature that is turned off takes none; the glyphs come in, and the message says so.
    let mut s = font(&[]);
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub X Y by Z;"}));
    run(&mut s, "font.features.setDisabled", json!({"entries": [{"kind": "feature", "name": "liga"}], "disabled": true}));
    let before = Arc::clone(&s.font().unwrap().features);
    let r = run(&mut s, "glyph.addGlyphs", json!({"text": "t_t.liga", "ligatures": true}));
    assert!(s.font().unwrap().glyph("t_t.liga").is_some());
    assert_eq!(*s.font().unwrap().features, *before);
    assert!(r["warnings"].to_string().contains("liga"), "{r}");
}
