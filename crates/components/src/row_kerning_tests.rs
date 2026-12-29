//! The kerning between the letters of a row (`components.multipleBasesSetSideBySide`).

use std::sync::Arc;

use glyphcraft_model::{Font, KernWrite, Shape};

use crate::align::{align_layer, layer_alignment};
use crate::align_tests::{M, composite, drawn, font, part_at, pos, top_mark};
use crate::metrics::realign;
use crate::propagate::AnchorCache;

fn built_in() -> glyphcraft_glyphdata::GlyphData {
    glyphcraft_glyphdata::GlyphData::new().unwrap()
}

/// Letters `f` 300 wide, `i` and `l` 200, and `f_i` and `f_l` with their letters at the sum of the advances. `i` and `l` are in one group.
fn letters() -> Font {
    let mut f = font(vec![
        drawn("f", 300.0, (20.0, 0.0, 280.0, 700.0), &[]),
        drawn("i", 200.0, (20.0, 0.0, 180.0, 500.0), &[("top", 100.0, 700.0)]),
        drawn("l", 200.0, (20.0, 0.0, 180.0, 700.0), &[]),
        top_mark("acutecomb"),
        composite("f_i", vec![part_at("f", 0.0, 0.0), part_at("i", 300.0, 0.0), part_at("acutecomb", 400.0, 200.0)]),
        composite("f_l", vec![part_at("f", 0.0, 0.0), part_at("l", 300.0, 0.0)]),
    ]);
    for name in ["f_i", "f_l"] {
        f.glyph_mut(name).unwrap().layers[0].width = 500.0;
    }
    f.glyph_mut("f").unwrap().kern_groups.right = Some("f".into());
    for name in ["i", "l"] {
        f.glyph_mut(name).unwrap().kern_groups.left = Some("stem".into());
    }
    f
}

fn kern(f: &mut Font, first: &str, second: &str, value: f64) {
    Arc::make_mut(&mut f.kerning).ltr.apply(&[KernWrite { master: M, first, second, value: Some(value) }]);
}

fn after(old: &Font, edit: impl FnOnce(&mut Font)) -> Font {
    let mut new = old.clone();
    edit(&mut new);
    realign(old, new, &built_in()).unwrap()
}

/// The place of the second letter and the width.
fn row(f: &Font, glyph: &str) -> (f64, f64) {
    let l = &f.glyph(glyph).unwrap().layers[0];
    (pos(l, 1).0, l.width)
}

#[test]
fn an_exception_counts_before_the_group_pair() {
    let grouped = after(&letters(), |f| kern(f, "@MMK_L_f", "@MMK_R_stem", -40.0));
    assert_eq!((row(&grouped, "f_i"), row(&grouped, "f_l")), ((260.0, 460.0), (260.0, 460.0)));
    assert_eq!(pos(&grouped.glyph("f_i").unwrap().layers[0], 2).0, 360.0, "the accent goes with its letter");
    let excepted = after(&grouped, |f| kern(f, "f", "i", 0.0));
    assert_eq!((row(&excepted, "f_i"), row(&excepted, "f_l")), ((300.0, 500.0), (260.0, 460.0)));
    // A letter that leaves the group.
    let left = after(&excepted, |f| f.glyph_mut("l").unwrap().kern_groups.left = None);
    assert_eq!(row(&left, "f_l"), (300.0, 500.0));
}

#[test]
fn a_mirrored_letter_has_no_kerning() {
    let mut f = letters();
    kern(&mut f, "f", "i", -40.0);
    if let Shape::Component(c) = &mut f.glyph_mut("f_i").unwrap().layers[0].shapes[1] {
        c.transform = glyphcraft_model::Transform::Matrix([-1.0, 0.0, 0.0, 1.0, 500.0, 0.0]);
    }
    assert_eq!(align_layer(&f, &built_in(), "f_i", M).unwrap().map(|l| l.width), None);
}

/// Letters that a file has at their advances are where they belong until their kerning is edited.
#[test]
fn a_row_without_its_kerning_is_not_out_of_place() {
    let mut f = letters();
    kern(&mut f, "f", "l", -40.0);
    let glyph = f.glyph("f_l").unwrap();
    let found = layer_alignment(&f, glyph, &glyph.layers[0], &mut AnchorCache::new(&built_in())).unwrap();
    assert_eq!(found.width, Some(500.0));
    let other = after(&f, |f| kern(f, "f", "i", -10.0));
    assert_eq!((row(&other, "f_i"), row(&other, "f_l")), ((290.0, 490.0), (300.0, 500.0)));
}
