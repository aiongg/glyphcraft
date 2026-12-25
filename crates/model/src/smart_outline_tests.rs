//! Smart components in outline resolution ([`crate::Font::outline`]).
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::unreachable)]

use super::*;
use crate::{
    ComponentInfo, ComponentInfoBox, GlyphInfo, GlyphInfoBox, LayerAttrs, LayerInfo, LayerInfoBox, Node, NodeKind, PartProperty, Path, SmartPole,
    SmartValue,
};
use glyphcraft_geom::{PathEl, Point, Rect, Shape as _};

fn pole_info(property: &str, top: bool) -> LayerInfoBox {
    LayerInfoBox::new(LayerInfo {
        attrs: LayerAttrs { smart_poles: vec![SmartPole { property: property.into(), top }], ..Default::default() },
        ..Default::default()
    })
}

/// A font with the smart glyph `_part.bar`: one property running from `bottom` to `top`, a
/// bottom pole layer (the master layer) holding a `bottom` × 100 rectangle and a top pole layer
/// holding a `top` × 100 one.
fn bar_font(property: &str, bottom: f64, top: f64) -> Font {
    let mut font = Font::new("Smart");
    let mut part = Glyph::new("_part.bar");
    part.info = GlyphInfoBox::new(GlyphInfo {
        parts: vec![PartProperty {
            name: property.into(),
            bottom_value: bottom,
            top_value: top,
            bottom_name: None,
            top_name: None,
            extra: Default::default(),
        }],
        ..Default::default()
    });
    let (low, high) = if property == "Width" { (bottom, top) } else { (200.0, 400.0) };
    for (id, end, width) in [("m01", false, low), ("wide", true, high)] {
        let mut l = Layer::new("m01", 600.0);
        l.id = id.into();
        l.shapes.push(Shape::Path(Path::rect(0.0, 0.0, width, 100.0)));
        l.info = pole_info(property, end);
        part.layers.push(l);
    }
    font.glyphs.push(part);
    font
}

/// `user` holding one `_part.bar` component at (`dx`, 0) with `value` for `property` (none when
/// `None`), after a 10 × 10 square when `square_first`.
fn add_user(font: &mut Font, property: &str, value: Option<f64>, dx: f64, square_first: bool) {
    let mut c = Component::new("_part.bar", dx, 0.0);
    if let Some(value) = value {
        c.info = ComponentInfoBox::new(ComponentInfo { smart_values: vec![SmartValue { property: property.into(), value }], ..Default::default() });
    }
    let mut user = Glyph::new("user");
    let mut l = Layer::new("m01", 600.0);
    l.shapes.push(Shape::Component(c));
    if square_first {
        l.shapes.push(Shape::Path(Path::rect(-50.0, -50.0, -40.0, -40.0)));
    }
    user.layers.push(l);
    font.glyphs.push(user);
}

fn bounds(font: &Font) -> Rect {
    font.outline("user", "m01").unwrap().bounding_box()
}

/// A Width value between the poles interpolates, one beyond them extrapolates
/// (`smart.valuesExtrapolate`), no value draws the master layer's pole, and the component's
/// offset applies (`smart.axesAreLocalToGlyph`).
#[test]
fn outlines_draw_smart_components_interpolated() {
    for (value, width) in [(Some(400.0), 400.0), (Some(700.0), 700.0), (Some(100.0), 100.0), (None, 200.0)] {
        let mut font = bar_font("Width", 200.0, 600.0);
        add_user(&mut font, "Width", value, 10.0, false);
        assert_eq!(bounds(&font), Rect::new(10.0, 0.0, 10.0 + width, 100.0), "{value:?}");
        // Callers that draw one component see the same outline.
        let Shape::Component(c) = &font.glyph("user").unwrap().layers[0].shapes[0] else { unreachable!() };
        assert_eq!(font.component_outline(c, "m01").unwrap().bounding_box(), Rect::new(10.0, 0.0, 10.0 + width, 100.0));
    }
}

/// A property running from 0 to 1 switches between its two pole layers (`smart.zeroOneRangeIsToggle`).
#[test]
fn a_zero_one_property_switches_between_its_layers() {
    for (value, width) in [(0.0, 200.0), (1.0, 400.0)] {
        let mut font = bar_font("Serif", 0.0, 1.0);
        add_user(&mut font, "Serif", Some(value), 0.0, false);
        assert_eq!(bounds(&font), Rect::new(0.0, 0.0, width, 100.0), "{value}");
    }
}

