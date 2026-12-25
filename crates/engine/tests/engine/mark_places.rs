//! `glyph.markPlaces` and `glyph.addMark`: what each known letter is found to hold and what it gets, on a font whose two
//! masters put their anchors in different places.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Anchor, Component, Font, Shape};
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
    assert!(cacute["reason"].as_str().unwrap().contains("`eacute` uses it"), "{cacute}");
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
