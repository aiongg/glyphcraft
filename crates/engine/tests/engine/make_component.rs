//! Component from Selection beyond moving the shapes (`tests/engine/decompose.rs`): equal drawings are linked, an accent gets its
//! name and anchors, and the glyph looks as before on every layer. The two masters are drawn in other sizes, so that a value taken
//! from the wrong one shows.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeSet;

use glyphcraft_engine::Session;
use glyphcraft_geom::{BezPath, PathEl};
use glyphcraft_model::{Alignment, Anchor, Component, Glyph, Layer, PerAxis, Shape};
use serde_json::{Value, json};

use super::make_shape::{Drawn, M, as_told, asked, changed, lines, run, run_err, session};

const MAKE: &str = "glyph.componentFromSelection";

/// A shape without any symmetry, its corner at `x`, `y`; `side` -1 mirrors it. Its path runs counter-clockwise either way.
fn hook(m: M, x: f64, y: f64, side: f64) -> Shape {
    let (w, h) = (m.w, m.reach + m.high);
    let points = [(0.0, 0.0), (w, 0.0), (w, 20.0), (30.0, 20.0), (30.0, h), (0.0, h)];
    let mut points = points.map(|(px, py)| (x + side * px, y + py));
    if side < 0.0 {
        points.reverse();
    }
    lines(&points).remove(0)
}

fn part(name: &str, x: f64) -> Shape {
    Shape::Component(Component::new(name, x, 0.0))
}

fn letter(m: M) -> Vec<Shape> {
    lines(&[(100.0, 0.0), (300.0 + m.w, 0.0), (300.0 + m.w, 480.0), (100.0, 480.0)])
}

/// The stroke over a letter, higher and wider in the bold.
fn stroke(m: M) -> Shape {
    hook(m, 190.0, 500.0 + m.high, 1.0)
}

fn nothing(_: M) -> Vec<Shape> {
    Vec::new()
}

/// A layer: its id, its width, and every point it draws, in sixteenths of a unit.
type Drawing = (String, f64, BTreeSet<(i64, i64)>);

/// The layers of a glyph with what their components draw. A component shows its glyph's layer of the same id, also on an
/// intermediate layer, where `layer_outline_of` reads the master's.
fn drawn(s: &Session, glyph: &str) -> Vec<Drawing> {
    let font = s.font().unwrap();
    let g = font.glyph(glyph).unwrap();
    let points = |l: &Layer| {
        let mut path = BezPath::new();
        for shape in &l.shapes {
            match shape {
                Shape::Path(p) => path.extend(p.to_bez().unwrap()),
                Shape::Component(c) => {
                    let base = font.glyph(&c.glyph).unwrap();
                    let read = base.layers.iter().find(|b| b.id == l.id).unwrap();
                    path.extend(c.affine() * font.layer_outline_of(base, read).unwrap());
                }
                _ => {}
            }
        }
        let ends = path.elements().iter().filter_map(|e| match e {
            PathEl::MoveTo(p) | PathEl::LineTo(p) => Some(((p.x * 16.0).round() as i64, (p.y * 16.0).round() as i64)),
            _ => None,
        });
        ends.collect()
    };
    g.layers.iter().map(|l| (l.id.clone(), l.width, points(l))).collect()
}

/// The components on a layer: name, place, mirrored, and whether alignment is off.
fn parts(s: &Session, glyph: &str, layer: &str) -> Vec<(String, f64, bool, bool)> {
    let font = s.font().unwrap();
    let layer = font.glyph(glyph).unwrap().layers.iter().find(|l| l.id == layer).unwrap();
    let of = |shape: &Shape| {
        let Shape::Component(c) = shape else { return None };
        let [a, .., x, _] = c.affine().as_coeffs();
        Some((c.glyph.clone(), x, a < 0.0, c.info.alignment == Alignment::Disabled))
    };
    layer.shapes.iter().filter_map(of).collect()
}

fn anchor(s: &Session, glyph: &str, layer: &str, name: &str) -> Option<(f64, f64)> {
    let layer = s.font().unwrap().glyph(glyph).unwrap().layers.iter().find(|l| l.id == layer).unwrap();
    layer.anchors.iter().find(|a| a.name == name).map(|a| (a.x, a.y))
}

