//! `glyph.markPlaces` and `glyph.addMark`: what each known letter is found to hold and what it gets, on a font whose two
//! masters put their anchors in different places.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::components::auto_layer::set_layer_recipe;
use glyphcraft_engine::model::glyphdata::GlyphData;
use glyphcraft_engine::model::{Alignment, Anchor, Component, Font, Layer, Shape, Transform};
use glyphcraft_model::PerAxis;
use glyphcraft_testkit::{rect, snapshot, temp_dir};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn run_err(s: &mut Session, id: &str, p: Value) -> String {
    let before = snapshot(s);
    let e = s.execute(id, &p).err().unwrap_or_else(|| panic!("{id} {p} succeeded")).to_string();
    assert_eq!(snapshot(s), before, "{id} {p} failed but changed the session");
    e
}

/// The components of a glyph's layer of master `id`: name and offset.
fn parts(s: &Session, glyph: &str, id: &str) -> Vec<(String, f64, f64)> {
    let l = s.font().unwrap().glyph(glyph).unwrap().layers.iter().find(|l| l.id == id).unwrap();
    l.shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Component(c) => {
                let t = c.affine().as_coeffs();
                Some((c.glyph.clone(), t[4], t[5]))
            }
            _ => None,
        })
        .collect()
}

fn held(s: &Session, glyph: &str, id: &str) -> Vec<String> {
    parts(s, glyph, id).into_iter().map(|p| p.0).collect()
}

fn set_parts(f: &mut Font, glyph: &str, names: &[&str]) {
    for layer in f.glyph_mut(glyph).unwrap().layers.iter_mut() {
        layer.shapes = names.iter().map(|n| Shape::Component(Component::new(*n, 0.0, 0.0))).collect();
    }
}

/// Two masters. `eacute` is empty, `Eacute` holds the plain acute where the font has a capital one, `cacute` holds its
/// letter alone, `nacute` is drawn, `aacute` has its accent, `zacute` is not there and `sacute` has no `s`.
fn session() -> (Session, [String; 2]) {
    let mut s = Session::with_document();
    run(&mut s, "font.axes.add", json!({}));
    run(&mut s, "font.master.add", json!({"name": "Bold"}));
    let ids: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
    for (name, code) in [("acutecomb", Some(0x301)), ("acutecomb.case", None), ("acutecomb.001", None)] {
        let unicodes: Vec<u32> = code.into_iter().collect();
        run(&mut s, "glyph.newGlyph", json!({"name": name, "unicodes": unicodes}));
    }
    for (name, code) in [("eacute", 0xE9), ("Eacute", 0xC9), ("cacute", 0x107), ("nacute", 0x144), ("aacute", 0xE1), ("sacute", 0x15B)] {
        run(&mut s, "glyph.newGlyph", json!({"name": name, "unicodes": [code]}));
    }
    run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["s"]}));
    s.edit("fixture", |f| {
        for (names, anchor, at) in [
            (&["a", "c", "e", "n", "z"][..], "top", [(250.0, 500.0), (270.0, 520.0)]),
            (&["E"][..], "top", [(250.0, 700.0), (270.0, 720.0)]),
            (&["acutecomb", "acutecomb.case", "acutecomb.001"][..], "_top", [(0.0, 500.0), (0.0, 520.0)]),
        ] {
            for name in names {
                for (i, layer) in f.glyph_mut(name).unwrap().layers.iter_mut().enumerate() {
                    layer.anchors.push(Anchor::new(anchor, at[i].0, at[i].1));
                }
            }
        }
        set_parts(f, "Eacute", &["E", "acutecomb"]);
        set_parts(f, "cacute", &["c"]);
        set_parts(f, "aacute", &["a", "acutecomb"]);
        Ok(())
    })
    .unwrap();
    for name in ["a", "c", "e", "E", "z", "nacute", "acutecomb", "acutecomb.case", "acutecomb.001"] {
        for (id, stem) in ids.iter().zip([40.0, 80.0]) {
            run(&mut s, "path.addPath", json!({"glyph": name, "layer": id, "nodes": rect(0.0, 0.0, stem, 100.0)}));
        }
    }
    (s, [ids[0].clone(), ids[1].clone()])
}

fn entry(s: &mut Session, mark: &str, glyph: &str) -> (String, String) {
    let out = run(s, "glyph.markPlaces", json!({"mark": mark}));
    let letter = out["letters"].as_array().unwrap().iter().find(|l| l["glyph"] == glyph).unwrap_or_else(|| panic!("{glyph} not listed"));
    (letter["group"].as_str().unwrap().to_string(), letter["form"].as_str().unwrap().to_string())
}

#[test]
fn each_letter_is_grouped_by_what_it_holds() {
    let (mut s, _) = session();
    for (glyph, group, form) in [
        ("eacute", "missing", "acutecomb"),
        ("Eacute", "otherAccent", "acutecomb.case"),
        ("cacute", "lacks", "acutecomb"),
        ("nacute", "ownDrawing", "acutecomb"),
        ("aacute", "has", "acutecomb"),
        ("zacute", "missing", "acutecomb"),
        ("sacute", "letterMissing", "acutecomb"),
    ] {
        assert_eq!(entry(&mut s, "acutecomb", glyph), (group.to_string(), form.to_string()), "{glyph}");
    }
    assert_eq!(entry(&mut s, "acutecomb.001", "aacute"), ("otherAccent".to_string(), "acutecomb.001".to_string()));
}

#[test]
fn the_accent_goes_to_the_letters_that_lack_it_on_the_anchors_of_each_master() {
    let (mut s, ids) = session();
    let before = s.font().unwrap().clone();
    let steps = s.doc().unwrap().history.undo.len();
    let out = run(&mut s, "glyph.addMark", json!({"mark": "acutecomb"}));
    assert_eq!(s.doc().unwrap().history.undo.len(), steps + 1, "one step");
    assert!(out["added"].as_array().unwrap().contains(&json!("zacute")), "{out}");
    for (glyph, base) in [("eacute", "e"), ("cacute", "c"), ("zacute", "z")] {
        for (id, x, y) in [(&ids[0], 250.0, 0.0), (&ids[1], 270.0, 0.0)] {
            assert_eq!(parts(&s, glyph, id), [(base.to_string(), 0.0, 0.0), ("acutecomb".to_string(), x, y)], "{glyph}");
        }
    }
    for glyph in ["Eacute", "nacute", "aacute", "sacute"] {
        assert_eq!(s.font().unwrap().glyph(glyph), before.glyph(glyph), "{glyph} stays");
    }
    let after = ids.clone().map(|id| parts(&s, "zacute", &id));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(s.font().unwrap(), &before);
    run(&mut s, "edit.redo", json!({}));
    let path = temp_dir("add-mark").join("f.glyphcraft");
    run(&mut s, "file.saveAs", json!({"path": path}));
    let mut opened = Session::new();
    run(&mut opened, "file.open", json!({"path": path}));
    assert_eq!(ids.map(|id| parts(&opened, "zacute", &id)), after);
}

