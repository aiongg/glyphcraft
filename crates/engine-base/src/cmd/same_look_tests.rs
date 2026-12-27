#![allow(clippy::unwrap_used)]

use glyphcraft_model::{Component, Node, NodeKind, PerAxis};

use super::*;

/// A font with these glyphs in its one master, `m01`.
fn font(glyphs: &[(&str, Vec<Shape>)]) -> Font {
    let mut font = Font::new("Look");
    for (name, shapes) in glyphs {
        if font.glyph(name).is_none() {
            font.add_glyph(name, Vec::new(), 600.0).unwrap();
        }
        font.glyph_mut(name).unwrap().layer_mut("m01").unwrap().shapes.clone_from(shapes);
    }
    font
}

fn part(name: &str, x: f64) -> Shape {
    Shape::Component(Component::new(name, x, 0.0))
}

fn square() -> Shape {
    Shape::Path(Path::rect(0.0, 0.0, 100.0, 100.0))
}

/// Beside something that cannot be drawn, what moves is still seen, and so is that thing itself.
#[test]
fn a_layer_that_cannot_be_drawn_as_a_whole_is_compared() {
    let no_number = Shape::Path(Path::new(true, vec![Node::new(f64::NAN, 0.0, NodeKind::Line), Node::new(9.0, 9.0, NodeKind::Line)]));
    let lost = [("a glyph that is missing", part("gone", 300.0)), ("a glyph in itself", part("loop", 300.0)), ("a damaged path", no_number)];
    for (case, thing) in lost {
        let with = |shapes: Vec<Shape>, inner: f64| {
            font(&[
                ("a", vec![square()]),
                ("loop", vec![part("loop", 1.0)]),
                ("x", shapes),
                ("_part.x", vec![part("a", inner)]),
                ("_part.y", vec![thing.clone()]),
            ])
        };
        let look = |old: &Font, new: &Font| look(old, new, "x", "m01", 1.0, &mut 1_000_000);
        let old = with(vec![square(), part("a", 200.0), thing.clone()], 0.0);
        let part_at = |inner: f64| with(vec![square(), part("_part.x", 0.0), thing.clone()], inner);
        assert_eq!(look(&old, &part_at(200.0)), Look::Same, "{case}");
        assert!(matches!(look(&old, &part_at(0.0)), Look::Other(_)), "{case}: the part moved");
        // The thing itself became a part.
        let taken = |x: f64| with(vec![square(), part("a", 200.0), part("_part.y", x)], 0.0);
        assert_eq!(look(&old, &taken(0.0)), Look::Same, "{case}");
        assert!(matches!(look(&old, &taken(50.0)), Look::Other(_)), "{case}: it moved");
        assert!(matches!(look(&old, &with(vec![square(), part("a", 200.0)], 0.0)), Look::Other(_)), "{case}: it is gone");
    }
}

/// The components of an intermediate layer share one limit. A layer past it is not known to look the same.
#[test]
fn an_intermediate_layer_with_too_much_to_draw_is_not_the_same() {
    let nodes = (0..10_000).map(|i| Node::new(f64::from(i), f64::from(i % 7), NodeKind::Line)).collect();
    let mut font = font(&[("a", vec![Shape::Path(Path::new(true, nodes))]), ("x", Vec::new())]);
    for (glyph, count) in [("a", 0), ("x", 60)] {
        let mut glyph = font.glyph_mut(glyph).unwrap();
        let mut middle = glyph.layer("m01").unwrap().clone();
        middle.id = "middle".into();
        middle.info.attrs.coordinates = PerAxis::as_read(vec![Some(500.0)]);
        middle.shapes.extend((0..count).map(|i| part("a", f64::from(i))));
        glyph.layers.push(middle);
    }
    let mut work = 1_000_000_000;
    assert_eq!(look(&font, &font, "x", "middle", 1.0, &mut work), Look::Unknown);
    assert!(work > 900_000_000, "it stops at the limit of the outline, not of the work: {work}");
}

/// What cannot be drawn counts against the same limit, however few components it is stored in.
#[test]
fn a_layer_that_loses_too_much_is_not_the_same() {
    let many = |name: &str| (0..500).map(|i| part(name, f64::from(i))).collect::<Vec<_>>();
    let damaged = Shape::Path(Path::new(true, vec![Node::new(f64::NAN, 0.0, NodeKind::Line); 1000]));
    for (case, bottom) in [("glyphs that are missing", many("gone")), ("damaged paths", vec![damaged])] {
        let font = font(&[("c", bottom), ("b", many("c")), ("x", many("b"))]);
        let mut work = 1_000_000_000;
        assert_eq!(look(&font, &font, "x", "m01", 1.0, &mut work), Look::Unknown, "{case}");
        assert!(work > 900_000_000, "{case}: it stops at the limit of the drawing, not of the work: {work}");
    }
}