/// Three hooks, the third mirrored, and one that is another shape.
fn hooks(m: M) -> Vec<Shape> {
    vec![hook(m, 0.0, 0.0, 1.0), hook(m, 200.0 + m.w, 7.0, 1.0), hook(m, 900.0, 0.0, -1.0), hook(M { w: m.w + 30.0, ..m }, 1000.0, 0.0, 1.0)]
}

#[test]
fn equal_and_mirrored_drawings_become_components_of_the_same_glyph() {
    let mut s = session(&[("x", hooks)]);
    let (was, before) = (drawn(&s, "x"), s.font().unwrap().clone());
    // The whole path by its nodes.
    let nodes = s.font().unwrap().glyph("x").unwrap().layers[0].path(1).unwrap().nodes.len();
    let points: Vec<[usize; 2]> = (0..nodes).map(|node| [1, node]).collect();
    let told = asked(&mut s, json!({"glyph": "x", "points": points}));
    assert_eq!((&told["command"], &told["params"]["shapes"]), (&json!(MAKE), &json!([1])), "{told}");
    let r = run(&mut s, MAKE, told["params"].clone());
    as_told(&told, &r, "a hook");
    assert_eq!((&r["name"], &r["created"], &r["linked"]), (&json!("_part.x"), &json!(true), &json!(2)), "{r}");
    assert_eq!((&r["components"], &r["component"], &r["selection"]["shapes"]), (&json!([1, 0, 2]), &json!(1), &json!([1])), "{r}");
    assert_eq!(drawn(&s, "x"), was);
    for layer in ["light", "bold"] {
        let mirrored: Vec<bool> = parts(&s, "x", layer).iter().map(|p| p.2).collect();
        assert_eq!(mirrored, [false, false, true], "{layer}");
    }

    // Drawn out again, the same step finds the glyph.
    run(&mut s, "glyph.decomposeGlyphForAllMasters", json!({"glyphs": ["x"]}));
    assert_eq!(parts(&s, "x", "bold").len(), 0);
    let r = run(&mut s, MAKE, json!({"glyph": "x", "shapes": [2]}));
    assert_eq!((&r["name"], &r["created"], &r["linked"]), (&json!("_part.x"), &json!(false), &json!(2)), "{r}");
    assert_eq!(drawn(&s, "x"), was);
    for _ in 0..3 {
        run(&mut s, "edit.undo", json!({}));
    }
    assert!(s.font().unwrap().same_as(&before));
}

#[test]
fn a_drawing_that_differs_in_one_master_or_is_locked_stays() {
    let mut s = changed(&[("x", hooks)], |font| {
        let mut x = font.glyph_mut("x").unwrap();
        let bold = &mut x.layers[1].shapes;
        let Shape::Path(first) = &mut bold[0] else { panic!("no path") };
        first.nodes[1].y -= 5.0;
        let Shape::Path(third) = &mut bold[2] else { panic!("no path") };
        third.info.locked = true;
    });
    let was = drawn(&s, "x");
    let r = run(&mut s, MAKE, json!({"glyph": "x", "shapes": [1]}));
    assert_eq!(r["linked"], 0, "{r}");
    let left = r["notLinked"].as_array().unwrap();
    let why = |shape: usize| left.iter().find(|e| e["shapes"] == json!([shape])).unwrap()["reason"].as_str().unwrap();
    assert!(left.len() == 2 && why(0) == "BOLD: it is drawn differently there" && why(2) == "BOLD: the path is locked", "{r}");
    assert_eq!(drawn(&s, "x"), was);
}

/// An intermediate layer built like the masters is split as they are.
#[test]
fn an_intermediate_layer_is_split_too() {
    let mut s = changed(&[("x", hooks)], |font| {
        let mut middle = Layer::new("light", 600.0);
        middle.id = "middle".into();
        middle.info.attrs.coordinates = PerAxis::as_read(vec![Some(500.0)]);
        middle.shapes = hooks(M { w: 111.0, reach: 44.0, high: 70.0 });
        font.glyph_mut("x").unwrap().layers.push(middle);
    });
    let was = drawn(&s, "x");
    let r = run(&mut s, MAKE, json!({"glyph": "x", "shapes": [0]}));
    assert_eq!((&r["linked"], &r["skipped"]), (&json!(2), &json!([])), "{r}");
    assert_eq!(drawn(&s, "x"), was);
    assert_eq!(parts(&s, "x", "middle").len(), 3);
    let font = s.font().unwrap();
    let middle = font.glyph("_part.x").unwrap().layers.iter().find(|l| l.id == "middle").unwrap();
    assert_eq!((middle.info.attrs.coordinates.values().copied().collect::<Vec<_>>(), middle.shapes.len()), (vec![Some(500.0)], 1));
}