#[test]
fn another_form_and_a_drawn_accent_change_only_as_far_as_they_may() {
    let (mut s, ids) = session();
    let drawn = s.font().unwrap().glyph("nacute").unwrap().clone();
    let out = run(&mut s, "glyph.addMark", json!({"mark": "acutecomb", "glyphs": ["Eacute", "nacute", "sacute", "aacute", "b"]}));
    assert_eq!(out["changed"], json!(["Eacute"]), "{out}");
    assert_eq!(out["skipped"].as_array().unwrap().len(), 4, "{out}");
    for id in &ids {
        assert_eq!(held(&s, "Eacute", id), ["E", "acutecomb.case"]);
    }
    assert_eq!(s.font().unwrap().glyph("nacute").unwrap(), &drawn);
    run(&mut s, "glyph.addMark", json!({"mark": "acutecomb.001", "glyphs": ["eacute", "aacute"]}));
    for id in &ids {
        assert_eq!(held(&s, "eacute", id), ["e", "acutecomb.001"]);
        assert_eq!(held(&s, "aacute", id), ["a", "acutecomb.001"]);
    }
}

#[test]
fn an_accent_moved_by_hand_stays_through_adding_and_redrawing() {
    let (mut s, ids) = session();
    run(&mut s, "component.disableAutomaticAlignment", json!({"glyph": "aacute", "layer": ids[1], "components": [1]}));
    run(&mut s, "component.move", json!({"glyph": "aacute", "layer": ids[1], "components": [1], "dx": 31, "dy": 9}));
    let by_hand = parts(&s, "aacute", &ids[1]);
    run(&mut s, "glyph.addMark", json!({"mark": "acutecomb"}));
    assert_eq!(parts(&s, "aacute", &ids[1]), by_hand);
    run(&mut s, "path.addPath", json!({"glyph": "acutecomb", "layer": ids[1], "nodes": rect(100.0, 0.0, 130.0, 60.0)}));
    assert_eq!(parts(&s, "aacute", &ids[1]), by_hand);
}

#[test]
fn a_mark_that_is_not_there_is_refused_and_an_empty_one_is_taken() {
    let (mut s, ids) = session();
    for mark in ["gravecomb", "a"] {
        run_err(&mut s, "glyph.addMark", json!({"mark": mark}));
        assert!(s.execute("glyph.markPlaces", &json!({"mark": mark})).is_err());
    }
    run(&mut s, "glyph.newGlyph", json!({"name": "gravecomb", "unicodes": [0x300]}));
    run(&mut s, "glyph.addMark", json!({"mark": "gravecomb", "glyphs": ["egrave"]}));
    for id in &ids {
        assert_eq!(held(&s, "egrave", id), ["e", "gravecomb"]);
    }
}

/// `e` is drawn in the second master alone, `c` in both.
#[test]
fn a_letter_whose_base_is_not_drawn_yet_gets_the_accent_and_is_named_as_waiting() {
    let mut s = Session::with_document();
    run(&mut s, "font.axes.add", json!({}));
    run(&mut s, "font.master.add", json!({"name": "Bold"}));
    let ids: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
    let first = s.font().unwrap().master_label(&s.font().unwrap().masters[0]).to_string();
    run(&mut s, "glyph.newGlyph", json!({"name": "acutecomb", "unicodes": [0x301]}));
    let draw = |s: &mut Session, glyph: &str, id: &str, x: f64, y: f64| {
        run(s, "path.addRectangle", json!({"glyph": glyph, "layer": id, "x": x, "y": y, "width": 400, "height": 500}));
    };
    for id in &ids {
        draw(&mut s, "acutecomb", id, 90.0, 560.0);
        draw(&mut s, "c", id, 50.0, 0.0);
    }
    draw(&mut s, "e", &ids[1], 50.0, 0.0);
    let waits = format!("it waits for the drawing of `e` ({first})");
    let places = run(&mut s, "glyph.markPlaces", json!({"mark": "acutecomb"}));
    let told = |glyph: &str| places["letters"].as_array().unwrap().iter().find(|l| l["glyph"] == glyph).unwrap()["waits"].clone();
    assert_eq!((told("eacute"), told("cacute")), (json!(waits), Value::Null), "{places}");
    let out = run(&mut s, "glyph.addMark", json!({"mark": "acutecomb", "glyphs": ["eacute", "cacute"]}));
    assert_eq!(out["added"], json!(["eacute", "cacute"]), "{out}");
    assert_eq!(out["waiting"], json!([{"glyph": "eacute", "reason": waits}]), "{out}");
    let accent = |s: &Session| parts(s, "eacute", &ids[0])[1].clone();
    let before = accent(&s);
    draw(&mut s, "e", &ids[0], 50.0, 0.0);
    assert_ne!(accent(&s), before, "it goes on the anchor with the first outline");
    assert_eq!(accent(&s), parts(&s, "cacute", &ids[0])[1], "as on a letter of the same drawing");
}

/// `onto`: the glyphs of the font that become the letter with the mark, whether or not the font has the letter.
#[test]
fn a_letter_names_the_glyphs_the_mark_goes_onto() {
    let mut s = Session::with_document();
    for (name, code) in
        [("acutecomb", 0x301), ("circumflexcomb", 0x302), ("ringcomb", 0x30A), ("dotbelowcomb", 0x323), ("Acircumflex", 0xC2), ("Kacute", 0x1E30)]
    {
        run(&mut s, "glyph.newGlyph", json!({"name": name, "unicodes": [code]}));
    }
    if s.font().unwrap().glyph("idotless").is_none() {
        run(&mut s, "glyph.newGlyph", json!({"name": "idotless", "unicodes": [0x131]}));
    }
    for (mark, letter, onto) in [
        ("acutecomb", "Kacute", json!(["K"])),
        ("acutecomb", "Aacute", json!(["A"])),
        ("ringcomb", "Aring", json!(["A"])),
        // Another way to write Aring.
        ("ringcomb", "angstrom", Value::Null),
        ("acutecomb", "iacute", json!(["i", "idotless"])),
        ("acutecomb", "Acircumflexacute", json!(["Acircumflex"])),
        ("dotbelowcomb", "Acircumflexdotbelow", json!(["Acircumflex"])),
        // The acute stands on the circumflex.
        ("circumflexcomb", "Acircumflexacute", Value::Null),
    ] {
        let out = run(&mut s, "glyph.markPlaces", json!({"mark": mark}));
        let entry = out["letters"].as_array().unwrap().iter().find(|l| l["glyph"] == letter).unwrap_or_else(|| panic!("{letter} not listed"));
        assert_eq!(entry["onto"], onto, "{mark} on {letter}");
    }

    // A second glyph with the character is not the one the letter is built of, and glyphs without characters go by their names.
    run(&mut s, "glyph.newGlyph", json!({"name": "K.alt"}));
    run(&mut s, "glyph.newGlyph", json!({"name": "Acircumflexacute"}));
    s.edit("characters", |font| {
        font.glyph_mut("K.alt")?.unicodes = vec![0x4B];
        font.glyph_mut("Acircumflex")?.unicodes.clear();
        font.glyph_mut("Acircumflexacute")?.unicodes.clear();
        Ok(())
    })
    .unwrap();
    let out = run(&mut s, "glyph.markPlaces", json!({"mark": "acutecomb"}));
    for (letter, onto) in [("Kacute", "K"), ("Acircumflexacute", "Acircumflex")] {
        let entry = out["letters"].as_array().unwrap().iter().find(|l| l["glyph"] == letter).unwrap();
        assert_eq!(entry["onto"], json!([onto]), "{letter}");
    }
}

