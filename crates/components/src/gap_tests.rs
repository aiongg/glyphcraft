//! The gaps that a row of bases has between them stay when a base is edited (`components.multipleBasesSetSideBySide`).

use glyphcraft_model::{Anchor, Font, Glyph, Shape, rename_glyphs};

use crate::align::align_layer;
use crate::align_tests::{M, composite, drawn, font, part_at, pos, top_mark};
use crate::metrics::{derived_metrics, derived_metrics_since, realign, side_sources};

fn built_in() -> glyphcraft_glyphdata::GlyphData {
    glyphcraft_glyphdata::GlyphData::new().unwrap()
}

/// A composite with the width `width`.
fn row(name: &str, parts: &[(&str, f64)], width: f64) -> Glyph {
    let mut g = composite(name, parts.iter().map(|(glyph, x)| part_at(glyph, *x, 0.0)).collect());
    g.layers[0].width = width;
    g
}

/// Letters `f` 300 wide, `i` 200 with a `top` anchor, and `n` 500, `s` 300 with `#exit` and `t` 200 with `#entry`, and rows of them.
fn rows() -> Font {
    font(vec![
        drawn("f", 300.0, (20.0, 0.0, 280.0, 700.0), &[]),
        drawn("i", 200.0, (20.0, 0.0, 180.0, 500.0), &[("top", 100.0, 700.0)]),
        drawn("n", 500.0, (20.0, 0.0, 480.0, 500.0), &[]),
        drawn("s", 300.0, (20.0, 0.0, 280.0, 500.0), &[("#exit", 300.0, 0.0)]),
        drawn("t", 200.0, (20.0, 0.0, 180.0, 500.0), &[("#entry", 0.0, 0.0)]),
        top_mark("acutecomb"),
        row("plain", &[("f", 0.0), ("i", 300.0)], 500.0),
        row("kerned", &[("f", 0.0), ("i", 260.0)], 460.0),
        // Three equal letters, 20 closer and 30 further.
        row("three", &[("n", 0.0), ("n", 480.0), ("n", 1010.0)], 1510.0),
        composite_with_mark(),
        // `t` hangs on `s`; `n` stands 20 closer.
        row("joined", &[("s", 0.0), ("t", 300.0), ("n", 480.0)], 980.0),
        // Not what alignment and a gap make: a width that is not the end, a first letter off the edge, and one before the first.
        row("stale", &[("f", 0.0), ("i", 260.0)], 777.0),
        row("shifted", &[("f", 5.0), ("i", 265.0)], 465.0),
        row("before", &[("f", 0.0), ("i", -10.0)], 190.0),
        row("unjoined", &[("s", 0.0), ("t", 280.0)], 480.0),
    ])
}

fn composite_with_mark() -> Glyph {
    let mut g = row("marked", &[("f", 0.0), ("i", 260.0)], 460.0);
    g.layers[0].shapes.push(Shape::Component(part_at("acutecomb", 360.0, 200.0)));
    g
}

fn after(old: &Font, edit: impl FnOnce(&mut Font)) -> Font {
    let mut new = old.clone();
    edit(&mut new);
    realign(old, new, &built_in()).unwrap()
}

fn widen(f: &mut Font, glyph: &str, by: f64) {
    let mut g = f.glyph_mut(glyph).unwrap();
    let l = &mut g.layers[0];
    l.width += by;
    for anchor in l.anchors.iter_mut().filter(|a| a.name == "#exit") {
        anchor.x += by;
    }
}

/// The horizontal places of the components of `glyph`, and its width.
#[track_caller]
fn assert_row(f: &Font, glyph: &str, places: &[f64], width: f64, case: &str) {
    let l = &f.glyph(glyph).unwrap().layers[0];
    let got: Vec<f64> = (0..l.shapes.len()).map(|i| pos(l, i).0).collect();
    assert_eq!((got.as_slice(), l.width), (places, width), "{glyph}, {case}");
}

