//! The parts of a letter that is built get the anchors they need: `places.marks.first` and the module doc of
//! `first_places.rs`.

use glyphcraft_glyphdata::GlyphData;
use glyphcraft_model::{Alignment, Anchor, Component, Font, Node, NodeKind, Path, Shape, Transform};

use crate::compose::composite_glyph;
use crate::first_places::{drawn_now, follow_drawings, ready_parts};
use crate::metrics::realign;

fn built_in() -> glyphcraft_glyphdata::GlyphData {
    glyphcraft_glyphdata::GlyphData::new().unwrap()
}

const MASTER: &str = "m01";

type Box4 = (f64, f64, f64, f64);
/// A glyph by its name, its box and its anchors.
type Boxed<'a> = (&'a str, Option<Box4>, &'a [(&'a str, f64, f64)]);

fn data() -> GlyphData {
    GlyphData::new().unwrap()
}

/// The starter font (x-height 500, cap height 700) with each glyph drawn as a box, 600 wide, and its anchors.
fn font(glyphs: &[Boxed<'_>]) -> Font {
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
    let new = follow_drawings(old, &new, &data(), &drawn).unwrap_or(new);
    realign(old, new, &built_in()).unwrap()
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
            // On the baseline, and across it.
            ((0.0, 0.0, 80.0, 80.0), (260.0, 700.0, 340.0, 780.0), (260.0, 500.0, 340.0, 580.0)),
            ((0.0, -40.0, 80.0, 40.0), (260.0, 700.0, 340.0, 780.0), (260.0, 500.0, 340.0, 580.0)),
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
    assert_eq!(part(&font, "Abreveacute", 1), (290.0, 730.0, 370.0, 810.0), "a new letter of the same parts has it there too");
    assert_eq!(build(&mut font, "oacute", &["o", "acutecomb"]), strings(&["o"]), "o is in no other letter");
}

/// A mark without an anchor at the origin of its letter, with alignment left on. Drawn above or below the letter, at the height
/// for it, it has its place there: a new letter of the same parts has it there too, and one of another base does not move it.
/// Else it lies where adding it put it, and gets its anchors.
#[test]
fn a_mark_at_the_origin_is_placed_when_it_is_drawn_in_its_place() {
    for (mark, drawn, placed) in [
        ("acutecomb", (200.0, 560.0, 280.0, 640.0), true),
        ("dotbelowcomb", (200.0, -160.0, 280.0, -80.0), true),
        // Touches the letter.
        ("cedillacomb", (200.0, -160.0, 280.0, 10.0), true),
        ("acutecomb", (200.0, 420.0, 280.0, 500.0), false),
        // For the capitals.
        ("acutecomb", (200.0, 760.0, 280.0, 840.0), false),
        // Beside the drawing but over the advance, and before the letter, as marks without an advance are drawn.
        ("acutecomb", (0.0, 560.0, 80.0, 640.0), false),
        ("acutecomb", (-280.0, 560.0, -200.0, 640.0), false),
    ] {
        let mut font = font(&[("e", Some(O), &[]), ("c", Some(O), &[]), (mark, Some(drawn), &[])]);
        font.add_glyph("first", Vec::new(), 600.0).unwrap();
        let parts = ["e", mark].iter().map(|part| Shape::Component(Component::new(*part, 0.0, 0.0))).collect();
        shapes(&mut font, "first", parts);
        let before = font.glyph("first").cloned();
        for (name, base) in [("same", "e"), ("other", "c")] {
            let mut font = font.clone();
            let given = build(&mut font, name, &[base, mark]);
            assert_eq!(!given.contains(&mark.to_string()), placed, "{mark} {drawn:?} {name}");
            if placed {
                assert_eq!(font.glyph("first").cloned(), before, "{mark} {drawn:?} {name}");
            }
            if placed && name == "same" {
                assert_eq!(part(&font, name, 1), drawn, "{mark} {drawn:?}");
            }
        }
    }
}

/// `name` in `font`, made of `parts` where each is put, as a letter of an opened font whose places alignment does not know.
fn stated(font: &mut Font, name: &str, parts: &[(&str, f64, f64)]) {
    font.add_glyph(name, Vec::new(), 600.0).unwrap();
    let put = |(part, x, y): &(&str, f64, f64)| {
        let mut c = Component::new(*part, *x, *y);
        c.info.alignment = Alignment::Disabled;
        Shape::Component(c)
    };
    shapes(font, name, parts.iter().map(put).collect());
}

/// A letter of an opened font says where its mark goes on the same base, whatever anchors the mark has: none, one of
/// another kind, or an attaching one the base has no place for. The parts get no anchors, the advance stays that of the
/// base, and the mark stays where it is with the next command.
#[test]
fn a_mark_stands_where_another_letter_of_the_same_parts_has_it() {
    // Drawn high above the letters it is for, as the dots of Arabic fonts are.
    let dots = Some((0.0, 695.0, 200.0, 795.0));
    let low = Some((50.0, -50.0, 550.0, 200.0));
    let none: &[(&str, f64, f64)] = &[];
    for anchors_of_dots in [none, &[("m13", 100.0, 695.0)], &[("_top", 100.0, 695.0)]] {
        for order in [[("beh", 0.0, 0.0), ("dotsabove", 219.0, -434.0)], [("dotsabove", 229.0, -434.0), ("beh", 10.0, 0.0)]] {
            let mut font = font(&[("beh", low, &[]), ("dotsabove", dots, anchors_of_dots)]);
            font.glyph_mut("dotsabove").unwrap().info.category = Some("Mark".into());
            stated(&mut font, "teh", &order);
            assert!(build(&mut font, "new", &["beh", "dotsabove"]).is_empty(), "{anchors_of_dots:?}");
            let at = (219.0, 261.0, 419.0, 361.0);
            assert_eq!(part(&font, "new", 1), at, "{anchors_of_dots:?} {order:?}");
            assert_eq!(font.glyph("new").unwrap().layer(MASTER).unwrap().width, 600.0);
            let mut wider = font.clone();
            wider.glyph_mut("beh").unwrap().layer_mut(MASTER).unwrap().width = 640.0;
            assert_eq!(part(&after(&font, wider), "new", 1), at, "{anchors_of_dots:?} {order:?}");
        }
    }
}

/// Whether every part of `glyph` follows its anchors.
fn follows(font: &Font, glyph: &str) -> bool {
    let layer = font.glyph(glyph).unwrap().layer(MASTER).unwrap();
    layer.shapes.iter().all(|s| matches!(s, Shape::Component(c) if c.info.alignment == Alignment::Default))
}

/// A mark the font places without an anchor goes, on a letter that lacks it, as far from the letter's other marks as on the
/// letters that have both. An anchor `top` the letter has for other marks says nothing of it, and what was built before
/// changes nothing.
#[test]
fn a_mark_stands_beside_the_other_marks_as_on_the_letters_that_have_both() {
    let (dot, two) = ("dotabove-ar", "twodotshorizontalabove-ar");
    let ways: [&[(&str, &str)]; 3] = [&[("new", "reh-ar")], &[("first", "ain-ar"), ("new", "reh-ar")], &[("new", "reh-ar"), ("last", "ain-ar")]];
    for way in ways {
        let mut font = font(&[
            ("reh-ar", Some((-20.0, -204.0, 421.0, 341.0)), &[("top", 229.0, -25.0)]),
            ("hah-ar", Some((68.0, -287.0, 619.0, 381.0)), &[]),
            ("ain-ar", Some((73.0, -286.0, 629.0, 464.0)), &[]),
            (dot, Some((0.0, 748.0, 136.0, 886.0)), &[]),
            (two, Some((0.0, 748.0, 277.0, 891.0)), &[]),
        ]);
        for mark in [dot, two] {
            font.glyph_mut(mark).unwrap().info.category = Some("Mark".into());
        }
        stated(&mut font, "khah", &[("hah-ar", 0.0, 0.0), (dot, 268.0, -305.0)]);
        stated(&mut font, "hahtwo", &[("hah-ar", 0.0, 0.0), (two, 198.0, -315.0)]);
        stated(&mut font, "rehtwo", &[("reh-ar", 0.0, 0.0), (two, 61.0, -360.0)]);
        for (name, base) in way {
            assert!(build(&mut font, name, &[base, dot]).is_empty(), "{way:?}");
        }
        // At 61 + 268 - 198 and -360 - 305 + 315.
        assert_eq!(part(&font, "new", 1), (131.0, 398.0, 267.0, 536.0), "{way:?}");
    }
}

/// A letter of the same two parts is asked before the anchors of the parts. One that has the mark where they put it leaves
/// it to them, and the letter that is built is not asked about itself.
#[test]
fn a_letter_of_the_same_parts_counts_more_than_the_anchors() {
    for (other, at, there, by_anchors) in [("zain", 131.0, 131.0, false), ("zain", 160.4, 160.0, true), ("new", 131.0, 160.0, true)] {
        let mut font = font(&[
            ("reh-ar", Some((-20.0, -204.0, 421.0, 341.0)), &[("top", 228.0, 398.0)]),
            ("dotabove-ar", Some((0.0, 748.0, 136.0, 886.0)), &[("_top", 68.0, 748.0)]),
        ]);
        font.glyph_mut("dotabove-ar").unwrap().info.category = Some("Mark".into());
        stated(&mut font, other, &[("reh-ar", 0.0, 0.0), ("dotabove-ar", at, -350.0)]);
        assert!(build(&mut font, "new", &["reh-ar", "dotabove-ar"]).is_empty());
        assert_eq!(part(&font, "new", 1), (there, 398.0, there + 136.0, 536.0), "{other} {at}");
        assert_eq!(follows(&font, "new"), by_anchors, "{other} {at}");
    }
}

/// A mark made of a turned part has the part's places at its sides. The first letter built with it gives it its own, so
/// that it stands upright over the middle; where a letter hangs by such a side already, none moves.
#[test]
fn a_mark_made_of_a_turned_part_stands_over_its_letter() {
    let mut font = font(&[
        ("o", Some(O), &[("top", 300.0, 500.0)]),
        ("macroncomb", Some((100.0, 560.0, 300.0, 600.0)), &[("_top", 200.0, 500.0), ("top", 200.0, 600.0)]),
        ("verticallineabovecomb", None, &[]),
    ]);
    let mut quarter = Component::new("macroncomb", 0.0, 0.0);
    // Its `_top` comes to (280, 580).
    quarter.transform = Transform::Matrix([0.0, 1.0, -1.0, 0.0, 780.0, 380.0]);
    shapes(&mut font, "verticallineabovecomb", vec![Shape::Component(quarter)]);
    let mut before = font.clone();
    assert_eq!(build(&mut font, "one", &["o", "verticallineabovecomb"]), strings(&["verticallineabovecomb"]));
    assert_eq!(part(&font, "one", 1), (280.0, 480.0, 320.0, 680.0));

    before.add_glyph("other", Vec::new(), 600.0).unwrap();
    shapes(
        &mut before,
        "other",
        vec![Shape::Component(Component::new("o", 0.0, 0.0)), Shape::Component(Component::new("verticallineabovecomb", 20.0, -80.0))],
    );
    assert!(build(&mut before, "one", &["o", "verticallineabovecomb"]).is_empty());
    assert_eq!(part(&before, "one", 1), part(&before, "other", 1));
}

/// One dot drawn for the letters with a dot above and for those with a dot below, as in many Arabic fonts: the letter that
/// has it on the side of the mark is asked, whichever comes first, and only such letters say where it goes on a new base.
/// The side is that of the mark's name, else that of its drawing.
#[test]
fn a_letter_with_the_mark_on_the_other_side_is_not_asked() {
    let hah = Some((60.0, 0.0, 540.0, 340.0));
    for (dot, drawn, above) in [
        ("dotabove-ar", (0.0, 748.0, 136.0, 886.0), true),
        ("dot", (0.0, 748.0, 136.0, 886.0), true),
        ("dotbelow-ar", (0.0, -238.0, 136.0, -100.0), false),
        ("dot", (0.0, -238.0, 136.0, -100.0), false),
    ] {
        // Where the dot stands above and below the letter, whatever height it is drawn at.
        let (up, down) = ((224.0, 418.0 - drawn.1), (283.0, -183.0 - drawn.1));
        for below_first in [true, false] {
            let mut font = font(&[("hah-ar", hah, &[]), ("ain-ar", hah, &[]), (dot, Some(drawn), &[])]);
            font.glyph_mut(dot).unwrap().info.category = Some("Mark".into());
            let mut letters = [("khah", up), ("jeem", down)];
            if below_first {
                letters.reverse();
            }
            for (name, (x, y)) in letters {
                stated(&mut font, name, &[("hah-ar", 0.0, 0.0), (dot, x, y)]);
            }
            build(&mut font, "new", &["hah-ar", dot]);
            let (x, y) = if above { (224.0, 418.0) } else { (283.0, -183.0) };
            assert_eq!(part(&font, "new", 1), (x, y, x + 136.0, y + 138.0), "{dot} {drawn:?} {below_first}");
            // A letter of the same shape without one of its own: a dot the table knows goes to the same place.
            if dot != "dot" {
                build(&mut font, "other", &["ain-ar", dot]);
                assert_eq!(part(&font, "other", 1), (x, y, x + 136.0, y + 138.0), "{dot} {below_first}");
            }
        }
    }
}

/// Two marks on one letter: one of the other side has its place from its own letter, one of the same side stands on
/// the first instead.
#[test]
fn a_second_mark_of_the_same_side_stands_on_the_first() {
    let mut font = font(&[
        ("o", Some(O), &[]),
        ("acutecomb", Some((0.0, 560.0, 80.0, 640.0)), &[]),
        ("gravecomb", Some((0.0, 560.0, 80.0, 640.0)), &[]),
        ("dotbelowcomb", Some((0.0, -160.0, 80.0, -80.0)), &[]),
    ]);
    stated(&mut font, "oacute", &[("o", 0.0, 0.0), ("acutecomb", 250.0, 20.0)]);
    stated(&mut font, "ograve", &[("o", 0.0, 0.0), ("gravecomb", 270.0, 20.0)]);
    stated(&mut font, "odotbelow", &[("o", 0.0, 0.0), ("dotbelowcomb", 280.0, -10.0)]);
    let mut other = font.clone();
    build(&mut other, "one", &["o", "acutecomb", "dotbelowcomb"]);
    assert_eq!((part(&other, "one", 1), part(&other, "one", 2)), ((250.0, 580.0, 330.0, 660.0), (280.0, -170.0, 360.0, -90.0)));
    build(&mut font, "two", &["o", "acutecomb", "gravecomb"]);
    assert_eq!(part(&font, "two", 1), (250.0, 580.0, 330.0, 660.0));
    // As far above the acute as the grave stands above o, 80, and as far left of its middle as it stands on o.
    assert_eq!(part(&font, "two", 2), (260.0, 740.0, 340.0, 820.0));
}

/// On a base no letter says anything about, a mark without an attaching anchor stands as far from the usual place as it
/// does in the letters that have it. The letters of the font do not move.
#[test]
fn a_mark_on_a_new_base_stands_as_in_the_letters_that_have_it() {
    let mut font = font(&[("o", Some(O), &[]), ("n", Some((60.0, 0.0, 340.0, 500.0)), &[]), ("dotaccentcomb", Some((0.0, 695.0, 80.0, 775.0)), &[])]);
    stated(&mut font, "odotaccent", &[("o", 0.0, 0.0), ("dotaccentcomb", 260.0, -105.0)]);
    let before = font.glyph("odotaccent").cloned();
    assert!(build(&mut font, "ndotaccent", &["n", "dotaccentcomb"]).is_empty());
    // 90 above the x-height on o; the middle on both.
    assert_eq!(part(&font, "ndotaccent", 1), (160.0, 590.0, 240.0, 670.0));
    assert_eq!(font.glyph("odotaccent").cloned(), before);
}

/// The first accent of a font: the letter is built with a dot that is not drawn yet. The dot has its place as soon as its
/// outline is closed, and with the second dot of a dieresis the place goes to the middle of both. Once a person moved it,
/// it stays.
#[test]
fn a_mark_drawn_after_the_letter_was_built_gets_its_places() {
    let mut font = font(&[("A", Some(A), &[]), ("dieresiscomb", None, &[])]);
    assert_eq!(build(&mut font, "Adieresis", &["A", "dieresiscomb"]), strings(&["dieresiscomb", "A"]));
    let empty = anchors(&font, "dieresiscomb");

    let corner = |x: f64, y: f64| Node::new(x, y, NodeKind::Line);
    let mut open = font.clone();
    shapes(&mut open, "dieresiscomb", vec![Shape::Path(Path::new(false, vec![corner(100.0, 760.0), corner(180.0, 760.0)]))]);
    let open = after(&font, open);
    assert_eq!(anchors(&open, "dieresiscomb"), empty, "an outline that is not closed");
    // Closing the outline that was begun is the first whole drawing.
    let mut closed = open.clone();
    closed.glyph_mut("dieresiscomb").unwrap().layer_mut(MASTER).unwrap().shapes = vec![Shape::Path(Path::rect(100.0, 760.0, 180.0, 840.0))];
    assert_eq!(part(&after(&open, closed), "Adieresis", 1), (260.0, 760.0, 340.0, 840.0));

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

/// The places a mark got while it was empty follow its first drawing, also when its width changed since. One that a person moved
/// sideways stays, and the others with it.
#[test]
fn an_empty_mark_keeps_an_anchor_that_was_moved_sideways() {
    let mut font = font(&[("A", Some(A), &[]), ("acutecomb", None, &[])]);
    build(&mut font, "Aacute", &["A", "acutecomb"]);
    for (case, by, follows) in [("the width changed", [40.0, 40.0], true), ("one was moved", [40.0, 0.0], false)] {
        let mut old = font.clone();
        for (anchor, by) in old.glyph_mut("acutecomb").unwrap().layer_mut(MASTER).unwrap().anchors.iter_mut().zip(by) {
            anchor.x += by;
        }
        let was = anchors(&old, "acutecomb");
        let mut new = old.clone();
        shapes(&mut new, "acutecomb", vec![Shape::Path(Path::rect(100.0, 760.0, 180.0, 840.0))]);
        assert_eq!(anchors(&after(&old, new), "acutecomb") != was, follows, "{case}");
    }
}

/// A drawing that cannot be read, for a part the font lacks, gets no anchors and stops nothing: what else was drawn in the
/// same step gets its own, and a letter is built with it.
#[test]
fn a_drawing_with_a_part_the_font_lacks_is_left_alone() {
    let lost = || Shape::Component(Component::new("extra", 0.0, 0.0));
    let dot = Path::rect(100.0, 760.0, 180.0, 840.0);
    let mut old = font(&[("A", None, &[]), ("dotaccentcomb", None, &[]), ("acutecomb", None, &[])]);
    build(&mut old, "one", &["A", "dotaccentcomb"]);
    build(&mut old, "two", &["A", "acutecomb"]);
    let empty = anchors(&old, "acutecomb");
    let mut new = old.clone();
    shapes(&mut new, "A", vec![Shape::Path(Path::rect(100.0, 0.0, 500.0, 700.0)), lost()]);
    shapes(&mut new, "acutecomb", vec![lost()]);
    shapes(&mut new, "dotaccentcomb", vec![Shape::Path(dot)]);
    let new = follow_drawings(&old, &new, &data(), &drawn_now(&old, &new)).unwrap();
    assert!(anchors(&new, "A").is_empty());
    assert_eq!(anchors(&new, "acutecomb"), empty);
    assert_eq!(anchors(&new, "dotaccentcomb").len(), 2);

    let mut font = font(&[("A", Some(A), &[]), ("gravecomb", Some((100.0, 760.0, 180.0, 840.0)), &[])]);
    shapes(&mut font, "A", vec![lost()]);
    assert_eq!(build(&mut font, "three", &["A", "gravecomb"]), strings(&["gravecomb"]));
}

/// A mark that no letter is built with is left as it was drawn.
#[test]
fn a_mark_no_letter_uses_gets_nothing() {
    let old = font(&[("acutecomb", None, &[])]);
    let mut new = old.clone();
    shapes(&mut new, "acutecomb", vec![Shape::Path(Path::rect(0.0, 560.0, 80.0, 640.0))]);
    assert!(anchors(&after(&old, new), "acutecomb").is_empty());
}

/// The anchors a new mark has from the start go where it is drawn, as in [`crate::first_places`], without a letter too.
#[test]
fn the_first_anchors_of_a_new_mark_follow_its_drawing() {
    let mut old = font(&[("acutecomb", None, &[])]);
    let first = crate::default_anchors::default_anchors(&old, &data(), "acutecomb", MASTER).unwrap();
    old.glyph_mut("acutecomb").unwrap().layer_mut(MASTER).unwrap().anchors = first;
    let mut new = old.clone();
    shapes(&mut new, "acutecomb", vec![Shape::Path(Path::rect(0.0, 560.0, 80.0, 640.0))]);
    assert_eq!(anchors(&after(&old, new), "acutecomb"), [("_top".to_string(), 40.0, 500.0), ("top".to_string(), 40.0, 640.0)]);
}

/// Capitals that have the mark take the form for capitals with its first drawing, small letters and locked ones don't. The
/// plain mark that is chosen again later stays.
#[test]
fn capitals_take_a_form_when_it_is_drawn() {
    let accent = Some((0.0, 560.0, 80.0, 640.0));
    let mut old = font(&[("A", Some(A), &[]), ("a", Some(A), &[]), ("acutecomb", accent, &[]), ("acutecomb.case", None, &[])]);
    for (name, base) in [("Aacute", "A"), ("aacute", "a"), ("Aacute.alt", "A")] {
        build(&mut old, name, &[base, "acutecomb"]);
    }
    old.glyph_mut("Aacute.alt").unwrap().info.locked = true;
    let mark = |font: &Font, glyph: &str| {
        let Shape::Component(c) = &font.glyph(glyph).unwrap().layer(MASTER).unwrap().shapes[1] else { panic!("no component") };
        c.glyph.clone()
    };
    let mut new = old.clone();
    shapes(&mut new, "acutecomb.case", vec![Shape::Path(Path::rect(0.0, 760.0, 80.0, 800.0))]);
    let new = after(&old, new);
    let marks = ["Aacute", "aacute", "Aacute.alt"].map(|name| mark(&new, name));
    assert_eq!(marks, ["acutecomb.case", "acutecomb", "acutecomb"]);

    let mut plain = new.clone();
    build(&mut plain, "Aacute", &["A", "acutecomb"]);
    let mut more = plain.clone();
    shapes(&mut more, "acutecomb.case", vec![Shape::Path(Path::rect(0.0, 820.0, 80.0, 840.0))]);
    assert_eq!(mark(&after(&plain, more), "Aacute"), "acutecomb");
}

/// A mark without a drawing takes no room beside its letter and has its place on it, whatever side it belongs to, a
/// second one behind the first. So has one whose letter is not drawn either, once that is. Drawn, it stands as any other.
#[test]
fn an_empty_mark_stands_on_its_letter() {
    let at = |font: &Font, glyph: &str, i: usize| {
        let Shape::Component(c) = &font.glyph(glyph).unwrap().layer(MASTER).unwrap().shapes[i] else { panic!("no component") };
        let [.., x, y] = c.affine().as_coeffs();
        (x, y)
    };
    let width = |font: &Font| font.glyph("one").unwrap().layer(MASTER).unwrap().width;
    // The marks, the anchor each attaches by, and where the last one's stands on o.
    for (marks, own, place) in [
        (&["acutecomb"][..], "_top", (300.0, 500.0)),
        (&["dotbelowcomb"], "_bottom", (300.0, 0.0)),
        (&["dieresiscomb", "macroncomb"], "_top", (300.0, 700.0)),
        (&["dotbelowcomb", "circumflexcomb"], "_top", (300.0, 500.0)),
        (&["ogonekcomb"], "_ogonek", (500.0, 0.0)),
        (&["horncomb"], "_topright", (500.0, 500.0)),
    ] {
        for letter in [Some(O), None] {
            let mut all: Vec<Boxed<'_>> = vec![("o", letter, &[][..])];
            all.extend(marks.iter().map(|mark| (*mark, None, &[][..])));
            let mut font = font(&all);
            let parts: Vec<&str> = std::iter::once("o").chain(marks.iter().copied()).collect();
            build(&mut font, "one", &parts);
            assert_eq!(width(&font), 600.0, "{marks:?} {letter:?}");
            if letter.is_none() {
                let mut drawn = font.clone();
                shapes(&mut drawn, "o", vec![Shape::Path(Path::rect(O.0, O.1, O.2, O.3))]);
                font = after(&font, drawn);
                assert_eq!(width(&font), 600.0, "{marks:?}");
            }
            let last = marks[marks.len() - 1];
            let (_, x, y) = anchors(&font, last).into_iter().find(|(name, ..)| name == own).unwrap();
            let (by_x, by_y) = at(&font, "one", marks.len());
            assert_eq!((by_x + x, by_y + y), place, "{marks:?} {letter:?}");
        }
    }
}
