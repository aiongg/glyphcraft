//! `glyph.addMark` with `replace`: a letter whose accent is only drawn gets the mark as a component, or keeps its drawing. The two
//! masters are drawn in other sizes, so that a value taken from the wrong one shows.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Alignment, Anchor, Component, Font, Layer, Node, NodeKind, Path, PerAxis, Shape};
use glyphcraft_testkit::snapshot;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn bar(x0: f64, y0: f64, x1: f64, y1: f64) -> Shape {
    Shape::Path(Path::rect(x0, y0, x1, y1))
}

/// The letter, two stems; `w` tells the masters apart, and `by` moves it.
fn stems(w: f64, by: f64) -> Vec<Shape> {
    vec![bar(50.0 + by, 0.0, 130.0 + w + by, 500.0 + w), bar(300.0 + by, 0.0, 380.0 + w + by, 500.0 + w)]
}

/// The drawn accent, another drawing than that of the mark.
fn stroke(w: f64) -> Shape {
    bar(190.0, 590.0 + w, 290.0 + w, 640.0 + w)
}

fn part(name: &str, x: f64) -> Shape {
    Shape::Component(Component::new(name, x, 0.0))
}

fn width(w: f64) -> f64 {
    430.0 + w
}

const WIDER: [f64; 2] = [0.0, 20.0];

/// `n` and `e` are drawn alike, with an anchor for `acutecomb`. `nacute` and `eacute` hold what `held(master)` gives.
fn session(held: impl Fn(usize) -> Vec<Shape>) -> (Session, Vec<String>) {
    let mut s = Session::with_document();
    run(&mut s, "font.axes.add", json!({}));
    run(&mut s, "font.master.add", json!({"name": "Bold"}));
    for (name, code) in [("acutecomb", 0x301), ("nacute", 0x144), ("eacute", 0xE9)] {
        run(&mut s, "glyph.newGlyph", json!({"name": name, "unicodes": [code]}));
    }
    run(&mut s, "glyph.newGlyph", json!({"name": "nacute_n", "unicodes": []}));
    let mut font = s.font().unwrap().clone();
    for (master, at) in std::sync::Arc::make_mut(&mut font.masters).iter_mut().zip([100.0, 900.0]) {
        master.location = PerAxis::as_read(vec![at]);
    }
    for (i, w) in WIDER.into_iter().enumerate() {
        let mut set = |name: &str, width: f64, shapes: Vec<Shape>, anchors: Vec<Anchor>| {
            let mut glyph = font.glyph_mut(name).unwrap();
            let layer = &mut glyph.layers[i];
            (layer.width, layer.shapes, layer.anchors) = (width, shapes, anchors);
        };
        for name in ["n", "e"] {
            set(name, width(w), stems(w, 0.0), vec![Anchor::new("top", 215.0 + w, 500.0 + w)]);
        }
        for name in ["nacute", "eacute"] {
            set(name, width(w), held(i), Vec::new());
        }
        set("acutecomb", 300.0, vec![bar(100.0, 560.0, 180.0, 620.0)], vec![Anchor::new("_top", 140.0, 490.0)]);
        set("nacute_n", 2.0 * width(w), vec![part("nacute", 0.0), part("n", width(w))], Vec::new());
    }
    let ids = font.masters.iter().map(|m| m.id.clone()).collect();
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    (s, ids)
}

fn drawn(i: usize) -> Vec<Shape> {
    let mut out = stems(WIDER[i], 0.0);
    out.push(stroke(WIDER[i]));
    out
}

fn layer<'s>(s: &'s Session, glyph: &str, id: &str) -> &'s Layer {
    s.font().unwrap().glyph(glyph).unwrap().layers.iter().find(|l| l.id == id).unwrap()
}

/// The components of a layer that holds nothing else, with their places.
fn parts(s: &Session, glyph: &str, id: &str) -> Vec<(String, f64, f64)> {
    let place = |shape: &Shape| match shape {
        Shape::Component(c) => (c.glyph.clone(), c.affine().as_coeffs()[4], c.affine().as_coeffs()[5]),
        _ => panic!("{glyph} has more than components on {id}"),
    };
    layer(s, glyph, id).shapes.iter().map(place).collect()
}