/// The drawn smart component comes after the layer's other shapes, as the reference compilers
/// order them.
#[test]
fn smart_components_come_after_the_other_shapes() {
    let mut font = bar_font("Width", 200.0, 600.0);
    add_user(&mut font, "Width", Some(400.0), 0.0, true);
    let outline = font.outline("user", "m01").unwrap();
    assert_eq!(outline.elements().first(), Some(&PathEl::MoveTo(Point::new(-50.0, -50.0))));
}

/// Pole layers that do not match node for node cannot be interpolated: the component is drawn as
/// a plain component of the master layer.
#[test]
fn a_smart_component_that_cannot_be_interpolated_is_drawn_plain() {
    let mut font = bar_font("Width", 200.0, 600.0);
    font.glyph_mut("_part.bar").unwrap().layers[1].shapes.push(Shape::Path(Path::rect(0.0, 200.0, 50.0, 250.0)));
    add_user(&mut font, "Width", Some(400.0), 0.0, false);
    assert_eq!(bounds(&font), Rect::new(0.0, 0.0, 200.0, 100.0));
}

/// A smart glyph whose pole layers use it again resolves without recursing forever.
#[test]
fn a_smart_glyph_that_uses_itself_has_an_outline() {
    let mut font = bar_font("Width", 200.0, 600.0);
    for l in &mut font.glyph_mut("_part.bar").unwrap().layers {
        l.shapes.push(Shape::Component(Component::new("_part.bar", 0.0, 0.0)));
    }
    add_user(&mut font, "Width", Some(400.0), 0.0, false);
    // The self-reference makes the plain fallback a cycle, reported as an error, never a hang.
    assert!(font.outline("user", "m01").is_err());
}

/// `_part` with the properties X (−20 to 80) and U (0 to 100): a 20-unit square at x = 100 on the
/// master layer and one at x = 300 on a second layer, each mapped as `base` and `alternate` say
/// (property, top), plus one at x = 700 mapped as `upper` when given. `user` draws it at `x`, `u`.
fn missing_poles(base: &[(&str, bool)], alternate: &[(&str, bool)], upper: Option<&[(&str, bool)]>, x: f64, u: f64) -> Font {
    let mut font = Font::new("Missing");
    let property = |name: &str, bottom_value: f64, top_value: f64| PartProperty {
        name: name.into(),
        bottom_value,
        top_value,
        bottom_name: None,
        top_name: None,
        extra: Default::default(),
    };
    let mut part = Glyph::new("_part");
    part.info = GlyphInfoBox::new(GlyphInfo { parts: vec![property("X", -20.0, 80.0), property("U", 0.0, 100.0)], ..Default::default() });
    let layers = [("m01", 100.0, Some(base)), ("alternate", 300.0, Some(alternate)), ("upper", 700.0, upper)];
    for (id, left, poles) in layers {
        let Some(poles) = poles else { continue };
        let mut l = Layer::new("m01", 1000.0);
        l.id = id.into();
        l.shapes.push(Shape::Path(Path::rect(left, 0.0, left + 20.0, 20.0)));
        let smart_poles = poles.iter().map(|&(property, top)| SmartPole { property: property.into(), top }).collect();
        l.info = LayerInfoBox::new(LayerInfo { attrs: LayerAttrs { smart_poles, ..Default::default() }, ..Default::default() });
        part.layers.push(l);
    }
    font.glyphs.push(part);
    let mut c = Component::new("_part", 0.0, 0.0);
    let smart_values = vec![SmartValue { property: "X".into(), value: x }, SmartValue { property: "U".into(), value: u }];
    c.info = ComponentInfoBox::new(ComponentInfo { smart_values, ..Default::default() });
    let mut user = Glyph::new("user");
    let mut l = Layer::new("m01", 1000.0);
    l.shapes.push(Shape::Component(c));
    user.layers.push(l);
    font.glyphs.push(user);
    font
}

fn square(left: f64) -> Rect {
    Rect::new(left, 0.0, left + 20.0, 20.0)
}

/// A property the default pole layer does not name has its top end there, and one another layer
/// does not name has the default's end.
#[test]
fn an_end_a_pole_layer_does_not_name() {
    let (bottom, top) = (false, true);
    // The master layer is at X's top (80), the other at its bottom (−20): 30 is halfway.
    assert_eq!(bounds(&missing_poles(&[("U", bottom)], &[("U", bottom), ("X", bottom)], None, 30.0, 0.0)), square(200.0));
    // Both at X's top: X moves nothing, U = 50 is halfway.
    assert_eq!(bounds(&missing_poles(&[("U", bottom)], &[("X", top), ("U", top)], None, 30.0, 50.0)), square(200.0));
    let upper: &[(&str, bool)] = &[("U", top)];
    for (base, alternate) in [(bottom, top), (top, bottom)] {
        let font = missing_poles(&[("U", bottom), ("X", base)], &[("U", bottom), ("X", alternate)], Some(upper), 30.0, 50.0);
        assert_eq!(bounds(&font), square(500.0), "default at {base}");
    }
}

