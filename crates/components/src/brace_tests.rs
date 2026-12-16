//! Composites on intermediate layers read their bases at the same design location
//! (`components.braceLayersReadBaseAtLocation`): the base's intermediate layer there, else the
//! base interpolated there, for anchor propagation and alignment alike.

use std::sync::Arc;

use glyphcraft_model::{Anchor, Axis, Component, Font, Glyph, GlyphTable, Layer, Master, Path, Shape};

use crate::align::align_layer;
use crate::metrics::derived_metrics;
use crate::propagate::effective_anchors;

fn layer(master: &str, width: f64, rect: Option<(f64, f64)>, anchors: &[(&str, f64, f64)]) -> Layer {
    let mut l = Layer::new(master, width);
    if let Some((x0, x1)) = rect {
        l.shapes.push(Shape::Path(Path::rect(x0, 0.0, x1, 700.0)));
    }
    l.anchors = anchors.iter().map(|(n, x, y)| Anchor::new(*n, *x, *y)).collect();
    l
}

fn brace(mut l: Layer, id: &str, wght: f64) -> Layer {
    l.id = id.into();
    l.info.attrs.coordinates = vec![Some(wght)];
    l
}

fn glyph(name: &str, category: &str, layers: Vec<Layer>) -> Glyph {
    let mut g = Glyph::new(name);
    g.info.category = Some(category.into());
    g.info.sub_category = Some(if category == "Mark" { "Nonspacing" } else { "Uppercase" }.into());
    g.layers = layers;
    g
}

fn comps(master: &str, parts: &[&str]) -> Layer {
    let mut l = Layer::new(master, 1.0);
    l.shapes = parts.iter().map(|p| Shape::Component(Component::new(*p, 0.0, 0.0))).collect();
    l
}

/// Light (wght 400) and Bold (900). `A` has an intermediate layer at 500 that is not on the line
/// between its masters; `acutecomb` has none.
fn font() -> Font {
    let mut f = Font::new("Brace");
    f.axes = Arc::new(vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }]);
    f.masters = Arc::new(vec![
        Master { id: "light".into(), name: "Light".into(), location: vec![400.0], ..Master::default() },
        Master { id: "bold".into(), name: "Bold".into(), location: vec![900.0], ..Master::default() },
    ]);
    let a = glyph(
        "A",
        "Letter",
        vec![
            layer("light", 400.0, Some((20.0, 380.0)), &[("top", 200.0, 700.0)]),
            brace(layer("light", 500.0, Some((25.0, 475.0)), &[("top", 260.0, 720.0)]), "A-500", 500.0),
            layer("bold", 600.0, Some((30.0, 570.0)), &[("top", 300.0, 700.0)]),
        ],
    );
    let acute = glyph(
        "acutecomb",
        "Mark",
        vec![
            layer("light", 0.0, None, &[("_top", 50.0, 700.0), ("top", 50.0, 900.0)]),
            layer("bold", 0.0, None, &[("_top", 150.0, 700.0), ("top", 150.0, 900.0)]),
        ],
    );
    let aacute = glyph(
        "Aacute",
        "Letter",
        vec![
            comps("light", &["A", "acutecomb"]),
            brace(comps("light", &["A", "acutecomb"]), "Aacute-500", 500.0),
            comps("bold", &["A", "acutecomb"]),
        ],
    );
    // Its intermediate layers sit under the other master than `A`'s, and at 650, where `A` has none.
    let aalt = glyph(
        "Aalt",
        "Letter",
        vec![
            comps("light", &["A"]),
            brace(comps("bold", &["A"]), "Aalt-500", 500.0),
            brace(comps("light", &["A"]), "Aalt-650", 650.0),
            comps("bold", &["A"]),
        ],
    );
    let acute_alt = glyph(
        "acutealt",
        "Mark",
        vec![comps("light", &["acutecomb"]), brace(comps("light", &["acutecomb"]), "acutealt-650", 650.0), comps("bold", &["acutecomb"])],
    );
    f.glyphs = GlyphTable::from_glyphs([a, acute, aacute, aalt, acute_alt].into_iter().map(Arc::new).collect());
    f
}

#[track_caller]
fn assert_anchors(font: &Font, glyph: &str, layer: &str, want: &[(&str, f64, f64)]) {
    let got: Vec<(String, f64, f64)> = effective_anchors(font, glyph, layer).unwrap().into_iter().map(|a| (a.name, a.x, a.y)).collect();
    let same = got.len() == want.len() && got.iter().zip(want).all(|(g, w)| g.0 == w.0 && (g.1 - w.1).abs() < 1e-6 && (g.2 - w.2).abs() < 1e-6);
    assert!(same, "{glyph} {layer}: got {got:?}, want {want:?}");
}

#[track_caller]
fn translation(layer: &Layer, shape: usize) -> (f64, f64) {
    let Some(Shape::Component(c)) = layer.shapes.get(shape) else { panic!("shape {shape} is not a component") };
    let [.., x, y] = c.affine().as_coeffs();
    (x, y)
}

#[test]
fn intermediate_layer_reads_the_base_layer_at_the_same_location_under_any_master() {
    let f = font();
    assert_anchors(&f, "Aalt", "Aalt-500", &[("top", 260.0, 720.0)]);
    // The master layers read the master layers.
    assert_anchors(&f, "Aalt", "bold", &[("top", 300.0, 700.0)]);
}

#[test]
fn intermediate_layer_without_a_base_layer_there_reads_the_base_interpolated() {
    let f = font();
    // 650 lies 3/8 of the way from A's layer at 500 to its Bold master.
    assert_anchors(&f, "Aalt", "Aalt-650", &[("top", 275.0, 712.5)]);
    // Halfway between the masters of a glyph with no intermediate layer.
    assert_anchors(&f, "acutealt", "acutealt-650", &[("_top", 100.0, 700.0), ("top", 100.0, 900.0)]);
}

#[test]
fn aligned_intermediate_layer_takes_the_base_width_and_anchors_at_its_location() {
    let f = font();
    let out = align_layer(&f, "Aacute", "Aacute-500").unwrap().unwrap();
    assert_eq!(out.width, 500.0);
    // A's `top` at 500 is (260, 720); acutecomb's `_top` there is (70, 700).
    assert_eq!(translation(&out, 1), (190.0, 20.0));
    let m = derived_metrics(&f, "Aacute", "Aacute-500").unwrap().unwrap();
    assert_eq!((m.width, m.lsb, m.rsb), (500.0, Some(25.0), Some(25.0)));

    // Between A's layer at 500 and Bold: width, and the outline interpolated for the sidebearings.
    let m = derived_metrics(&f, "Aalt", "Aalt-650").unwrap().unwrap();
    assert!((m.width - 537.5).abs() < 1e-9, "{m:?}");
    assert!(m.lsb.is_some_and(|l| (l - 26.875).abs() < 1e-9), "{m:?}");
}