fn with_accent(letter: &str, w: f64) -> Vec<(String, f64, f64)> {
    vec![(letter.to_string(), 0.0, 0.0), ("acutecomb".to_string(), 75.0 + w, 10.0 + w)]
}

fn why(out: &Value) -> &str {
    out["skipped"][0]["reason"].as_str().unwrap_or_else(|| panic!("nothing skipped: {out}"))
}

#[test]
fn a_drawn_accent_gives_way_to_the_mark_in_every_master() {
    let as_component = |i: usize| vec![part("n", 0.0), stroke(WIDER[i])];
    let first = |i: usize| drawn(i).into_iter().rev().collect::<Vec<_>>();
    let mixed = |i: usize| if i == 0 { drawn(i) } else { as_component(i) };
    // As far off as files round.
    let off = |i: usize| {
        let mut out = stems(WIDER[i], i as f64);
        out.push(stroke(WIDER[i]));
        out
    };
    let two = |i: usize| {
        let mut out = drawn(i);
        out.push(bar(190.0, 660.0 + WIDER[i], 290.0, 690.0 + WIDER[i]));
        out
    };
    #[allow(clippy::type_complexity)]
    let cases: [(&str, &dyn Fn(usize) -> Vec<Shape>); 6] = [
        ("all drawn", &drawn),
        ("the letter as a component", &as_component),
        ("the accent first", &first),
        ("another way in each master", &mixed),
        ("a unit off", &off),
        ("an accent of two paths", &two),
    ];
    for (case, held) in cases {
        let (mut s, ids) = session(held);
        let before = s.font().unwrap().clone();
        let out = run(&mut s, "glyph.addMark", json!({"mark": "acutecomb", "glyphs": ["nacute"]}));
        assert_eq!((&out["changed"], &out["replaced"]), (&json!([]), &json!([])), "{case}: {out}");
        assert_eq!(why(&out), "it has a drawing of its own", "{case}");
        assert_eq!(s.font().unwrap(), &before, "{case}");

        let out = run(&mut s, "glyph.addMark", json!({"mark": "acutecomb", "glyphs": ["nacute"], "replace": true}));
        assert_eq!((&out["changed"], &out["replaced"]), (&json!(["nacute"]), &json!(["nacute"])), "{case}: {out}");
        for (id, w) in ids.iter().zip(WIDER) {
            assert_eq!(parts(&s, "nacute", id), with_accent("n", w), "{case}");
            assert_eq!(layer(&s, "nacute", id).width, width(w), "{case}");
            assert_eq!(parts(&s, "nacute_n", id), [("nacute".to_string(), 0.0, 0.0), ("n".to_string(), width(w), 0.0)], "{case}");
        }
        assert_eq!(s.font().unwrap().glyph("eacute"), before.glyph("eacute"), "{case}: not named");
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(s.font().unwrap(), &before, "{case}");
    }
}