/// Two masters, and an acute with `top` but no `_top` that `eacute` has at no distance from its `e`, in the masters
/// `placed_in` names; `eacute` is drawn in the others. `cacute` holds its letter alone.
fn loose_acute(placed_in: &[usize]) -> (Session, [String; 2]) {
    let mut s = Session::with_document();
    run(&mut s, "font.axes.add", json!({}));
    run(&mut s, "font.master.add", json!({"name": "Bold"}));
    let ids: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
    for (name, code) in [("acutecomb", 0x301), ("cacute", 0x107), ("eacute", 0xE9)] {
        run(&mut s, "glyph.newGlyph", json!({"name": name, "unicodes": [code]}));
    }
    for id in &ids {
        for name in ["c", "e"] {
            run(&mut s, "path.addRectangle", json!({"glyph": name, "layer": id, "x": 50, "y": 0, "width": 400, "height": 500}));
        }
        run(&mut s, "path.addRectangle", json!({"glyph": "acutecomb", "layer": id, "x": 150, "y": 560, "width": 100, "height": 120}));
    }
    s.edit("fixture", |f| {
        for (name, anchor, x, y) in [("c", "top", 250.0, 500.0), ("e", "top", 250.0, 500.0), ("acutecomb", "top", 200.0, 700.0)] {
            for layer in f.glyph_mut(name).unwrap().layers.iter_mut() {
                layer.anchors.push(Anchor::new(anchor, x, y));
            }
        }
        set_parts(f, "cacute", &["c"]);
        for (i, layer) in f.glyph_mut("eacute").unwrap().layers.iter_mut().enumerate() {
            if placed_in.contains(&i) {
                layer.shapes = ["e", "acutecomb"].iter().map(|n| Shape::Component(Component::new(*n, 0.0, 0.0))).collect();
            }
        }
        Ok(())
    })
    .unwrap();
    for (i, id) in ids.iter().enumerate() {
        if !placed_in.contains(&i) {
            run(&mut s, "path.addRectangle", json!({"glyph": "eacute", "layer": id, "x": 50, "y": 0, "width": 400, "height": 700}));
        }
    }
    (s, [ids[0].clone(), ids[1].clone()])
}

#[test]
fn an_accent_that_would_stand_beside_its_letters_is_not_given() {
    let (mut s, _) = loose_acute(&[1]);
    let before = s.font().unwrap().clone();
    let places = run(&mut s, "glyph.markPlaces", json!({"mark": "acutecomb"}));
    let cacute = places["letters"].as_array().unwrap().iter().find(|l| l["glyph"] == "cacute").unwrap().clone();
    assert_eq!(cacute["group"], "notPossible", "{cacute}");
    assert!(cacute["reason"].as_str().unwrap().contains("would change `eacute`"), "{cacute}");
    for params in [json!({"mark": "acutecomb"}), json!({"mark": "acutecomb", "glyphs": ["cacute"]})] {
        let out = run(&mut s, "glyph.addMark", params);
        assert_eq!((&out["added"], &out["changed"]), (&json!([]), &json!([])), "{out}");
        assert!(out["skipped"].as_array().unwrap().iter().any(|l| l["glyph"] == "cacute"), "{out}");
        assert_eq!(s.font().unwrap(), &before);
    }
}

#[test]
fn an_accent_without_its_anchor_goes_where_other_letters_have_it() {
    let (mut s, ids) = loose_acute(&[0, 1]);
    let out = run(&mut s, "glyph.addMark", json!({"mark": "acutecomb", "glyphs": ["cacute"]}));
    assert_eq!(out["changed"], json!(["cacute"]), "{out}");
    for id in &ids {
        assert_eq!(parts(&s, "cacute", id), [("c".to_string(), 0.0, 0.0), ("acutecomb".to_string(), 0.0, 0.0)]);
    }
}

/// What `eacute` holds in one master before it is given `acutecomb`.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Holds {
    Nothing,
    /// Its letter, moved to the side by hand by this much.
    Letter(f64),
    /// Its letter with another form of the accent.
    Form,
}

/// What says where the accent goes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Says {
    Anchors,
    /// Another letter made of the same two, which has the accent placed by hand.
    Letter,
    /// Nothing, and the accent is locked, so that it gets no anchor.
    Nothing,
}

const WIDTHS: [f64; 2] = [600.0, 640.0];

/// Two masters with an `e`, an accent that has a width of its own, another form of it that attaches by an anchor, and an
/// `eacute` that holds `holds` in each.
fn accent_font(holds: [Holds; 2], says: Says) -> (Session, [String; 2]) {
    let mut s = Session::with_document();
    run(&mut s, "font.axes.add", json!({}));
    run(&mut s, "font.master.add", json!({"name": "Bold"}));
    let ids: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
    for (name, unicodes) in [("acutecomb", vec![0x301]), ("acutecomb.001", vec![]), ("eacute", vec![0xE9]), ("eacute.ss01", vec![])] {
        run(&mut s, "glyph.newGlyph", json!({"name": name, "unicodes": unicodes}));
    }
    for id in &ids {
        run(&mut s, "path.addRectangle", json!({"glyph": "e", "layer": id, "x": 50, "y": 0, "width": 400, "height": 500}));
        for name in ["acutecomb", "acutecomb.001"] {
            run(&mut s, "path.addRectangle", json!({"glyph": name, "layer": id, "x": 150, "y": 560, "width": 100, "height": 120}));
        }
    }
    s.edit("fixture", |f| {
        for i in 0..2 {
            let wider = 20.0 * i as f64;
            let mut set = |name: &str, width: f64, anchors: Vec<Anchor>, shapes: Option<Vec<Shape>>| {
                let mut glyph = f.glyph_mut(name).unwrap();
                let layer = &mut glyph.layers[i];
                (layer.width, layer.anchors) = (width, anchors);
                if let Some(shapes) = shapes {
                    layer.shapes = shapes;
                }
            };
            let part = |name: &str, x: f64, y: f64, by_hand: bool| {
                let mut c = Component::new(name, x, y);
                if by_hand {
                    c.info.alignment = Alignment::Disabled;
                }
                Shape::Component(c)
            };
            set("e", WIDTHS[i], vec![Anchor::new("top", 250.0 + wider, 500.0 + wider)], None);
            let own = if says == Says::Anchors { vec![Anchor::new("_top", 200.0, 490.0)] } else { Vec::new() };
            set("acutecomb", 300.0, own, None);
            set("acutecomb.001", 310.0, vec![Anchor::new("_top", 205.0, 500.0)], None);
            let shapes = match holds[i] {
                Holds::Nothing => Vec::new(),
                Holds::Letter(by) => vec![part("e", by, 0.0, by != 0.0)],
                Holds::Form => vec![part("e", 0.0, 0.0, false), part("acutecomb.001", 45.0 + wider, wider, false)],
            };
            set("eacute", if shapes.is_empty() { 500.0 } else { WIDTHS[i] }, Vec::new(), Some(shapes));
            if says == Says::Letter {
                let shapes = vec![part("e", 0.0, 0.0, true), part("acutecomb", 70.0 + wider, 5.0 + wider, true)];
                set("eacute.ss01", WIDTHS[i], Vec::new(), Some(shapes));
            }
        }
        Ok(())
    })
    .unwrap();
    if says == Says::Nothing {
        run(&mut s, "glyph.toggleLocked", json!({"glyphs": ["acutecomb"], "locked": true}));
    }
    (s, [ids[0].clone(), ids[1].clone()])
}