fn accented(m: M) -> Vec<Shape> {
    vec![part("e", 0.0), stroke(m)]
}

fn with_empty_accent(m: M) -> Vec<Shape> {
    vec![part("e", 0.0), part("acutecomb", 0.0), stroke(m)]
}

fn all_drawn(m: M) -> Vec<Shape> {
    [letter(m), vec![stroke(m)]].concat()
}

/// The accent as the font has it, drawn elsewhere.
fn accent_beside(m: M) -> Vec<Shape> {
    vec![hook(m, 90.0, 500.0 + m.high, 1.0)]
}

fn other_accent(m: M) -> Vec<Shape> {
    lines(&[(0.0, 600.0), (m.w, 600.0), (m.w, 700.0)])
}

/// What the stroke over an e becomes: by what the font has of the acute, and what é is made of.
#[test]
fn a_stroke_over_a_letter_becomes_its_accent() {
    type Case = (&'static str, &'static [(&'static str, Drawn)], usize, &'static str, bool);
    let cases: &[Case] = &[
        ("missing", &[("e", letter), ("eacute", accented)], 1, "acutecomb", true),
        ("empty", &[("e", letter), ("acutecomb", nothing), ("eacute", accented)], 1, "acutecomb", false),
        ("empty and placed", &[("e", letter), ("acutecomb", nothing), ("eacute", with_empty_accent)], 2, "acutecomb", false),
        ("drawn the same", &[("e", letter), ("acutecomb", accent_beside), ("eacute", accented)], 1, "acutecomb", false),
        ("drawn differently", &[("e", letter), ("acutecomb", other_accent), ("eacute", accented)], 1, "acutecomb.001", true),
        ("there already", &[("e", letter), ("acutecomb", other_accent), ("eacute", with_empty_accent)], 2, "_part.eacute", true),
        ("on a drawn letter", &[("eacute", all_drawn)], 1, "acutecomb", true),
        // The letter itself is no accent.
        ("the letter", &[("eacute", all_drawn)], 0, "_part.eacute", true),
    ];
    for (case, glyphs, shape, name, created) in cases {
        let mut s = session(glyphs);
        let was = drawn(&s, "eacute");
        if *case != "drawn the same" {
            let r = run(&mut s, "glyph.suggestPartName", json!({"glyph": "eacute", "shapes": [shape]}));
            assert_eq!(r["name"], *name, "{case}");
        }
        let r = run(&mut s, MAKE, json!({"glyph": "eacute", "shapes": [shape]}));
        assert_eq!((&r["name"], &r["created"]), (&json!(name), &json!(created)), "{case}: {r}");
        assert_eq!(drawn(&s, "eacute"), was, "{case}");
        let index = r["component"].as_u64().unwrap() as usize;
        for layer in ["light", "bold"] {
            let shapes = &s.font().unwrap().glyph("eacute").unwrap().layer(layer).unwrap().shapes;
            assert!(matches!(&shapes[index], Shape::Component(c) if c.glyph == *name), "{case}, {layer}");
        }
    }
}

/// The accent hangs where it was drawn by its anchor, so that it follows the letter, and it is the character of its name.
#[test]
fn an_accent_and_its_letter_get_their_anchors() {
    let mut s = session(&[("e", letter), ("eacute", with_empty_accent), ("acutecomb", nothing)]);
    let r = run(&mut s, MAKE, json!({"glyph": "eacute", "shapes": [2]}));
    assert_eq!(r["warnings"], json!([]), "{r}");
    for layer in ["light", "bold"] {
        let expected = [("e".to_string(), 0.0, false, false), ("acutecomb".to_string(), 0.0, false, false)];
        assert_eq!(parts(&s, "eacute", layer), expected, "{layer}: the empty accent goes, both stay aligned");
        assert_eq!(anchor(&s, "acutecomb", layer, "_top"), anchor(&s, "e", layer, "top"), "{layer}");
        assert!(anchor(&s, "e", layer, "top").is_some(), "{layer}");
    }

    let mut s = session(&[("e", letter), ("eacute", accented)]);
    run(&mut s, MAKE, json!({"glyph": "eacute", "shapes": [1]}));
    let accent: &Glyph = s.font().unwrap().glyph("acutecomb").unwrap();
    assert!(accent.export && accent.unicodes == [0x301], "{:?}", accent.unicodes);
    let was = drawn(&s, "eacute");
    // The accent follows the letter's anchor from now on.
    let y = anchor(&s, "e", "light", "top").unwrap().1;
    run(&mut s, "anchor.setPosition", json!({"glyph": "e", "layer": "light", "anchor": "top", "y": y + 40.0}));
    assert_ne!(drawn(&s, "eacute"), was);
}

/// Anchors that are there stay, also where they would put the accent elsewhere: then alignment is off, and the reply says so.
#[test]
fn an_accent_with_anchors_of_its_own_stays_where_it_was_drawn() {
    let glyphs: &[(&str, Drawn)] = &[("e", letter), ("acutecomb", accent_beside), ("eacute", accented)];
    let mut s = changed(glyphs, |font| {
        for (glyph, name, y) in [("e", "top", 480.0), ("acutecomb", "_top", 300.0)] {
            for layer in &mut font.glyph_mut(glyph).unwrap().layers {
                layer.anchors = vec![Anchor::new(name, 200.0, y)];
            }
        }
    });
    let was = drawn(&s, "eacute");
    let r = run(&mut s, MAKE, json!({"glyph": "eacute", "shapes": [1]}));
    assert_eq!((&r["name"], r["warnings"].as_array().unwrap().len()), (&json!("acutecomb"), 2), "{r}");
    assert_eq!(drawn(&s, "eacute"), was);
    for layer in ["light", "bold"] {
        assert_eq!(anchor(&s, "acutecomb", layer, "_top"), Some((200.0, 300.0)), "{layer}");
        let accent = parts(&s, "eacute", layer).remove(1);
        assert_eq!((accent.1, accent.3), (100.0, true), "{layer}");
    }
}

#[test]
fn a_name_is_free_or_that_of_the_empty_accent() {
    let glyphs: &[(&str, Drawn)] = &[("e", letter), ("acutecomb", nothing), ("gravecomb", nothing), ("eacute", accented)];
    let mut s = session(glyphs);
    let with = |name: &str| -> Value { json!({"glyph": "eacute", "shapes": [1], "name": name}) };
    for name in ["e", "gravecomb"] {
        assert!(run_err(&mut s, MAKE, with(name)).contains("already a glyph"), "{name}");
    }
    assert_eq!(run(&mut s, MAKE, with("acutecomb"))["created"], json!(false));
}

/// Where the second letter of a ligature stands: after the first, which is wider in the bold.
fn wide(m: M) -> f64 {
    if m.w > 100.0 { 700.0 } else { 600.0 }
}

fn two_letters(m: M) -> Vec<Shape> {
    vec![part("f", 0.0), part("i", wide(m))]
}

fn three_letters(m: M) -> Vec<Shape> {
    vec![part("f", 0.0), part("f", wide(m)), part("i", 2.0 * wide(m))]
}

fn beside_a_path(m: M) -> Vec<Shape> {
    vec![hook(m, 0.0, 0.0, 1.0), part("i", 200.0)]
}

/// Components become a part where alignment follows by itself, and where it would move them inside the new glyph.
#[test]
fn a_part_made_of_components_keeps_the_look() {
    /// The glyph, the shapes, the component of the part and whether its alignment is off, how many warnings.
    type Case = (&'static str, Drawn, &'static [usize], [(f64, bool); 2], usize);
    let cases: &[Case] = &[
        // A part is no letter, so nothing places it: it begins at its own zero and stays beside the f.
        ("f_i", two_letters, &[1], [(600.0, false), (700.0, false)], 0),
        // The i of the part keeps its distance, and both masters of the part say so. The part in the letter keeps its place anyway.
        ("f_f_i", three_letters, &[0, 2], [(0.0, false), (0.0, false)], 2),
        // Beside a path nothing was aligned, and alone in the part the i would go to its zero.
        ("n", beside_a_path, &[1], [(0.0, false), (0.0, false)], 2),
    ];
    for (name, drawing, shapes, placed, warnings) in cases {
        let glyphs: &[(&str, Drawn)] = &[("f", letter), ("i", |m| vec![hook(m, 40.0, 0.0, 1.0)]), (*name, *drawing)];
        let mut s = changed(glyphs, |font| {
            font.glyph_mut("f").unwrap().layers[1].width = 700.0;
            let count = font.glyph(name).unwrap().layers[0].shapes.len();
            let mut glyph = font.glyph_mut(name).unwrap();
            if *name != "n" {
                glyph.layers[0].width = 600.0 * count as f64;
                glyph.layers[1].width = 700.0 * (count - 1) as f64 + 600.0;
            }
        });
        let was = drawn(&s, name);
        let r = run(&mut s, MAKE, json!({"glyph": name, "shapes": shapes}));
        assert_eq!(drawn(&s, name), was, "{name}: {r}");
        let made = format!("_part.{name}");
        for (layer, (x, off)) in ["light", "bold"].into_iter().zip(placed) {
            let found = parts(&s, name, layer).into_iter().find(|p| p.0 == made).unwrap();
            assert_eq!((found.1, found.3), (*x, *off), "{name}, {layer}: {r}");
        }
        assert_eq!(r["warnings"].as_array().unwrap().len(), *warnings, "{name}: {r}");
    }
}

/// Beside a component of a glyph that the font lacks, the layer cannot be drawn. What becomes a part keeps its place all the same.
#[test]
fn a_part_beside_a_missing_glyph_keeps_its_place() {
    let mut s = session(&[("i", |m| vec![hook(m, 40.0, 0.0, 1.0)]), ("n", |m| [beside_a_path(m), vec![part("gone", 300.0)]].concat())]);
    let r = run(&mut s, MAKE, json!({"glyph": "n", "shapes": [1]}));
    assert_eq!(r["name"], json!("_part.n"), "{r}");
    for layer in ["light", "bold"] {
        assert_eq!(parts(&s, "_part.n", layer), [("i".to_string(), 200.0, false, true)], "{layer}: {r}");
        let places: Vec<(String, f64)> = parts(&s, "n", layer).into_iter().map(|p| (p.0, p.1)).collect();
        assert_eq!(places, [("_part.n".to_string(), 0.0), ("gone".to_string(), 300.0)], "{layer}: {r}");
    }
}

/// An anchor that was placed on an empty accent by hand stays, and the accent gets the one it lacks. The reply says that the
/// accent does not hang by it.
#[test]
fn an_anchor_placed_by_hand_on_an_empty_accent_stays() {
    let glyphs: &[(&str, Drawn)] = &[("e", letter), ("acutecomb", nothing), ("eacute", accented)];
    let mut s = changed(glyphs, |font| {
        for (layer, x) in font.glyph_mut("acutecomb").unwrap().layers.iter_mut().zip([111.0, 122.0]) {
            layer.anchors = vec![Anchor::new("_top", x, 333.0)];
        }
    });
    let was = drawn(&s, "eacute");
    let r = run(&mut s, MAKE, json!({"glyph": "eacute", "shapes": [1]}));
    assert_eq!((&r["name"], r["warnings"].as_array().unwrap().len()), (&json!("acutecomb"), 2), "{r}");
    assert_eq!(drawn(&s, "eacute"), was);
    for (layer, x) in [("light", 111.0), ("bold", 122.0)] {
        assert_eq!(anchor(&s, "acutecomb", layer, "_top"), Some((x, 333.0)), "{layer}");
        assert!(anchor(&s, "acutecomb", layer, "top").is_some(), "{layer}");
    }
}

/// The empty accent stands in another letter too. It hangs there when that letter has the anchor, else the reply names it.
#[test]
fn other_letters_that_show_the_new_accent_out_of_place_are_named() {
    let glyphs: &[(&str, Drawn)] =
        &[("a", letter), ("e", letter), ("acutecomb", nothing), ("aacute", |_| vec![part("a", 0.0), part("acutecomb", 0.0)]), ("eacute", accented)];
    for held in [true, false] {
        let mut s = changed(glyphs, |font| {
            for layer in font.glyph_mut("a").unwrap().layers.iter_mut().filter(|_| held) {
                layer.anchors = vec![Anchor::new("top", 222.0, 490.0)];
            }
        });
        let r = run(&mut s, MAKE, json!({"glyph": "eacute", "shapes": [1]}));
        let named = r["warnings"].as_array().unwrap().iter().filter(|w| w.as_str().unwrap().contains("aacute")).count();
        assert_eq!((named, r["warnings"].as_array().unwrap().len()), if held { (0, 0) } else { (1, 1) }, "{held}: {r}");
    }
}

/// The new accent has an anchor of its own, which holds the next accent in a letter built on this one: the reply names that letter.
#[test]
fn a_letter_whose_accent_follows_the_new_one_is_named() {
    let glyphs: &[(&str, Drawn)] = &[
        ("e", letter),
        ("acutecomb", accent_beside),
        ("ecircumflex", accented),
        ("ecircumflexacute", |_| vec![part("ecircumflex", 0.0), part("acutecomb", 0.0)]),
    ];
    let mut s = changed(glyphs, |font| {
        for (glyph, name) in [("e", "top"), ("acutecomb", "_top")] {
            for layer in &mut font.glyph_mut(glyph).unwrap().layers {
                layer.anchors = vec![Anchor::new(name, 200.0, 480.0)];
            }
        }
    });
    let was = drawn(&s, "ecircumflex");
    let r = run(&mut s, MAKE, json!({"glyph": "ecircumflex", "shapes": [1]}));
    assert_eq!(r["name"], json!("circumflexcomb"), "{r}");
    assert_eq!(drawn(&s, "ecircumflex"), was);
    let named = r["warnings"].as_array().unwrap().iter().filter(|w| w.as_str().unwrap().contains("ecircumflexacute")).count();
    assert_eq!(named, 1, "{r}");
}

#[test]
fn a_locked_empty_accent_is_left_alone() {
    let glyphs: &[(&str, Drawn)] = &[("e", letter), ("acutecomb", nothing), ("eacute", accented)];
    let mut s = changed(glyphs, |font| font.glyph_mut("acutecomb").unwrap().info.locked = true);
    let was = drawn(&s, "eacute");
    let r = run(&mut s, MAKE, json!({"glyph": "eacute", "shapes": [1]}));
    assert_eq!((&r["name"], &r["created"]), (&json!("acutecomb.001"), &json!(true)), "{r}");
    assert_eq!(drawn(&s, "eacute"), was);
}

/// On an intermediate layer of its own the letter gets the anchor there too, and the accent hangs by it.
#[test]
fn an_accent_hangs_on_an_intermediate_layer_too() {
    let mut s = changed(&[("e", letter), ("eacute", accented)], |font| {
        for (glyph, drawing) in [("e", letter as Drawn), ("eacute", accented as Drawn)] {
            let mut middle = Layer::new("light", 600.0);
            middle.id = "middle".into();
            middle.info.attrs.coordinates = PerAxis::as_read(vec![Some(500.0)]);
            middle.shapes = drawing(M { w: 111.0, reach: 44.0, high: 70.0 });
            font.glyph_mut(glyph).unwrap().layers.push(middle);
        }
    });
    let was = drawn(&s, "eacute");
    let r = run(&mut s, MAKE, json!({"glyph": "eacute", "shapes": [1]}));
    assert_eq!((&r["name"], &r["warnings"]), (&json!("acutecomb"), &json!([])), "{r}");
    assert_eq!(drawn(&s, "eacute"), was);
    for layer in ["light", "bold", "middle"] {
        let top = anchor(&s, "e", layer, "top");
        assert!(top.is_some() && anchor(&s, "acutecomb", layer, "_top") == top, "{layer}: {top:?}");
    }
}

/// A part that draws the same but holds the glyph itself on another master would make the glyph contain itself.
#[test]
fn a_part_that_holds_the_glyph_is_not_used() {
    let mut s = changed(&[("x", hooks), ("_part.a", |m| vec![hook(m, 0.0, 0.0, 1.0)])], |font| {
        font.glyph_mut("_part.a").unwrap().layers[1].shapes = vec![part("x", 0.0)];
    });
    let was = drawn(&s, "x");
    let r = run(&mut s, MAKE, json!({"glyph": "x", "shapes": [0], "masters": "own"}));
    assert_eq!((&r["name"], &r["created"]), (&json!("_part.x"), &json!(true)), "{r}");
    assert_eq!(drawn(&s, "x"), was);
}