#[test]
fn an_edited_base_leaves_the_gaps_of_a_row() {
    type Rows = &'static [(&'static str, &'static [f64], f64)];
    let cases: [(&[&str], Rows); 6] = [
        (&["f"], &[("plain", &[0.0, 310.0], 510.0), ("kerned", &[0.0, 270.0], 470.0), ("marked", &[0.0, 270.0, 370.0], 470.0)]),
        (&["i"], &[("plain", &[0.0, 300.0], 510.0), ("kerned", &[0.0, 260.0], 470.0)]),
        (&["f", "i"], &[("plain", &[0.0, 310.0], 520.0), ("kerned", &[0.0, 270.0], 480.0)]),
        (&["n"], &[("three", &[0.0, 490.0, 1030.0], 1540.0), ("joined", &[0.0, 300.0, 480.0], 990.0), ("kerned", &[0.0, 260.0], 460.0)]),
        (&["s"], &[("joined", &[0.0, 310.0, 490.0], 990.0), ("unjoined", &[0.0, 310.0], 510.0)]),
        // A row that did not agree with itself is laid out without gaps.
        (&["f"], &[("stale", &[0.0, 310.0], 510.0), ("shifted", &[0.0, 310.0], 510.0), ("before", &[0.0, 310.0], 510.0)]),
    ];
    let old = rows();
    for (edited, wanted) in cases {
        let new = after(&old, |f| edited.iter().for_each(|glyph| widen(f, glyph, 10.0)));
        for (glyph, places, width) in wanted {
            assert_row(&new, glyph, places, *width, &format!("{edited:?} edited"));
        }
        // What an edit leaves is where the next one starts.
        let back = after(&new, |f| edited.iter().for_each(|glyph| widen(f, glyph, -10.0)));
        for glyph in ["kerned", "three", "marked", "joined"] {
            assert_eq!(back.glyph(glyph).unwrap().layers, old.glyph(glyph).unwrap().layers, "{glyph}, {edited:?} edited back");
        }
    }
}

#[test]
fn a_gap_belongs_to_two_neighbours() {
    let old = rows();
    let edit = |glyph: &str, edit: &dyn Fn(&mut Vec<Shape>)| after(&old, |f| edit(&mut f.glyph_mut(glyph).unwrap().layers[0].shapes));
    let letter = |glyph: &str, x: f64| Shape::Component(part_at(glyph, x, 0.0));

    let new = edit("kerned", &|shapes| shapes[1] = letter("n", 260.0));
    assert_row(&new, "kerned", &[0.0, 300.0], 800.0, "another letter in the place of `i`");
    let new = edit("kerned", &|shapes| shapes.push(letter("n", 460.0)));
    assert_row(&new, "kerned", &[0.0, 260.0, 460.0], 960.0, "a letter added behind");
    let new = edit("three", &|shapes| drop(shapes.remove(0)));
    assert_row(&new, "three", &[0.0, 530.0], 1030.0, "the first of three equal letters taken out");
    let new = edit("three", &|shapes| shapes.insert(0, letter("f", 0.0)));
    assert_row(&new, "three", &[0.0, 300.0, 780.0, 1310.0], 1810.0, "a letter put before");
    let new = edit("kerned", &|shapes| shapes[1] = letter("i", 270.0));
    assert_row(&new, "kerned", &[0.0, 300.0], 500.0, "`i` moved by hand");
    let new = edit("kerned", &|shapes| shapes[1] = letter("i", 300.0));
    assert_row(&new, "kerned", &[0.0, 300.0], 500.0, "laid out anew, as Enable Automatic Alignment does");

    let new = after(&old, |f| f.glyph_mut("i").unwrap().info.category = Some("Symbol".into()));
    assert_row(&new, "kerned", &[0.0, 260.0], 460.0, "`i` is a symbol now");
}

#[test]
fn a_renamed_glyph_keeps_its_gaps() {
    let old = rows();
    for renamed in [("f", "f.wide"), ("i", "idotted"), ("kerned", "f_i")] {
        let new = after(&old, |f| {
            rename_glyphs(f, &[(renamed.0.into(), renamed.1.into())]).unwrap();
            f.glyph_mut(renamed.1).unwrap().info.category = Some("Letter".into());
            let f_now = if renamed.0 == "f" { renamed.1 } else { "f" };
            widen(f, f_now, 10.0);
        });
        let kerned = if renamed.0 == "kerned" { renamed.1 } else { "kerned" };
        assert_row(&new, kerned, &[0.0, 270.0], 470.0, &format!("{renamed:?}"));
    }
}