/// Every master ends with the accent on its anchor, or from its letter as another letter has it, and with the width of the
/// letter alone; where nothing says a place the letter stays as it was.
#[test]
fn the_accent_stands_on_its_letter_in_every_master_or_is_not_given() {
    let all = [Holds::Nothing, Holds::Letter(0.0), Holds::Letter(30.0), Holds::Form];
    for says in [Says::Anchors, Says::Letter, Says::Nothing] {
        for (first, second) in all.iter().flat_map(|a| all.iter().map(move |b| (*a, *b))) {
            let holds = [first, second];
            let case = format!("{holds:?} by {says:?}");
            let (mut s, ids) = accent_font(holds, says);
            let before = s.font().unwrap().clone();
            let out = run(&mut s, "glyph.addMark", json!({"mark": "acutecomb", "glyphs": ["eacute"]}));
            if says == Says::Nothing {
                assert_eq!(names(&out["skipped"]), ["eacute"], "{case}: {out}");
                assert!(out["skipped"][0]["reason"].as_str().unwrap().contains("is locked"), "{case}: {out}");
                assert_eq!(s.font().unwrap(), &before, "{case}");
                continue;
            }
            assert_eq!(out["changed"], json!(["eacute"]), "{case}: {out}");
            for i in 0..2 {
                let wider = 20.0 * i as f64;
                let by = if let Holds::Letter(by) = holds[i] { by } else { 0.0 };
                let (x, y) = if says == Says::Anchors { (50.0 + wider, 10.0 + wider) } else { (70.0 + wider, 5.0 + wider) };
                let wanted = [("e".to_string(), by, 0.0), ("acutecomb".to_string(), x + by, y)];
                assert_eq!(parts(&s, "eacute", &ids[i]), wanted, "{case}, master {i}");
                assert_eq!(s.font().unwrap().glyph("eacute").unwrap().layers[i].width, WIDTHS[i], "{case}, master {i}");
            }
        }
    }
}

/// The letters of `skipped`, each of which comes with a reason.
fn names(list: &Value) -> Vec<&str> {
    list.as_array().unwrap().iter().map(|v| v["glyph"].as_str().unwrap()).collect()
}

#[test]
fn a_form_placed_by_hand_keeps_its_place_when_it_is_exchanged() {
    for says in [Says::Anchors, Says::Letter, Says::Nothing] {
        let (mut s, ids) = accent_font([Holds::Form; 2], says);
        run(&mut s, "component.disableAutomaticAlignment", json!({"glyph": "eacute", "layer": ids[1], "components": [1]}));
        run(&mut s, "component.move", json!({"glyph": "eacute", "layer": ids[1], "components": [1], "dx": 31, "dy": 9}));
        let by_hand = parts(&s, "eacute", &ids[1])[1].clone();
        let out = run(&mut s, "glyph.addMark", json!({"mark": "acutecomb", "glyphs": ["eacute"]}));
        if says == Says::Nothing {
            assert_eq!(out["changed"], json!([]), "the first master has it aligned: {out}");
            continue;
        }
        assert_eq!(parts(&s, "eacute", &ids[1])[1], ("acutecomb".to_string(), by_hand.1, by_hand.2), "{says:?}");
        assert_eq!(s.font().unwrap().glyph("eacute").unwrap().layers[1].width, WIDTHS[1], "{says:?}");
    }
}

/// The form that is exchanged has no anchor and is drawn over its letter at the origin. The new one is drawn elsewhere, and goes
/// on its own anchor.
#[test]
fn a_form_drawn_in_its_place_gives_way_to_one_on_its_anchor() {
    let (mut s, ids) = accent_font([Holds::Form; 2], Says::Anchors);
    s.edit("a loose form", |f| {
        for layer in f.glyph_mut("acutecomb.001").unwrap().layers.iter_mut() {
            layer.anchors.clear();
        }
        set_parts(f, "eacute", &["e", "acutecomb.001"]);
        Ok(())
    })
    .unwrap();
    let out = run(&mut s, "glyph.addMark", json!({"mark": "acutecomb", "glyphs": ["eacute"]}));
    assert_eq!(out["changed"], json!(["eacute"]), "{out}");
    for (i, id) in ids.iter().enumerate() {
        let wider = 20.0 * i as f64;
        assert_eq!(parts(&s, "eacute", id)[1], ("acutecomb".to_string(), 50.0 + wider, 10.0 + wider), "{id}");
    }
}

/// A letter with two marks that holds the one the recipe has last: the first one goes under it on another side, and is
/// refused on the same.
#[test]
fn a_mark_goes_under_one_that_is_there_only_on_another_side() {
    let mut s = Session::with_document();
    let marks = [("dieresiscomb", 0x308, 560), ("macroncomb", 0x304, 570), ("dotaccentcomb", 0x307, 580), ("dotbelowcomb", 0x323, -200)];
    for (name, code, y) in marks {
        run(&mut s, "glyph.newGlyph", json!({"name": name, "unicodes": [code]}));
        run(&mut s, "path.addRectangle", json!({"glyph": name, "x": 150, "y": y, "width": 100, "height": 90}));
    }
    for (name, code) in [("udieresismacron", 0x1D6), ("sdotbelowdotaccent", 0x1E69)] {
        run(&mut s, "glyph.newGlyph", json!({"name": name, "unicodes": [code]}));
    }
    for name in ["u", "s"] {
        run(&mut s, "path.addRectangle", json!({"glyph": name, "x": 50, "y": 0, "width": 400, "height": 500}));
    }
    s.edit("fixture", |f| {
        for name in ["u", "s"] {
            let mut glyph = f.glyph_mut(name).unwrap();
            glyph.layers[0].anchors = vec![Anchor::new("top", 250.0, 500.0), Anchor::new("bottom", 260.0, 0.0)];
        }
        for (name, code, y) in marks {
            let y = f64::from(y);
            let anchors = match code {
                0x323 => vec![Anchor::new("_bottom", 200.0, 0.0), Anchor::new("bottom", 200.0, y)],
                _ => vec![Anchor::new("_top", 200.0, 500.0), Anchor::new("top", 200.0, y + 100.0)],
            };
            f.glyph_mut(name).unwrap().layers[0].anchors = anchors;
        }
        for (name, held) in [("udieresismacron", ["u", "macroncomb"]), ("sdotbelowdotaccent", ["s", "dotaccentcomb"])] {
            let shapes = [(held[0], 0.0), (held[1], 50.0)].map(|(part, x)| Shape::Component(Component::new(part, x, 0.0)));
            f.glyph_mut(name).unwrap().layers[0].shapes = shapes.to_vec();
        }
        Ok(())
    })
    .unwrap();
    let id = s.font().unwrap().masters[0].id.clone();
    let out = run(&mut s, "glyph.addMark", json!({"mark": "dieresiscomb", "glyphs": ["udieresismacron"]}));
    assert!(out["skipped"][0]["reason"].as_str().unwrap().contains("`macroncomb` is on it already"), "{out}");
    assert_eq!(held(&s, "udieresismacron", &id), ["u", "macroncomb"]);
    let out = run(&mut s, "glyph.addMark", json!({"mark": "dotbelowcomb", "glyphs": ["sdotbelowdotaccent"]}));
    assert_eq!(out["changed"], json!(["sdotbelowdotaccent"]), "{out}");
    let wanted = [("s", 0.0, 0.0), ("dotbelowcomb", 60.0, 0.0), ("dotaccentcomb", 50.0, 0.0)].map(|(part, x, y)| (part.to_string(), x, y));
    assert_eq!(parts(&s, "sdotbelowdotaccent", &id), wanted);
}

/// Changes the components of `glyph` in every master: `with(layer, shape, component)`.
fn each_part(f: &mut Font, glyph: &str, with: impl Fn(usize, usize, &mut Component)) {
    for (i, layer) in f.glyph_mut(glyph).unwrap().layers.iter_mut().enumerate() {
        for (k, shape) in layer.shapes.iter_mut().enumerate() {
            if let Shape::Component(c) = shape {
                with(i, k, c);
            }
        }
    }
}