/// What is otherwise in the second master alone keeps the drawing in both.
#[test]
fn a_letter_keeps_its_drawing_where_it_is_not_the_letter_with_the_accent() {
    let w = WIDER[1];
    let with = |shapes: Vec<Shape>| -> Vec<Shape> { shapes.into_iter().chain([stroke(w)]).collect() };
    let open = Path::new(false, vec![Node::new(200.0, 700.0, NodeKind::Line), Node::new(260.0, 760.0, NodeKind::Line)]);
    let mut locked = Path::rect(190.0, 610.0, 310.0, 660.0);
    locked.nodes[1].locked = true;
    let mut one_stem = stems(w, 0.0);
    one_stem.pop();
    let cases = [
        ("moved by two units", with(stems(w, 2.0)), "not drawn as `n` is"),
        ("a stem is missing", with(one_stem), "not drawn as `n` is"),
        ("a stem is there twice", with([stems(w, 0.0), stems(w, 0.0)].concat()), "not drawn as `n` is"),
        ("a stem runs the other way", with(vec![bar(130.0 + w, 0.0, 50.0, 500.0 + w), stems(w, 0.0).remove(1)]), "not drawn as `n` is"),
        ("a bar in the letter", with([stems(w, 0.0), vec![bar(150.0, 200.0, 290.0, 240.0)]].concat()), "does not stand where `acutecomb` goes"),
        ("a bar in a component", with(vec![part("n", 0.0), bar(150.0, 200.0, 290.0, 240.0)]), "does not stand where `acutecomb` goes"),
        ("an open path", with([stems(w, 0.0), vec![Shape::Path(open)]].concat()), "an open path"),
        ("a locked node", [stems(w, 0.0), vec![Shape::Path(locked)]].concat(), "is locked"),
        ("another letter", with(vec![part("e", 0.0)]), "built of other parts"),
    ];
    for (case, second, reason) in cases {
        let (mut s, _) = session(|i| if i == 0 { drawn(0) } else { second.clone() });
        let before = snapshot(&s)["fonts"].clone();
        let out = run(&mut s, "glyph.addMark", json!({"mark": "acutecomb", "glyphs": ["nacute"], "replace": true}));
        assert_eq!((&out["changed"], &out["replaced"]), (&json!([]), &json!([])), "{case}: {out}");
        assert!(why(&out).contains(reason) && why(&out).contains("(Bold)"), "{case}: {out}");
        assert_eq!(snapshot(&s)["fonts"], before, "{case}");
    }
}

/// One that cannot be given the mark once its drawing is out keeps the drawing, and the others get the mark.
#[test]
fn a_letter_that_cannot_have_the_mark_keeps_its_drawing() {
    let (mut s, ids) = session(drawn);
    s.edit("no anchor", |f| {
        let mut n = f.glyph_mut("n")?;
        n.layers.iter_mut().for_each(|l| l.anchors.clear());
        n.info.locked = true;
        Ok(())
    })
    .unwrap();
    let before = s.font().unwrap().glyph("nacute").unwrap().clone();
    let out = run(&mut s, "glyph.addMark", json!({"mark": "acutecomb", "glyphs": ["nacute", "eacute"], "replace": true}));
    assert_eq!((&out["changed"], &out["replaced"]), (&json!(["eacute"]), &json!(["eacute"])), "{out}");
    assert!(out["skipped"][0]["glyph"] == "nacute" && why(&out).contains("is locked"), "{out}");
    assert_eq!(s.font().unwrap().glyph("nacute").unwrap(), &before);
    for (id, w) in ids.iter().zip(WIDER) {
        assert_eq!(parts(&s, "eacute", id), with_accent("e", w));
    }
}

/// A small hole in a stem: where it runs the other way it is filled, although every point of the outline is in its place.
#[test]
fn a_hole_that_is_filled_is_another_drawing() {
    for is_hole in [true, false] {
        let hole = bar(90.0, 200.0, 70.0, 220.0);
        let own = if is_hole { hole.clone() } else { bar(70.0, 200.0, 90.0, 220.0) };
        let (mut s, _) = session(|i| [drawn(i), vec![own.clone()]].concat());
        s.edit("hole", |f| {
            f.glyph_mut("n")?.layers.iter_mut().for_each(|l| l.shapes.push(hole.clone()));
            Ok(())
        })
        .unwrap();
        let out = run(&mut s, "glyph.addMark", json!({"mark": "acutecomb", "glyphs": ["nacute"], "replace": true}));
        if is_hole {
            assert_eq!(out["replaced"], json!(["nacute"]), "{out}");
        } else {
            assert!(why(&out).contains("not drawn as `n` is"), "{out}");
        }
    }
}