/// A master layer that maps nothing is a pole layer at every property's top while its master has
/// mapped layers.
#[test]
fn a_master_layer_without_a_mapping_is_a_pole_layer() {
    let upper: &[(&str, bool)] = &[("U", false)];
    let font = missing_poles(&[], &[("X", false)], Some(upper), 80.0, 50.0);
    assert_eq!(bounds(&font), square(400.0));
    let base = font.glyph("_part").unwrap();
    assert_eq!(pole_layers(base, "m01").count(), 3);
}

/// Properties without a mapped layer anywhere give nothing to interpolate: the component is a
/// plain one, and no export note says otherwise.
#[test]
fn a_smart_glyph_without_any_mapped_layer_is_a_plain_component() {
    let mut font = missing_poles(&[], &[], None, 30.0, 0.0);
    // The second layer maps nothing either, so it is not a pole layer.
    assert_eq!(pole_layers(font.glyph("_part").unwrap(), "").count(), 0);
    assert_eq!(bounds(&font), square(100.0));
    let (_, report) = draw_smart_components(&font);
    assert_eq!((report.drawn, report.kept.len()), (0, 0));
    // Mapped layers in another master only: the component cannot be drawn, and says so.
    let mut bold = Layer::new("m02", 1000.0);
    bold.info = pole_info("X", false);
    bold.id = "bold-x".into();
    font.glyph_mut("_part").unwrap().layers.push(bold);
    let (_, report) = draw_smart_components(&font);
    assert_eq!(report.kept.len(), 1, "{:?}", report.kept);
}

/// Every pole layer is read to draw a smart component, also when they do not match and the plain layer is drawn instead.
#[test]
fn what_a_smart_component_reads_is_counted() {
    let mut font = bar_font("Width", 100.0, 300.0);
    add_user(&mut font, "Width", Some(200.0), 0.0, false);
    let Shape::Component(c) = font.glyph("user").unwrap().layers[0].shapes[0].clone() else { unreachable!() };
    let (drawn, spent) = font.component_outline_counted(&c, "m01");
    assert!(drawn.is_ok() && (8..200).contains(&spent), "{spent}");
    let line = |i: u32| crate::Node::new(f64::from(i), f64::from(i % 7), crate::NodeKind::Line);
    font.glyph_mut("_part.bar").unwrap().layers[1].shapes = vec![Shape::Path(Path::new(true, (0..2000).map(line).collect()))];
    let (drawn, spent) = font.component_outline_counted(&c, "m01");
    assert_eq!(drawn.unwrap().bounding_box().width(), 100.0);
    assert!(spent >= 2000, "{spent}");
}

/// The poles are interpolated from the places their outlines pass at super-smooth nodes, not from the drawn ones.
#[test]
fn a_smart_component_is_drawn_from_the_effective_places_of_its_poles() {
    let bowl = |width: f64, marked: bool| {
        let off = NodeKind::OffCurve;
        let points = [(0.0, 300.0), (0.0, 250.0), (width * 0.4, 0.0), (width * 0.5, 0.0), (width * 0.8, 0.0), (width, width * 0.2), (width, 300.0)];
        let kinds = [NodeKind::Line, off, off, NodeKind::Curve, off, off, NodeKind::Curve];
        let mut nodes: Vec<Node> = points.iter().zip(kinds).map(|(&(x, y), kind)| Node::new(x, y, kind)).collect();
        nodes[3].set_super_smooth(marked);
        nodes[3].smooth = true;
        Path::new(true, nodes)
    };
    let drawn = |pole: &dyn Fn(f64) -> Path| {
        let mut font = bar_font("Width", 200.0, 600.0);
        for (l, width) in font.glyph_mut("_part.bar").unwrap().layers.iter_mut().zip([200.0, 600.0]) {
            l.shapes = vec![Shape::Path(pole(width))];
        }
        add_user(&mut font, "Width", Some(400.0), 0.0, false);
        font.outline("user", "m01").unwrap()
    };
    let marked = drawn(&|w| bowl(w, true));
    assert_eq!(marked, drawn(&|w| bowl(w, true).resolved().into_owned()));
    assert_ne!(marked, drawn(&|w| bowl(w, false)));
}