fn anchor(f: &mut Font, glyph: &str, name: &str, x: f64, y: f64) {
    for layer in f.glyph_mut(glyph).unwrap().layers.iter_mut() {
        layer.anchors.push(Anchor::new(name, x, y));
    }
}

#[test]
fn a_letter_off_its_aligned_place_gets_the_accent_where_it_stands() {
    for (says, x, y) in [(Says::Anchors, 80.0, 10.0), (Says::Letter, 100.0, 5.0)] {
        let (mut s, ids) = accent_font([Holds::Letter(0.0); 2], says);
        s.edit("no alignment", |f| {
            std::sync::Arc::make_mut(&mut f.info).settings.disables_automatic_alignment = Some(true);
            each_part(f, "eacute", |_, _, c| c.transform = Component::new("e", 30.0, 0.0).transform);
            Ok(())
        })
        .unwrap();
        let out = run(&mut s, "glyph.addMark", json!({"mark": "acutecomb", "glyphs": ["eacute"]}));
        assert_eq!(out["changed"], json!(["eacute"]), "{says:?}: {out}");
        for (id, wider) in ids.iter().zip([0.0, 20.0]) {
            let wanted = [("e".to_string(), 30.0, 0.0), ("acutecomb".to_string(), x + wider, y + wider)];
            assert_eq!(parts(&s, "eacute", id), wanted, "{says:?}");
        }
    }
}

/// `e` gets its `top` for the master that lacks the accent; the accent of the first one, placed by hand where nothing held
/// it, stays there.
#[test]
fn an_accent_that_is_there_stays_when_its_letter_gets_an_anchor() {
    for (form, second) in [("acutecomb", &["e"][..]), ("acutecomb.001", &["e", "acutecomb.001"][..])] {
        let (mut s, ids) = accent_font([Holds::Letter(0.0); 2], Says::Anchors);
        s.edit("by hand", |f| {
            for (i, names) in [&["e", form][..], second].into_iter().enumerate() {
                f.glyph_mut("e").unwrap().layers[i].anchors.clear();
                let place = |(k, name): (usize, &&str)| Shape::Component(Component::new(*name, 40.0 * k as f64, 20.0 * k as f64));
                f.glyph_mut("eacute").unwrap().layers[i].shapes = names.iter().enumerate().map(place).collect();
            }
            Ok(())
        })
        .unwrap();
        let width = s.font().unwrap().glyph("eacute").unwrap().layers[0].width;
        let out = run(&mut s, "glyph.addMark", json!({"mark": "acutecomb", "glyphs": ["eacute"]}));
        assert_eq!(out["changed"], json!(["eacute"]), "{form}: {out}");
        let by_hand = [("e".to_string(), 0.0, 0.0), ("acutecomb".to_string(), 40.0, 20.0)];
        assert_eq!(parts(&s, "eacute", &ids[0]), by_hand, "{form}");
        assert_eq!(s.font().unwrap().glyph("eacute").unwrap().layers[0].width, width, "{form}");
        if second.len() > 1 {
            assert_eq!(parts(&s, "eacute", &ids[1]), by_hand, "{form}");
        } else {
            assert_ne!(parts(&s, "eacute", &ids[1])[1], ("acutecomb".to_string(), 0.0, 0.0), "on the new anchor");
        }
    }
}

/// `e` has no drawing, and would not get what the accent attaches by with its first outline.
#[test]
fn an_accent_does_not_wait_for_an_anchor_that_will_not_come() {
    for (of_letter, of_mark) in [(Some("bottom"), "_top"), (None, "_aboveLC")] {
        let mut s = Session::with_document();
        run(&mut s, "glyph.newGlyph", json!({"name": "acutecomb", "unicodes": [0x301]}));
        run(&mut s, "path.addRectangle", json!({"glyph": "acutecomb", "x": 150, "y": 560, "width": 100, "height": 120}));
        s.edit("fixture", |f| {
            f.glyph_mut("acutecomb").unwrap().layers[0].anchors.clear();
            anchor(f, "acutecomb", of_mark, 200.0, 500.0);
            if let Some(name) = of_letter {
                anchor(f, "e", name, 250.0, 0.0);
            }
            Ok(())
        })
        .unwrap();
        let before = s.font().unwrap().clone();
        let out = run(&mut s, "glyph.addMark", json!({"mark": "acutecomb", "glyphs": ["eacute"]}));
        assert_eq!((names(&out["skipped"]), &out["waiting"]), (vec!["eacute"], &json!([])), "{of_mark}: {out}");
        assert_eq!(s.font().unwrap(), &before);
    }
}