/// The drawing never gives way to nothing.
#[test]
fn a_mark_that_draws_nothing_in_a_master_replaces_no_drawing() {
    for empty in [&[0, 1][..], &[1][..]] {
        let (mut s, _) = session(drawn);
        s.edit("empty", |f| {
            let mut mark = f.glyph_mut("acutecomb")?;
            empty.iter().for_each(|i| mark.layers[*i].shapes.clear());
            Ok(())
        })
        .unwrap();
        let before = snapshot(&s)["fonts"].clone();
        let out = run(&mut s, "glyph.addMark", json!({"mark": "acutecomb", "glyphs": ["nacute"], "replace": true}));
        assert!(why(&out).contains("`acutecomb` draws nothing there"), "{empty:?}: {out}");
        assert_eq!(snapshot(&s)["fonts"], before, "{empty:?}");
    }
}

/// A letter component that was moved by hand stays, and the mark stands on it.
#[test]
fn the_mark_stands_on_a_letter_that_was_moved() {
    let (mut s, ids) = session(|i| {
        let mut n = Component::new("n", 30.0, 0.0);
        n.info.alignment = Alignment::Disabled;
        vec![Shape::Component(n), stroke(WIDER[i])]
    });
    let out = run(&mut s, "glyph.addMark", json!({"mark": "acutecomb", "glyphs": ["nacute"], "replace": true}));
    assert_eq!(out["replaced"], json!(["nacute"]), "{out}");
    for (id, w) in ids.iter().zip(WIDER) {
        let wanted = [("n", 30.0, 0.0), ("acutecomb", 105.0 + w, 10.0 + w)].map(|(part, x, y)| (part.to_string(), x, y));
        assert_eq!(parts(&s, "nacute", id), wanted);
        assert_eq!(layer(&s, "nacute", id).width, width(w));
    }
}

/// In a ligature the accent is over its own letter, here the lower one. What stands on an anchor of the ligature stays there.
#[test]
fn a_ligature_has_its_accent_over_the_last_letter() {
    let (mut s, ids) = session(drawn);
    for (name, code) in [("dotaccentcomb", Some(0x307)), ("l_e_acutecomb", None), ("user", None)] {
        run(&mut s, "glyph.newGlyph", json!({"name": name, "unicodes": code.into_iter().collect::<Vec<u32>>()}));
    }
    s.edit("fixture", |f| {
        for (i, w) in WIDER.into_iter().enumerate() {
            let mut set = |name: &str, width: f64, shapes: Vec<Shape>, anchors: Vec<Anchor>| {
                let mut glyph = f.glyph_mut(name).unwrap();
                let layer = &mut glyph.layers[i];
                (layer.width, layer.shapes, layer.anchors) = (width, shapes, anchors);
            };
            let (l, whole) = (200.0 + w, 200.0 + w + width(w));
            set("l", l, vec![bar(50.0, 0.0, 130.0 + w, 700.0 + w)], Vec::new());
            let accent = bar(190.0 + l, 590.0 + w, 290.0 + w + l, 640.0 + w);
            set("l_e_acutecomb", whole, vec![part("l", 0.0), part("e", l), accent], vec![Anchor::new("top", 400.0, 800.0 + w)]);
            set("dotaccentcomb", 300.0, vec![bar(100.0, 560.0, 180.0, 620.0)], vec![Anchor::new("_top", 140.0, 490.0)]);
            let dot = Shape::Component(Component::new("dotaccentcomb", 260.0, 310.0 + w));
            set("user", whole, vec![part("l_e_acutecomb", 0.0), dot], Vec::new());
        }
        Ok(())
    })
    .unwrap();
    let user = s.font().unwrap().glyph("user").unwrap().clone();
    let out = run(&mut s, "glyph.addMark", json!({"mark": "acutecomb", "glyphs": ["l_e_acutecomb"], "replace": true}));
    assert_eq!(out["replaced"], json!(["l_e_acutecomb"]), "{out}");
    for (id, w) in ids.iter().zip(WIDER) {
        let wanted = [("l", 0.0, 0.0), ("e", 200.0 + w, 0.0), ("acutecomb", 275.0 + 2.0 * w, 10.0 + w)];
        assert_eq!(parts(&s, "l_e_acutecomb", id), wanted.map(|(part, x, y)| (part.to_string(), x, y)));
    }
    assert_eq!(s.font().unwrap().glyph("user").unwrap(), &user);
}

