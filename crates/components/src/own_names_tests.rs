//! Set Anchors by the font's own names (`glyph.setAnchors`): a font whose capitals and k have `UCtop`, and marks for them
//! that attach by `_UCtop`.

use glyphcraft_glyphdata::{GlyphData, Record};
use glyphcraft_model::{Anchor, Component, Font, Layer, Path, Shape};

use crate::default_anchors::{default_anchors, font_anchors};
use crate::own_names::OwnNames;

const MASTER: &str = "m01";

fn data() -> GlyphData {
    GlyphData::new().unwrap()
}

fn layer(font: &mut Font, glyph: &str, id: &str, anchors: &[(&str, f64, f64)]) {
    if font.glyph(glyph).is_none() {
        font.add_glyph(glyph, Vec::new(), 600.0).unwrap();
    }
    let mut g = font.glyph_mut(glyph).unwrap();
    if g.layer_mut(id).is_none() {
        g.layers.push(Layer::new(id, 600.0));
    }
    let layer = g.layer_mut(id).unwrap();
    layer.shapes = vec![Shape::Path(Path::rect(100.0, 0.0, 500.0, 700.0))];
    layer.anchors = anchors.iter().map(|(name, x, y)| Anchor::new(*name, *x, *y)).collect();
}

/// Marks for small letters and for capitals; A, B, C and k with `UCtop`, a, b and c with `top`.
fn own_font() -> Font {
    let mut font = Font::new("Own");
    layer(&mut font, "acutecomb", MASTER, &[("_top", 300.0, 500.0), ("top", 300.0, 700.0)]);
    layer(&mut font, "gravecomb", MASTER, &[("_top", 300.0, 500.0)]);
    layer(&mut font, "acutecomb.case", MASTER, &[("_UCtop", 300.0, 700.0)]);
    layer(&mut font, "dotbelowcomb", MASTER, &[("_bottom", 300.0, 0.0)]);
    for name in ["A", "B", "C", "k"] {
        layer(&mut font, name, MASTER, &[("UCtop", 310.0, 710.0)]);
    }
    for name in ["a", "b", "c"] {
        layer(&mut font, name, MASTER, &[("top", 310.0, 510.0)]);
    }
    font
}

/// What Set Anchors adds to `glyph`.
fn added(font: &Font, data: &GlyphData, glyph: &str, id: &str) -> Vec<String> {
    let own = OwnNames::of(font, data);
    font_anchors(font, data, &own, glyph, id).unwrap().into_iter().map(|a| a.name).collect()
}

#[test]
fn a_place_the_letter_has_under_another_name_is_not_added() {
    let font = own_font();
    assert_eq!(added(&font, &data(), "A", MASTER), ["bottom", "ogonek"]);
    assert_eq!(added(&font, &data(), "k", MASTER), ["bottom"], "k is a small letter with the place of a capital");
    assert_eq!(added(&font, &data(), "a", MASTER), ["bottom", "ogonek"]);
    assert_eq!(added(&font, &data(), "acutecomb.case", MASTER), ["top"], "the mark attaches already");
}

#[test]
fn a_letter_without_the_place_gets_the_name_of_its_case() {
    let mut font = own_font();
    for name in ["M", "n", "gravecomb.case"] {
        layer(&mut font, name, MASTER, &[]);
    }
    assert_eq!(added(&font, &data(), "M", MASTER), ["UCtop", "bottom"]);
    assert_eq!(added(&font, &data(), "n", MASTER), ["top", "bottom"]);
    assert_eq!(added(&font, &data(), "gravecomb.case", MASTER), ["_UCtop", "top"]);
    let own = OwnNames::of(&font, &data());
    let places = font_anchors(&font, &data(), &own, "M", MASTER).unwrap();
    assert_eq!((places[0].x, places[0].y), (300.0, 700.0), "UCtop stands where top would");
    // One that is there under the default name stays the only one.
    layer(&mut font, "M", MASTER, &[("top", 1.0, 2.0)]);
    assert_eq!(added(&font, &data(), "M", MASTER), ["bottom"]);
}

/// The masters of a glyph keep the same names, and a letter made of parts takes the name and the place of its part.
#[test]
fn other_masters_and_parts_say_the_name_first() {
    let mut font = own_font();
    let mut second = font.masters[0].clone();
    second.id = "m02".into();
    std::sync::Arc::make_mut(&mut font.masters).push(second);
    layer(&mut font, "k", "m02", &[]);
    assert_eq!(added(&font, &data(), "k", "m02"), ["UCtop", "bottom"]);
    layer(&mut font, "kacute", MASTER, &[]);
    font.glyph_mut("kacute").unwrap().layer_mut(MASTER).unwrap().shapes = vec![Shape::Component(Component::new("k", 20.0, 0.0))];
    let own = OwnNames::of(&font, &data());
    let places = font_anchors(&font, &data(), &own, "kacute", MASTER).unwrap();
    assert_eq!(places.iter().map(|a| (a.name.as_str(), a.x)).next(), Some(("UCtop", 330.0)));
}

/// With the default names only, without marks, and for a glyph listed in custom glyph data, the default names hold.
#[test]
fn the_default_names_hold_where_the_font_has_no_others() {
    let mut usual = own_font();
    usual.remove_glyph("acutecomb.case").unwrap();
    let mut bare = own_font();
    for name in ["acutecomb", "gravecomb", "acutecomb.case", "dotbelowcomb"] {
        bare.remove_glyph(name).unwrap();
    }
    for (what, font) in [("no mark attaches to UCtop", usual), ("no marks", bare)] {
        for name in ["A", "D", "a", "n"] {
            let own = OwnNames::of(&font, &data());
            assert_eq!(font_anchors(&font, &data(), &own, name, MASTER), default_anchors(&font, &data(), name, MASTER), "{what}: {name}");
        }
    }
    let custom = GlyphData::with_custom(vec![vec![Record { name: "M".into(), anchors: Some("top".into()), ..Record::default() }]]).unwrap();
    assert_eq!(added(&own_font(), &custom, "M", MASTER), ["top"]);
}

/// Ogoneks that attach by `_bottom` need no `ogonek`; where some attach by `_ogonek`, the letter gets it.
#[test]
fn a_name_of_another_kind_counts_only_where_the_default_name_is_not_in_use() {
    let mut font = own_font();
    layer(&mut font, "ogonekcomb", MASTER, &[("_bottom", 300.0, 0.0)]);
    layer(&mut font, "A", MASTER, &[("UCtop", 0.0, 0.0), ("bottom", 0.0, 0.0)]);
    assert_eq!(added(&font, &data(), "A", MASTER), Vec::<String>::new());
    layer(&mut font, "ogonekcomb.alt", MASTER, &[("_ogonek", 300.0, 0.0)]);
    assert_eq!(added(&font, &data(), "A", MASTER), ["ogonek"]);
}