#[test]
fn a_mirrored_accent_is_not_put_where_other_letters_have_an_upright_one() {
    let (mut s, _) = accent_font([Holds::Form; 2], Says::Letter);
    s.edit("mirrored", |f| {
        each_part(f, "eacute", |_, k, c| {
            if k == 1 {
                c.transform = Transform::Matrix([-1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
            }
        });
        Ok(())
    })
    .unwrap();
    let before = s.font().unwrap().clone();
    let out = run(&mut s, "glyph.addMark", json!({"mark": "acutecomb", "glyphs": ["eacute"]}));
    assert_eq!(names(&out["skipped"]), ["eacute"], "{out}");
    assert_eq!(s.font().unwrap(), &before);
}

/// `zz` is `eacute` with a `hat` on the `top` it has: that of `e`, or of the accent on it.
#[test]
fn a_glyph_built_with_the_letter_keeps_its_hold_or_stands_on_the_new_accent() {
    // (what eacute holds, the form that has a `top`, whether it is given, the height of the hat after)
    let table = [
        (Holds::Form, "acutecomb.001", false, 700.0),
        (Holds::Form, "acutecomb", true, 690.0),
        (Holds::Letter(0.0), "acutecomb", true, 690.0),
        (Holds::Letter(0.0), "acutecomb.001", true, 500.0),
    ];
    for (holds, with_top, given, y) in table {
        let (mut s, ids) = accent_font([holds; 2], Says::Anchors);
        s.edit("nested", |f| {
            for name in ["hat", "zz"] {
                f.add_glyph(name, Vec::new(), 600.0).unwrap();
            }
            anchor(f, "hat", "_top", 0.0, 0.0);
            anchor(f, with_top, "top", 200.0, if with_top == "acutecomb" { 680.0 } else { 700.0 });
            set_parts(f, "zz", &["eacute", "hat"]);
            for id in &ids {
                let aligned = glyphcraft_engine::components::align::align_layer(f, &GlyphData::new().unwrap(), "zz", id).unwrap().unwrap();
                *f.glyph_mut("zz").unwrap().layer_mut(id).unwrap() = aligned;
            }
            Ok(())
        })
        .unwrap();
        let out = run(&mut s, "glyph.addMark", json!({"mark": "acutecomb", "glyphs": ["eacute"]}));
        assert_eq!(names(&out["skipped"]).is_empty(), given, "{holds:?} {with_top}: {out}");
        assert_eq!(parts(&s, "zz", &ids[0])[1].2, y, "{holds:?} {with_top}: {out}");
        if !given {
            let reason = out["skipped"][0]["reason"].as_str().unwrap();
            assert!(reason.contains("`hat` in `zz`") && reason.contains("of `e` instead"), "{reason}");
        }
    }
}

/// The macron stands on the other form of the dieresis; the plain one has no `top` and would let it fall onto the letter.
#[test]
fn a_form_that_does_not_hold_the_mark_over_it_is_not_given() {
    let mut s = Session::with_document();
    for (name, unicodes) in
        [("dieresiscomb", vec![0x308]), ("dieresiscomb.alt", vec![]), ("macroncomb", vec![0x304]), ("udieresismacron", vec![0x1D6])]
    {
        run(&mut s, "glyph.newGlyph", json!({"name": name, "unicodes": unicodes}));
    }
    for (name, y, height) in [("u", 0, 500), ("dieresiscomb", 560, 90), ("dieresiscomb.alt", 560, 90), ("macroncomb", 560, 60)] {
        run(&mut s, "path.addRectangle", json!({"glyph": name, "x": 150, "y": y, "width": 100, "height": height}));
    }
    s.edit("fixture", |f| {
        for name in ["u", "dieresiscomb", "dieresiscomb.alt", "macroncomb"] {
            f.glyph_mut(name).unwrap().layers[0].anchors.clear();
            anchor(f, name, if name == "u" { "top" } else { "_top" }, 200.0, 500.0);
        }
        anchor(f, "dieresiscomb.alt", "top", 200.0, 660.0);
        set_parts(f, "udieresismacron", &["u", "dieresiscomb.alt", "macroncomb"]);
        Ok(())
    })
    .unwrap();
    let before = s.font().unwrap().clone();
    let out = run(&mut s, "glyph.addMark", json!({"mark": "dieresiscomb", "glyphs": ["udieresismacron"]}));
    assert!(out["skipped"][0]["reason"].as_str().unwrap().contains("`macroncomb` would stand on `top` of `u` instead"), "{out}");
    assert_eq!(s.font().unwrap(), &before);
}

/// The width `eacute` and its like are stored at, where alignment has 600.
const STORED: f64 = 620.0;

/// `eacute` and `cacute` hold their letter alone in the first master and have the accent in the second, `cacute` there at a
/// width of its own. The accent has no anchor yet.
#[test]
fn a_width_stays_when_another_letter_of_the_command_brings_the_anchor() {
    for glyphs in [["eacute", "cacute"], ["cacute", "eacute"]] {
        let (mut s, ids) = accent_font([Holds::Letter(0.0); 2], Says::Anchors);
        run(&mut s, "glyph.newGlyph", json!({"name": "cacute", "unicodes": [0x107]}));
        for id in &ids {
            run(&mut s, "path.addRectangle", json!({"glyph": "c", "layer": id, "x": 50, "y": 0, "width": 400, "height": 500}));
        }
        s.edit("fixture", |f| {
            for layer in f.glyph_mut("acutecomb").unwrap().layers.iter_mut() {
                layer.anchors.clear();
            }
            for (i, layer) in f.glyph_mut("c").unwrap().layers.iter_mut().enumerate() {
                (layer.width, layer.anchors) = (WIDTHS[i], vec![Anchor::new("top", 250.0, 500.0)]);
            }
            for (i, layer) in f.glyph_mut("cacute").unwrap().layers.iter_mut().enumerate() {
                let names = if i == 0 { &["c"][..] } else { &["c", "acutecomb"][..] };
                layer.shapes = names.iter().map(|n| Shape::Component(Component::new(*n, 0.0, 0.0))).collect();
                layer.width = if i == 0 { WIDTHS[0] } else { STORED };
            }
            Ok(())
        })
        .unwrap();
        // As a file has it: the edit above aligned nothing that the stored width does not say.
        let mut font = s.font().unwrap().clone();
        font.glyph_mut("cacute").unwrap().layers[1].width = STORED;
        let mut s = Session::new();
        s.add_document(font, None).unwrap();
        let out = run(&mut s, "glyph.addMark", json!({"mark": "acutecomb", "glyphs": glyphs}));
        assert_eq!(s.font().unwrap().glyph("cacute").unwrap().layers[1].width, STORED, "{glyphs:?}: {out}");
        assert!(out["changed"].as_array().unwrap().contains(&json!("eacute")), "{glyphs:?}: {out}");
    }
}

/// The second master of `eacute` is an automatic layer, which its recipe builds anew after every change.
#[test]
fn an_automatic_layer_gets_no_accent_its_recipe_does_not_have() {
    for (holds, recipe, given) in [
        (Holds::Letter(0.0), "e", false),
        (Holds::Form, "e+acutecomb.001", false),
        (Holds::Form, "e+acutecomb", true),
        (Holds::Nothing, "e+acutecomb", true),
    ] {
        let (s, ids) = accent_font([holds; 2], Says::Anchors);
        let mut font = s.font().unwrap().clone();
        set_layer_recipe(&mut font.glyph_mut("eacute").unwrap().layers[1], Some(recipe));
        let mut s = Session::new();
        s.add_document(font.clone(), None).unwrap();
        let out = run(&mut s, "glyph.addMark", json!({"mark": "acutecomb", "glyphs": ["eacute"]}));
        assert_eq!(names(&out["skipped"]).is_empty(), given, "{recipe}: {out}");
        if given {
            assert_eq!(held(&s, "eacute", &ids[1]), ["e", "acutecomb"], "{recipe}");
        } else {
            assert!(out["skipped"][0]["reason"].as_str().unwrap().contains("recipe"), "{out}");
            assert_eq!(s.font().unwrap(), &font, "{recipe}");
        }
    }
}

/// `e.alt` is `e` alone, stored at another width than alignment has. `e` lacks the anchor the accent needs.
#[test]
fn a_letter_gets_no_anchor_that_would_change_another_glyph() {
    for (width, given) in [(STORED, false), (WIDTHS[0], true)] {
        let (mut s, _) = accent_font([Holds::Letter(0.0); 2], Says::Anchors);
        run(&mut s, "glyph.newGlyph", json!({"name": "e.alt", "unicodes": []}));
        let mut font = s.font().unwrap().clone();
        for layer in font.glyph_mut("e").unwrap().layers.iter_mut() {
            layer.anchors.clear();
        }
        for (i, layer) in font.glyph_mut("e.alt").unwrap().layers.iter_mut().enumerate() {
            layer.shapes = vec![Shape::Component(Component::new("e", 0.0, 0.0))];
            layer.width = if i == 0 { width } else { WIDTHS[1] };
        }
        let mut s = Session::new();
        s.add_document(font.clone(), None).unwrap();
        let out = run(&mut s, "glyph.addMark", json!({"mark": "acutecomb", "glyphs": ["eacute"]}));
        assert_eq!(names(&out["skipped"]).is_empty(), given, "{width}: {out}");
        assert_eq!(s.font().unwrap().glyph("e.alt"), font.glyph("e.alt"), "{width}: {out}");
        if !given {
            assert!(out["skipped"][0]["reason"].as_str().unwrap().contains("`e.alt`"), "{out}");
            assert_eq!(s.font().unwrap(), &font);
        }
    }
}

/// `c_e_acutecomb` has two letters under the accent and an empty layer halfway between the masters, whose letters are as
/// wide there as halfway between theirs.
#[test]
fn an_empty_layer_between_the_masters_gets_the_letters_side_by_side() {
    let (mut s, ids) = accent_font([Holds::Nothing; 2], Says::Anchors);
    run(&mut s, "glyph.newGlyph", json!({"name": "c_e_acutecomb", "unicodes": []}));
    let mut font = s.font().unwrap().clone();
    for (master, at) in std::sync::Arc::make_mut(&mut font.masters).iter_mut().zip([100.0, 900.0]) {
        master.location = PerAxis::as_read(vec![at]);
    }
    let of_e = font.glyph("e").unwrap().layers.clone();
    for (layer, from) in font.glyph_mut("c").unwrap().layers.iter_mut().zip(of_e) {
        (layer.width, layer.shapes, layer.anchors) = (from.width, from.shapes, from.anchors);
    }
    let mut between = Layer::new(ids[0].as_str(), 500.0);
    between.id = "between".to_string();
    between.info.attrs.coordinates = PerAxis::as_read(vec![Some(500.0)]);
    font.glyph_mut("c_e_acutecomb").unwrap().layers.push(between);
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    let out = run(&mut s, "glyph.addMark", json!({"mark": "acutecomb", "glyphs": ["c_e_acutecomb"]}));
    assert_eq!(out["changed"], json!(["c_e_acutecomb"]), "{out}");
    for (id, width, x, y) in [(ids[0].as_str(), 600.0, 50.0, 10.0), ("between", 620.0, 60.0, 20.0), (ids[1].as_str(), 640.0, 70.0, 30.0)] {
        let wanted = [("c", 0.0, 0.0), ("e", width, 0.0), ("acutecomb", width + x, y)].map(|(part, x, y)| (part.to_string(), x, y));
        assert_eq!(parts(&s, "c_e_acutecomb", id), wanted, "{id}: {out}");
        let glyph = s.font().unwrap().glyph("c_e_acutecomb").unwrap();
        assert_eq!(glyph.layers.iter().find(|l| l.id == id).unwrap().width, 2.0 * width, "{id}");
    }
}

/// Puts the parts of `glyphs` where alignment has them, one glyph after the other.
fn align(f: &mut Font, glyphs: &[&str], ids: &[String]) {
    for (glyph, id) in glyphs.iter().flat_map(|glyph| ids.iter().map(move |id| (glyph, id))) {
        if let Some(aligned) = glyphcraft_engine::components::align::align_layer(f, &GlyphData::new().unwrap(), glyph, id).unwrap() {
            *f.glyph_mut(glyph).unwrap().layer_mut(id).unwrap() = aligned;
        }
    }
}

/// The `flag` stands on the other form of the accent. Without it the flag stays where it is, so nothing of its glyph changes.
#[test]
fn an_accent_is_not_given_where_a_part_would_lose_its_anchor_without_moving() {
    for on in ["eacute", "between"] {
        let (mut s, ids) = accent_font([Holds::Form; 2], Says::Anchors);
        s.edit("nested", |f| {
            for name in ["flag", "between", "zz"] {
                f.add_glyph(name, Vec::new(), 600.0).unwrap();
            }
            anchor(f, "flag", "_topright", 0.0, 0.0);
            anchor(f, "acutecomb.001", "topright", 300.0, 700.0);
            set_parts(f, "between", &["eacute"]);
            set_parts(f, "zz", &[on, "flag"]);
            align(f, &["between", "zz"], &ids);
            Ok(())
        })
        .unwrap();
        let before = s.font().unwrap().clone();
        let out = run(&mut s, "glyph.addMark", json!({"mark": "acutecomb", "glyphs": ["eacute"]}));
        assert_eq!(out["changed"], json!([]), "{on}: {out}");
        assert!(out["skipped"][0]["reason"].as_str().unwrap().contains("`flag` in `zz`"), "{on}: {out}");
        assert_eq!(s.font().unwrap(), &before, "{on}");
    }
}

/// In the first master `eacute` is empty and `uacute` is not. The `flag`, which stood on nothing there, would find an anchor on
/// the accent that `uacute` gets. `uacute` stands where it
/// stands behind `eacute` with its accent, so nothing else would move.
#[test]
fn a_part_that_stood_on_nothing_goes_only_on_a_letter_that_was_empty() {
    // (what `late` is built of in the first master, which letters are given the accent)
    let table = [(&["uacute", "flag"][..], &["eacute"][..]), (&["eacute", "uacute", "flag"][..], &[][..])];
    for (first, given) in table {
        let (mut s, ids) = accent_font([Holds::Nothing; 2], Says::Anchors);
        s.edit("two letters", |f| {
            f.add_glyph("uacute", vec![0xFA], 600.0).unwrap();
            for name in ["flag", "late"] {
                f.add_glyph(name, Vec::new(), 600.0).unwrap();
            }
            let of_e = f.glyph("e").unwrap().layers.clone();
            for (layer, from) in f.glyph_mut("u").unwrap().layers.iter_mut().zip(of_e) {
                (layer.width, layer.shapes, layer.anchors) = (from.width, from.shapes, from.anchors);
            }
            anchor(f, "flag", "_topright", 0.0, 0.0);
            anchor(f, "acutecomb", "topright", 300.0, 690.0);
            let mut hold = |glyph: &str, i: usize, parts: &[&str]| {
                f.glyph_mut(glyph).unwrap().layers[i].shapes = parts.iter().map(|p| Shape::Component(Component::new(*p, 0.0, 0.0))).collect();
            };
            hold("eacute", 1, &["e", "acutecomb"]);
            hold("uacute", 0, &["u", "acutecomb.001"]);
            hold("uacute", 1, &["u", "acutecomb"]);
            hold("late", 0, first);
            hold("late", 1, &["eacute", "flag"]);
            align(f, &["eacute", "uacute", "late"], &ids);
            each_part(f, "late", |i, k, c| {
                if i == 0 && c.glyph == "flag" {
                    c.transform = Component::new("flag", 900.0, 0.0).transform;
                } else if i == 0 && k == 1 {
                    c.transform = Component::new("uacute", WIDTHS[0], 0.0).transform;
                }
            });
            Ok(())
        })
        .unwrap();
        let before = parts(&s, "late", &ids[0]);
        let out = run(&mut s, "glyph.addMark", json!({"mark": "acutecomb", "glyphs": ["eacute", "uacute"]}));
        assert_eq!(out["changed"], json!(given), "{first:?}: {out}");
        assert!(out["skipped"].to_string().contains("`flag` of `late`"), "{first:?}: {out}");
        assert_eq!(parts(&s, "late", &ids[0]), before, "{first:?}: {out}");
    }
}

/// `late` is built with other letters in each master, and the new accent has an anchor for its `flag` that the old form has
/// not. Refusing the letter of one master leaves the fault of the other one; a letter that moves nothing gets the accent. The
/// flag belongs to the letter right before it (`components.marksBelongToPrecedingBase`).
#[test]
fn letters_that_cannot_have_the_accent_do_not_keep_it_from_the_others() {
    // (what `uacute` holds in the second master, what `late` is built of in each, which letters are given the accent)
    let table = [
        (&["u", "acutecomb.001"][..], [&["eacute", "flag"][..], &["uacute", "flag"][..]], &["oacute"][..]),
        (&[][..], [&["uacute", "flag"][..], &["uacute", "eacute", "flag"][..]], &["oacute"][..]),
        // In the second master `uacute`, though empty, stands between `eacute` and the flag.
        (&[][..], [&["uacute", "flag"][..], &["eacute", "uacute", "flag"][..]], &["eacute", "oacute"][..]),
    ];
    for (of_u, late, given) in table {
        let (mut s, ids) = accent_font([Holds::Form; 2], Says::Anchors);
        s.edit("three letters", |f| {
            for (name, code) in [("uacute", vec![0xFA]), ("oacute", vec![0xF3]), ("flag", vec![]), ("late", vec![])] {
                f.add_glyph(name, code, 600.0).unwrap();
            }
            let of_e = f.glyph("e").unwrap().layers.clone();
            for base in ["u", "o"] {
                for (layer, from) in f.glyph_mut(base).unwrap().layers.iter_mut().zip(&of_e) {
                    (layer.width, layer.shapes, layer.anchors) = (from.width, from.shapes.clone(), from.anchors.clone());
                }
            }
            anchor(f, "flag", "_topright", 0.0, 0.0);
            anchor(f, "acutecomb", "topright", 300.0, 690.0);
            let mut hold = |glyph: &str, i: usize, parts: &[&str]| {
                f.glyph_mut(glyph).unwrap().layers[i].shapes = parts.iter().map(|p| Shape::Component(Component::new(*p, 0.0, 0.0))).collect();
            };
            hold("uacute", 0, &["u", "acutecomb.001"]);
            hold("uacute", 1, of_u);
            for (i, parts) in late.into_iter().enumerate() {
                hold("oacute", i, &["o", "acutecomb.001"]);
                hold("late", i, parts);
            }
            align(f, &["uacute", "oacute", "late"], &ids);
            Ok(())
        })
        .unwrap();
        let before = s.font().unwrap().clone();
        let out = run(&mut s, "glyph.addMark", json!({"mark": "acutecomb", "glyphs": ["eacute", "uacute", "oacute"]}));
        assert_eq!(out["changed"], json!(given), "{late:?}: {out}");
        let mut skipped = names(&out["skipped"]);
        skipped.sort_unstable();
        let kept: Vec<&str> = ["eacute", "uacute"].into_iter().filter(|name| !given.contains(name)).collect();
        assert_eq!(skipped, kept, "{late:?}: {out}");
        for name in kept.into_iter().chain(["late"]) {
            assert_eq!(s.font().unwrap().glyph(name), before.glyph(name), "{late:?}, {name}: {out}");
        }
        for name in given {
            assert_eq!(held(&s, name, &ids[1])[1..], ["acutecomb"], "{late:?}, {name}");
        }
    }
}

/// `eacute` has a layer for the first `kept` masters only.
#[test]
fn a_letter_without_a_layer_for_a_master_gets_one_with_the_accent() {
    // (what it holds, with the accent already, `kept`, its group before)
    let table = [
        (Holds::Nothing, false, 0, "missing"),
        (Holds::Nothing, false, 1, "missing"),
        (Holds::Letter(0.0), false, 1, "lacks"),
        (Holds::Letter(0.0), true, 1, "lacks"),
        (Holds::Form, false, 1, "otherAccent"),
    ];
    for (holds, has, kept, group) in table {
        let (mut s, ids) = accent_font([holds; 2], Says::Anchors);
        s.edit("fewer layers", |f| {
            if has {
                set_parts(f, "eacute", &["e", "acutecomb"]);
                align(f, &["eacute"], &ids);
            }
            f.glyph_mut("eacute").unwrap().layers.truncate(kept);
            Ok(())
        })
        .unwrap();
        let case = format!("{holds:?}, {has}, {kept}");
        assert_eq!(entry(&mut s, "acutecomb", "eacute").0, group, "{case}");
        let out = run(&mut s, "glyph.addMark", json!({"mark": "acutecomb", "glyphs": ["eacute"]}));
        assert_eq!(out["changed"], json!(["eacute"]), "{case}: {out}");
        let glyph = s.font().unwrap().glyph("eacute").unwrap().clone();
        for (id, width, x, y) in [(&ids[0], WIDTHS[0], 50.0, 10.0), (&ids[1], WIDTHS[1], 70.0, 30.0)] {
            assert_eq!(glyph.layer(id).map(|l| l.width), Some(width), "{case}: {out}");
            assert_eq!(parts(&s, "eacute", id), [("e".to_string(), 0.0, 0.0), ("acutecomb".to_string(), x, y)], "{case}: {out}");
        }
        assert_eq!(entry(&mut s, "acutecomb", "eacute").0, "has", "{case}");
    }
}

/// Where a part of the letter has no layer for a master, the letter needs none either.
#[test]
fn a_letter_gets_no_layer_for_a_master_its_parts_lack() {
    for lacking in [&["e"][..], &["acutecomb"][..], &["e", "acutecomb"][..]] {
        let (mut s, ids) = accent_font([Holds::Letter(0.0); 2], Says::Anchors);
        s.edit("one master", |f| {
            for name in lacking.iter().copied().chain(["eacute"]) {
                f.glyph_mut(name).unwrap().layers.truncate(1);
            }
            Ok(())
        })
        .unwrap();
        let out = run(&mut s, "glyph.addMark", json!({"mark": "acutecomb", "glyphs": ["eacute"]}));
        assert_eq!(out["changed"], json!(["eacute"]), "{lacking:?}: {out}");
        assert_eq!(s.font().unwrap().glyph("eacute").unwrap().layers.len(), 1, "{lacking:?}");
        assert_eq!(held(&s, "eacute", &ids[0]), ["e", "acutecomb"], "{lacking:?}");
        assert_eq!(entry(&mut s, "acutecomb", "eacute").0, "has", "{lacking:?}");
    }
}

/// `ohorn` gets a `bottom`, and with it an anchor of its own at the `top` it has from `o`: the acute on it stands as before.
#[test]
fn an_anchor_that_becomes_the_parts_own_at_the_same_place_is_the_same_one() {
    let mut s = Session::with_document();
    for (name, code) in
        [("horncomb", 0x31B), ("acutecomb", 0x301), ("dotbelowcomb", 0x323), ("ohorn", 0x1A1), ("ohornacute", 0x1EDB), ("ohorndotbelow", 0x1EE3)]
    {
        run(&mut s, "glyph.newGlyph", json!({"name": name, "unicodes": [code]}));
    }
    let id = s.font().unwrap().masters[0].id.clone();
    for (name, x, y, width, height) in
        [("o", 50, 0, 400, 500), ("horncomb", 0, 400, 80, 120), ("acutecomb", 150, 560, 100, 120), ("dotbelowcomb", 150, -190, 100, 90)]
    {
        run(&mut s, "path.addRectangle", json!({"glyph": name, "layer": id, "x": x, "y": y, "width": width, "height": height}));
    }
    s.edit("fixture", |f| {
        for name in ["o", "horncomb", "acutecomb", "dotbelowcomb"] {
            f.glyph_mut(name).unwrap().layers[0].anchors.clear();
        }
        anchor(f, "o", "top", 250.0, 500.0);
        anchor(f, "o", "topright", 440.0, 480.0);
        anchor(f, "horncomb", "_topright", 0.0, 480.0);
        anchor(f, "acutecomb", "_top", 200.0, 500.0);
        anchor(f, "dotbelowcomb", "_bottom", 200.0, 0.0);
        set_parts(f, "ohorn", &["o", "horncomb"]);
        set_parts(f, "ohornacute", &["ohorn", "acutecomb"]);
        set_parts(f, "ohorndotbelow", &["ohorn"]);
        align(f, &["ohorn", "ohornacute", "ohorndotbelow"], std::slice::from_ref(&id));
        Ok(())
    })
    .unwrap();
    let before = s.font().unwrap().glyph("ohornacute").unwrap().clone();
    let out = run(&mut s, "glyph.addMark", json!({"mark": "dotbelowcomb", "glyphs": ["ohorndotbelow"]}));
    assert_eq!(out["changed"], json!(["ohorndotbelow"]), "{out}");
    let has = |name: &str| s.font().unwrap().glyph("ohorn").unwrap().layers[0].anchors.iter().any(|a| a.name == name);
    assert!(has("bottom") && has("top"), "the font is one that shows it");
    assert_eq!(s.font().unwrap().glyph("ohornacute"), Some(&before));
}