/// A base edited while a row was locked leaves what looks like a gap, so an unlocked row is laid out without any.
#[test]
fn an_unlocked_row_catches_up_with_its_bases() {
    let lock = |f: &mut Font, on: bool| f.glyph_mut("plain").unwrap().info.locked = on;
    let locked = after(&rows(), |f| lock(f, true));
    let edited = after(&locked, |f| widen(f, "f", 10.0));
    assert_row(&edited, "plain", &[0.0, 300.0], 500.0, "locked");
    assert_row(&after(&edited, |f| lock(f, false)), "plain", &[0.0, 310.0], 510.0, "unlocked");
}

/// Each step of a drag is aligned as it is made, and the whole drag once more against the font it began with.
#[test]
fn a_drag_leaves_the_gaps_from_its_first_step_to_its_end() {
    let start = rows();
    let mut now = start.clone();
    for step in 1..4 {
        now = after(&now, |f| widen(f, "f", 10.0));
        assert_row(&now, "kerned", &[0.0, 260.0 + 10.0 * f64::from(step)], 460.0 + 10.0 * f64::from(step), "a step");
    }
    let end = realign(&start, now, &built_in()).unwrap();
    assert_row(&end, "kerned", &[0.0, 290.0], 490.0, "the end");
    assert_row(&end, "marked", &[0.0, 290.0, 390.0], 490.0, "the end");
}

#[test]
fn the_metrics_shown_are_those_of_the_row_with_its_gaps() {
    let old = rows();
    let data = built_in();
    let width = |before: &Font, now: &Font| derived_metrics_since(before, now, &data, "kerned", M).unwrap().unwrap().width;
    let shown = derived_metrics(&old, &data, "kerned", M).unwrap().unwrap();
    assert_eq!((shown.width, shown.lsb, shown.rsb), (460.0, Some(20.0), Some(20.0)));
    assert_eq!(side_sources(&old, &data, "kerned", M).unwrap(), Some(["f".to_string(), "i".to_string()]));
    // An offset key that is stored and not yet followed.
    let mut keyed = old.clone();
    keyed.glyph_mut("kerned").unwrap().info.metrics_keys.left = Some("=+20".into());
    assert_eq!(width(&old, &keyed), 480.0);
    let keyed = realign(&old, keyed, &data).unwrap();
    assert_row(&keyed, "kerned", &[20.0, 280.0], 480.0, "an offset key");
    assert_eq!(width(&keyed, &keyed), 480.0);
}

/// Without a font to compare with, as for a layer that is made, the bases stand at the sum of their advances.
#[test]
fn a_layer_laid_out_alone_has_no_gaps() {
    let l = align_layer(&rows(), &built_in(), "kerned", M).unwrap().unwrap();
    assert_eq!((pos(&l, 1).0, l.width), (300.0, 500.0));
}

/// A base with an anchor that moves takes its mark along, and the gap before the base stays.
#[test]
fn a_gap_and_an_anchor_that_moves_do_not_meet() {
    let new = after(&rows(), |f| f.glyph_mut("i").unwrap().layers[0].anchors = vec![Anchor::new("top", 120.0, 700.0)]);
    assert_row(&new, "marked", &[0.0, 260.0, 380.0], 460.0, "`top` of `i` moved by 20");
}

/// Letters, places and widths scaled together, as when the units per em change, each rounded on its own.
#[test]
fn gaps_scale_with_the_letters() {
    let old = rows();
    for scale in [2.0, 0.5, 1.024] {
        let by = |v: f64| (v * scale).round();
        let new = after(&old, |f| {
            for name in ["f", "i", "n", "plain", "kerned", "three"] {
                let mut g = f.glyph_mut(name).unwrap();
                let l = &mut g.layers[0];
                l.width = by(l.width);
                for shape in &mut l.shapes {
                    if let Shape::Component(c) = shape {
                        *c = part_at(&c.glyph.clone(), by(c.affine().as_coeffs()[4]), 0.0);
                    }
                }
            }
        });
        assert_row(&new, "plain", &[0.0, by(300.0)], by(300.0) + by(200.0), &format!("{scale}"));
        assert_row(&new, "kerned", &[0.0, by(260.0)], by(260.0) + by(200.0), &format!("{scale}"));
        assert_row(&new, "three", &[0.0, by(480.0), by(1010.0)], by(1010.0) + by(500.0), &format!("{scale}"));
    }
}
