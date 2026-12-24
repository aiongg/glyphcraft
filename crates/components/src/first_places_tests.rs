//! The parts of a letter that is built get the anchors they need: `places.marks.first` and the module doc of
//! `first_places.rs`.

use glyphcraft_glyphdata::GlyphData;
use glyphcraft_model::{Anchor, Component, Font, Node, NodeKind, Path, Shape};

use crate::compose::composite_glyph;
use crate::first_places::{drawn_now, follow_drawings, ready_parts};
use crate::metrics::realign;

const MASTER: &str = "m01";

type Box4 = (f64, f64, f64, f64);

fn data() -> GlyphData {
    GlyphData::new().unwrap()
}

/// The starter font (x-height 500, cap height 700) with each glyph drawn as a box, 600 wide, and its anchors.
fn font(glyphs: &[(&str, Option<Box4>, &[(&str, f64, f64)])]) -> Font {
    let mut font = Font::new("First");
    for (name, at, anchors) in glyphs {
        if font.glyph(name).is_none() {
            font.add_glyph(name, Vec::new(), 600.0).unwrap();
        }
        let mut g = font.glyph_mut(name).unwrap();
        let layer = g.layer_mut(MASTER).unwrap();
        layer.width = 600.0;
        layer.shapes = at.iter().map(|b| Shape::Path(Path::rect(b.0, b.1, b.2, b.3))).collect();
        layer.anchors = anchors.iter().map(|(n, x, y)| Anchor::new(*n, *x, *y)).collect();
    }
    font
}

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// Builds `name` in `font` as the commands do; returns the parts that got anchors.
fn build(font: &mut Font, name: &str, parts: &[&str]) -> Vec<String> {
    if font.glyph(name).is_none() {
        font.add_glyph(name, Vec::new(), 600.0).unwrap();
    }
    let parts = strings(parts);
    let given = ready_parts(font, &data(), name, &parts).unwrap();
    let glyph = composite_glyph(font, &data(), name, &parts).unwrap();
    *font.glyph_mut(name).unwrap() = glyph;
    given
}

fn shapes(font: &mut Font, glyph: &str, shapes: Vec<Shape>) {
    font.glyph_mut(glyph).unwrap().layer_mut(MASTER).unwrap().shapes.extend(shapes);
}

/// What the engine does after a command.
fn after(old: &Font, new: Font) -> Font {
    let drawn = drawn_now(old, &new);
    let new = follow_drawings(old, &new, &data(), &drawn).unwrap().unwrap_or(new);
    realign(old, new).unwrap()
}

fn anchors(font: &Font, glyph: &str) -> Vec<(String, f64, f64)> {
    font.glyph(glyph).unwrap().layer(MASTER).unwrap().anchors.iter().map(|a| (a.name.clone(), a.x, a.y)).collect()
}

/// The box of the part `part` of `glyph`, where it stands in the letter.
fn part(font: &Font, glyph: &str, part: usize) -> Box4 {
    let Shape::Component(c) = &font.glyph(glyph).unwrap().layer(MASTER).unwrap().shapes[part] else { panic!("no component") };
    let [.., x, y] = c.affine().as_coeffs();
    let b = kurbo_box(font, &c.glyph);
    (b.0 + x, b.1 + y, b.2 + x, b.3 + y)
}

fn kurbo_box(font: &Font, glyph: &str) -> Box4 {
    let b = glyphcraft_geom::Shape::bounding_box(&font.outline(glyph, MASTER).unwrap());
    (b.x0, b.y0, b.x1, b.y1)
}

const A: Box4 = (100.0, 0.0, 500.0, 700.0);
const O: Box4 = (100.0, 0.0, 500.0, 500.0);

/// A mark keeps the height it was drawn at over the letter it was drawn for, stands in the middle whatever its advance,
/// and goes to the same distance over a letter of the other height. Every mark that goes above, with neither part having
/// an anchor: where it is drawn, and where it stands on A and on o.
#[test]
fn a_mark_stands_as_high_as_it_was_drawn() {
    for mark in ["dotaccentcomb", "acutecomb", "macroncomb", "dieresiscomb", "tildecomb"] {
        for (drawn, on_a, on_o) in [
            // Over the capitals.
            ((250.0, 760.0, 330.0, 840.0), (260.0, 760.0, 340.0, 840.0), (260.0, 560.0, 340.0, 640.0)),
            // On the cap height.
            ((0.0, 700.0, 80.0, 780.0), (260.0, 700.0, 340.0, 780.0), (260.0, 500.0, 340.0, 580.0)),
            // Over the small letters, reaching above the capitals.
            ((0.0, 560.0, 80.0, 840.0), (260.0, 760.0, 340.0, 1040.0), (260.0, 560.0, 340.0, 840.0)),
        ] {
            let mut font = font(&[("A", Some(A), &[]), ("o", Some(O), &[]), (mark, Some(drawn), &[])]);
            assert_eq!(build(&mut font, "one", &["A", mark]), strings(&[mark, "A"]), "{mark} {drawn:?}");
            assert_eq!(build(&mut font, "two", &["o", mark]), strings(&["o"]), "{mark} {drawn:?}");
            assert_eq!((part(&font, "one", 1), part(&font, "two", 1)), (on_a, on_o), "{mark} {drawn:?}");
        }
    }
}

