//! How the original of a copy opens: every kind of base glyph and every kind of place.

use glyphcraft_geom::Affine;
use glyphcraft_glyphdata::GlyphData;
use glyphcraft_model::{Anchor, Component, Font, Layer, Path, Shape, Transform};

use crate::placed::{At, Opens, copy_at, has_inverse, opens};

const MASTER: &str = "m01";

/// The starter font with a glyph `name`, and a layer that has it as its second shape, placed by `by`.
fn copied(name: &str, unicodes: &[u32], by: [f64; 6]) -> (Font, Layer) {
    let mut font = Font::new("Placed");
    if font.glyph(name).is_none() {
        font.add_glyph(name, unicodes.to_vec(), 200.0).unwrap();
    }
    let mut layer = Layer::new(MASTER, 600.0);
    let mut component = Component::new(name, 0.0, 0.0);
    component.transform = Transform::Matrix(by);
    layer.shapes = vec![Shape::Path(Path::rect(0.0, 0.0, 10.0, 10.0)), Shape::Component(component)];
    (font, layer)
}

/// A base glyph: its name, characters, stored category and subcategory, whether it is exported, and how it opens.
type Row = (&'static str, &'static [u32], Option<&'static str>, Option<&'static str>, bool, Opens);

const MOVED: [f64; 6] = [1.0, 0.0, 0.0, 1.0, 120.0, 30.0];

#[test]
fn the_base_glyph_says_whether_its_original_opens_in_place() {
    use Opens::{InLine, InPlace};
    let data = GlyphData::new().unwrap();
    let rows: [Row; 13] = [
        ("acutecomb", &[0x301], None, None, true, InPlace),
        ("accent.old", &[], Some("Mark"), Some("Nonspacing"), true, InPlace),
        ("acute", &[0xB4], Some("Mark"), Some("Spacing"), true, InPlace),
        ("ring.around", &[], Some("Mark"), Some("Enclosing"), true, InPlace),
        ("sign.beside", &[], Some("Mark"), Some("Spacing Combining"), true, InLine),
        ("acutecomb", &[0x301], None, Some("Spacing Combining"), true, InLine),
        ("e", &[0x65], None, None, true, InLine),
        ("e", &[0x65], Some("Mark"), Some("Nonspacing"), true, InPlace),
        ("acutecomb", &[0x301], Some("Letter"), None, true, InLine),
        ("_part.bowl", &[], None, None, false, InPlace),
        ("stem", &[], Some("Letter"), None, false, InPlace),
        ("adieresis", &[0xE4], None, None, false, InLine),
        ("e.alt", &[], None, None, true, InLine),
    ];
    for (name, unicodes, category, sub_category, export, expected) in rows {
        let (mut font, layer) = copied(name, unicodes, MOVED);
        let mut glyph = font.glyph_mut(name).unwrap();
        glyph.export = export;
        glyph.info.category = category.map(str::to_string);
        glyph.info.sub_category = sub_category.map(str::to_string);
        drop(glyph);
        let found = opens(&font, &data, &layer, At::Shape(1));
        assert_eq!(found, expected, "{name}, stored {category:?} {sub_category:?}, exported {export}");
    }
}

#[test]
fn a_mark_opens_in_place_wherever_its_place_can_be_undone() {
    let data = GlyphData::new().unwrap();
    let turned = Affine::rotate(0.5).as_coeffs();
    let rows = [
        (MOVED, Opens::InPlace),
        ([-1.0, 0.0, 0.0, 1.0, 300.0, 0.0], Opens::InPlace),
        (turned, Opens::InPlace),
        ([0.5, 0.0, 0.2, 0.5, 0.0, 0.0], Opens::InPlace),
        ([0.0, 0.0, 0.0, 0.0, 120.0, 30.0], Opens::Alone),
        ([1.0, 0.0, 0.0, 0.0, 0.0, 0.0], Opens::Alone),
        ([f64::NAN, 0.0, 0.0, 1.0, 0.0, 0.0], Opens::Alone),
        ([1.0, 0.0, 0.0, 1.0, f64::INFINITY, 0.0], Opens::Alone),
    ];
    for (by, expected) in rows {
        let (font, layer) = copied("acutecomb", &[0x301], by);
        assert_eq!(opens(&font, &data, &layer, At::Shape(1)), expected, "{by:?}");
        assert_eq!(has_inverse(Affine::new(by)), expected == Opens::InPlace, "{by:?}");
    }
    let (font, layer) = copied("e", &[0x65], [0.0; 6]);
    assert_eq!(opens(&font, &data, &layer, At::Shape(1)), Opens::InLine, "a letter goes into the line whatever its place");
}

#[test]
fn a_copy_has_the_place_of_its_component_and_the_anchors_it_hangs_by() {
    let (mut font, mut layer) = copied("acutecomb", &[0x301], MOVED);
    let mut glyph = font.glyph_mut("acutecomb").unwrap();
    glyph.layer_mut(MASTER).unwrap().anchors = vec![Anchor::new("_top", 100.0, 500.0), Anchor::new("top", 100.0, 700.0)];
    drop(glyph);
    let copy = copy_at(&font, &layer, At::Shape(1)).unwrap();
    assert_eq!((copy.glyph.as_str(), copy.by, copy.off), ("acutecomb", Affine::new(MOVED), 0.0));
    assert_eq!(copy.hangs, ["_top"]);
    // A path, what is past the end, an attachment, and a component of a glyph the font lacks.
    layer.shapes.push(Shape::Component(Component::new("missing", 0.0, 0.0)));
    let data = GlyphData::new().unwrap();
    for at in [At::Shape(0), At::Shape(9), At::Hint(0), At::Shape(2)] {
        assert_eq!(copy_at(&font, &layer, at), None, "{at:?}");
        assert_eq!(opens(&font, &data, &layer, at), Opens::InLine, "{at:?}");
    }
}