/// `s` with two marks: the one that is asked for, above or below, gives way only where the other one is a component.
#[test]
fn another_mark_on_the_letter_has_to_be_a_component() {
    let below = |w: f64| bar(160.0, -120.0 - w, 220.0, -60.0 - w);
    for (dot_is_drawn, mark) in [(true, "dotaccentcomb"), (false, "dotaccentcomb"), (true, "dotbelowcomb")] {
        let (mut s, ids) = session(drawn);
        for (name, code) in [("dotaccentcomb", 0x307), ("dotbelowcomb", 0x323), ("sdotbelowdotaccent", 0x1E69)] {
            run(&mut s, "glyph.newGlyph", json!({"name": name, "unicodes": [code]}));
        }
        s.edit("fixture", |f| {
            for (i, w) in WIDER.into_iter().enumerate() {
                let mut set = |name: &str, shapes: Vec<Shape>, anchors: Vec<Anchor>| {
                    let mut glyph = f.glyph_mut(name).unwrap();
                    let layer = &mut glyph.layers[i];
                    (layer.width, layer.shapes, layer.anchors) = (width(w), shapes, anchors);
                };
                set("s", stems(w, 0.0), vec![Anchor::new("top", 215.0 + w, 500.0 + w), Anchor::new("bottom", 190.0, 0.0)]);
                set("dotaccentcomb", vec![bar(100.0, 560.0, 180.0, 620.0)], vec![Anchor::new("_top", 140.0, 490.0)]);
                set("dotbelowcomb", vec![below(w)], vec![Anchor::new("_bottom", 190.0, 0.0)]);
                let dot = if dot_is_drawn { below(w) } else { part("dotbelowcomb", 0.0) };
                let accent = if mark == "dotaccentcomb" { stroke(w) } else { Shape::Component(Component::new("dotaccentcomb", 75.0 + w, 10.0 + w)) };
                set("sdotbelowdotaccent", [vec![dot, accent], stems(w, 0.0)].concat(), Vec::new());
            }
            Ok(())
        })
        .unwrap();
        let out = run(&mut s, "glyph.addMark", json!({"mark": mark, "glyphs": ["sdotbelowdotaccent"], "replace": true}));
        if dot_is_drawn && mark == "dotaccentcomb" {
            assert!(why(&out).contains("`dotbelowcomb` is drawn on it too"), "{out}");
            continue;
        }
        assert_eq!(out["replaced"], json!(["sdotbelowdotaccent"]), "{out}");
        for (id, w) in ids.iter().zip(WIDER) {
            let wanted = [("s", 0.0, 0.0), ("dotbelowcomb", 0.0, 0.0), ("dotaccentcomb", 75.0 + w, 10.0 + w)];
            assert_eq!(parts(&s, "sdotbelowdotaccent", id), wanted.map(|(part, x, y)| (part.to_string(), x, y)));
        }
    }
}

/// The layer between the masters is no blend of them: the letter has to have a drawing of its own there too.
#[test]
fn a_layer_between_the_masters_gives_way_where_the_letter_has_one() {
    let w = 7.0;
    let between = |f: &mut Font, name: &str, master: &str, shapes: Vec<Shape>, anchors: Vec<Anchor>| {
        let mut layer = Layer::new(master, width(w));
        layer.id = format!("{name}.between");
        layer.info.attrs.coordinates = PerAxis::as_read(vec![Some(500.0)]);
        (layer.shapes, layer.anchors) = (shapes, anchors);
        f.glyph_mut(name).unwrap().layers.push(layer);
    };
    for has_layer in [true, false] {
        let (mut s, ids) = session(drawn);
        s.edit("between", |f| {
            if has_layer {
                between(f, "n", &ids[0], stems(w, 0.0), vec![Anchor::new("top", 215.0 + w, 500.0 + w)]);
            }
            between(f, "nacute", &ids[0], [stems(w, 0.0), vec![stroke(w)]].concat(), Vec::new());
            Ok(())
        })
        .unwrap();
        let before = snapshot(&s)["fonts"].clone();
        let out = run(&mut s, "glyph.addMark", json!({"mark": "acutecomb", "glyphs": ["nacute"], "replace": true}));
        if !has_layer {
            assert!(why(&out).contains("`n` has no drawing there (a layer of"), "{out}");
            assert_eq!(snapshot(&s)["fonts"], before);
            continue;
        }
        assert_eq!(out["replaced"], json!(["nacute"]), "{out}");
        for (id, w) in [(ids[0].as_str(), WIDER[0]), ("nacute.between", w), (ids[1].as_str(), WIDER[1])] {
            assert_eq!(parts(&s, "nacute", id), with_accent("n", w), "{id}");
            assert_eq!(layer(&s, "nacute", id).width, width(w), "{id}");
        }
    }
}