/// A mark goes to the side its kind belongs to.
#[test]
fn a_mark_stands_at_the_side_of_its_kind() {
    for (mark, drawn, there) in [
        // The dot of o͘ touches the line at the right of o.
        ("dotaboverightcomb", (0.0, 520.0, 80.0, 600.0), (500.0, 520.0, 580.0, 600.0)),
        ("horncomb", (0.0, 450.0, 80.0, 560.0), (500.0, 450.0, 580.0, 560.0)),
        ("dotbelowcomb", (0.0, -160.0, 80.0, -80.0), (260.0, -160.0, 340.0, -80.0)),
        ("ogonekcomb", (0.0, -160.0, 80.0, 0.0), (420.0, -160.0, 500.0, 0.0)),
    ] {
        let mut font = font(&[("o", Some(O), &[]), (mark, Some(drawn), &[])]);
        build(&mut font, "one", &["o", mark]);
        assert_eq!(part(&font, "one", 1), there, "{mark}");
    }
}

/// Anchors that are there stay, a part with a name of the font's own gets no other, and a locked one nothing.
#[test]
fn what_a_part_has_stays() {
    let dot = Some((0.0, 560.0, 80.0, 640.0));
    let mut own = font(&[("o", Some(O), &[("top", 310.0, 510.0)]), ("acutecomb", dot, &[("_top", 40.0, 500.0)])]);
    assert!(build(&mut own, "one", &["o", "acutecomb"]).is_empty());
    assert_eq!(anchors(&own, "o"), [("top".to_string(), 310.0, 510.0)]);

    let mut named = font(&[("o", Some(O), &[]), ("acutecomb", dot, &[("_mid", 40.0, 500.0)])]);
    assert!(build(&mut named, "one", &["o", "acutecomb"]).is_empty());

    let mut locked = font(&[("o", Some(O), &[]), ("acutecomb", dot, &[])]);
    locked.glyph_mut("o").unwrap().info.locked = true;
    assert_eq!(build(&mut locked, "one", &["o", "acutecomb"]), strings(&["acutecomb"]));
    assert!(anchors(&locked, "o").is_empty());
}

/// An accent a person moved by hand in another letter would jump to the new anchor: nothing is given then.
#[test]
fn a_mark_placed_by_hand_in_another_letter_does_not_move() {
    let mut font = font(&[("o", Some(O), &[]), ("A", Some(A), &[]), ("acutecomb", Some((0.0, 560.0, 80.0, 640.0)), &[("_top", 40.0, 500.0)])]);
    font.add_glyph("Aacute", Vec::new(), 600.0).unwrap();
    let by_hand = vec![Shape::Component(Component::new("A", 0.0, 0.0)), Shape::Component(Component::new("acutecomb", 290.0, 170.0))];
    shapes(&mut font, "Aacute", by_hand);
    assert!(build(&mut font, "Abreveacute", &["A", "acutecomb"]).is_empty());
    assert_eq!(build(&mut font, "oacute", &["o", "acutecomb"]), strings(&["o"]), "o is in no other letter");
}

/// The first accent of a font: the letter is built with a dot that is not drawn yet. The dot has its place as soon as its
/// outline is closed, and with the second dot of a dieresis the place goes to the middle of both. Once a person moved it,
/// it stays.
#[test]
fn a_mark_drawn_after_the_letter_was_built_gets_its_places() {
    let mut font = font(&[("A", Some(A), &[]), ("dieresiscomb", None, &[])]);
    assert_eq!(build(&mut font, "Adieresis", &["A", "dieresiscomb"]), strings(&["A"]));

    let corner = |x: f64, y: f64| Node::new(x, y, NodeKind::Line);
    let mut open = font.clone();
    shapes(&mut open, "dieresiscomb", vec![Shape::Path(Path::new(false, vec![corner(100.0, 760.0), corner(180.0, 760.0)]))]);
    let open = after(&font, open);
    assert!(anchors(&open, "dieresiscomb").is_empty(), "an outline that is not closed");

    let mut one = font.clone();
    shapes(&mut one, "dieresiscomb", vec![Shape::Path(Path::rect(100.0, 760.0, 180.0, 840.0))]);
    let one = after(&font, one);
    assert_eq!(part(&one, "Adieresis", 1), (260.0, 760.0, 340.0, 840.0));

    let second = || vec![Shape::Path(Path::rect(300.0, 760.0, 380.0, 840.0))];
    let mut two = one.clone();
    shapes(&mut two, "dieresiscomb", second());
    let two = after(&one, two);
    assert_eq!(anchors(&two, "dieresiscomb"), [("_top".to_string(), 240.0, 700.0), ("top".to_string(), 240.0, 840.0)]);
    assert_eq!(part(&two, "Adieresis", 1), (160.0, 760.0, 440.0, 840.0));

    let mut moved = one.clone();
    moved.glyph_mut("dieresiscomb").unwrap().layer_mut(MASTER).unwrap().anchors[0].x = 120.0;
    let moved = after(&one, moved);
    let mut more = moved.clone();
    shapes(&mut more, "dieresiscomb", second());
    assert_eq!(anchors(&after(&moved, more), "dieresiscomb")[0], ("_top".to_string(), 120.0, 700.0));
}

/// A mark that no letter is built with is left as it was drawn.
#[test]
fn a_mark_no_letter_uses_gets_nothing() {
    let old = font(&[("acutecomb", None, &[])]);
    let mut new = old.clone();
    shapes(&mut new, "acutecomb", vec![Shape::Path(Path::rect(0.0, 560.0, 80.0, 640.0))]);
    assert!(anchors(&after(&old, new), "acutecomb").is_empty());
}