/// A serif that hangs on the drawn letter is part of its drawing: it goes with the path where the letter below has it too, and
/// keeps the drawing where it has not.
#[test]
fn a_shape_that_hangs_on_the_letter_is_compared_with_it() {
    for on_both in [true, false] {
        let (mut s, ids) = session(drawn);
        run(&mut s, "glyph.newGlyph", json!({"name": "_corner.one", "unicodes": []}));
        s.edit("corner", |f| {
            for (layer, w) in f.glyph_mut("_corner.one").unwrap().layers.iter_mut().zip(WIDER) {
                let line = |x: f64, y: f64| Node::new(x, y, NodeKind::Line);
                layer.shapes = vec![Shape::Path(Path::new(false, vec![line(0.0, 30.0 + w), line(-30.0 - w, 0.0), line(15.0, 0.0)]))];
            }
            Ok(())
        })
        .unwrap();
        for glyph in if on_both { &["n", "nacute"][..] } else { &["nacute"][..] } {
            for id in &ids {
                run(&mut s, "cornerComponent.add", json!({"glyph": glyph, "layer": id, "points": [[0, 0]], "corner": "_corner.one"}));
            }
        }
        for id in &ids {
            assert!(!layer(&s, "nacute", id).info.hints.is_empty());
        }
        let out = run(&mut s, "glyph.addMark", json!({"mark": "acutecomb", "glyphs": ["nacute"], "replace": true}));
        if !on_both {
            assert!(why(&out).contains("not drawn as `n` is"), "{out}");
            assert!(!layer(&s, "nacute", &ids[0]).info.hints.is_empty());
            continue;
        }
        assert_eq!(out["replaced"], json!(["nacute"]), "{out}");
        for (id, w) in ids.iter().zip(WIDER) {
            assert_eq!(parts(&s, "nacute", id), with_accent("n", w));
            assert!(layer(&s, "nacute", id).info.hints.is_empty(), "no hint is left on a path that is gone");
        }
    }
}

#[test]
fn a_drawing_gives_way_only_in_letters_that_are_named() {
    let (mut s, ids) = session(drawn);
    let before = snapshot(&s);
    for wrong in [
        json!({"mark": "acutecomb", "replace": true}),
        json!({"mark": "acutecomb", "replace": ["nacute"]}),
        json!({"mark": "acutecomb", "glyphs": ["eacute"], "replace": ["nacute"]}),
        json!({"mark": "acutecomb", "glyphs": ["eacute"], "replace": 1}),
    ] {
        assert!(s.execute("glyph.addMark", &wrong).is_err(), "{wrong}");
        assert_eq!(snapshot(&s), before, "{wrong}");
    }
    let out = run(&mut s, "glyph.addMark", json!({"mark": "acutecomb", "glyphs": ["nacute", "eacute"], "replace": ["eacute"]}));
    assert_eq!((&out["changed"], &out["replaced"]), (&json!(["eacute"]), &json!(["eacute"])), "{out}");
    assert_eq!(parts(&s, "eacute", &ids[0]), with_accent("e", WIDER[0]));
    assert!(matches!(layer(&s, "nacute", &ids[0]).shapes[0], Shape::Path(_)));
}
