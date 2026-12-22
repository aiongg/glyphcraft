use glyphcraft_compile::{Options, compile_ttf};
use glyphcraft_model::{Font, Shape};
use skrifa::raw::{FontRef, TableProvider};
use write_fonts::FontBuilder;
use write_fonts::from_obj::ToOwnedTable;
use write_fonts::tables::glyf::{Anchor, Bbox, Component, ComponentFlags, CompositeGlyph, Contour, GlyfLocaBuilder, Glyph, SimpleGlyph, Transform};
use write_fonts::tables::head::Head;
use write_fonts::tables::loca::LocaFormat;
use write_fonts::types::{F2Dot14, GlyphId16};

fn rect(x0: i16, y0: i16, x1: i16, y1: i16) -> SimpleGlyph {
    use skrifa::raw::tables::glyf::CurvePoint;
    let points = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|(x, y)| CurvePoint::new(x, y, true)).to_vec();
    let bbox = Bbox { x_min: x0, y_min: y0, x_max: x1, y_max: y1 };
    SimpleGlyph { bbox, contours: vec![Contour::from(points)], instructions: Vec::new(), overlaps: false }
}

/// - `A` is a rectangle whose third point is (300, 200), `B` a small one from (10, 20);
/// - `C` is `A` and `B`, whose first point meets the third of `A`;
/// - `D` is `B` at half size, its offset (100, 40) in its own scale;
/// - `E` is `C` and `B`, whose first point meets the fifth of `C` (the first of its `B`);
/// - `F` matches a point `A` does not have.
fn composites() -> Vec<u8> {
    let compiled = compile_ttf(&Font::new("Composites"), &Options::default()).unwrap();
    let id = |name: &str| GlyphId16::new(compiled.glyph_order.iter().position(|n| n == name).unwrap() as u16);
    let bbox = Bbox { x_min: 0, y_min: 0, x_max: 400, y_max: 400 };
    let plain = |name: &str, anchor: Anchor| Component::new(id(name), anchor, Transform::default(), ComponentFlags::default());
    let at = Anchor::Offset { x: 0, y: 0 };
    let pair = |first: &str, anchor: Anchor| {
        let mut g = CompositeGlyph::new(plain(first, at), bbox);
        g.add_component(plain("B", anchor), bbox);
        Glyph::Composite(g)
    };
    let half = Transform { xx: F2Dot14::from_f32(0.5), yy: F2Dot14::from_f32(0.5), ..Transform::default() };
    let scaled = ComponentFlags { scaled_component_offset: true, ..ComponentFlags::default() };
    let mut builder = GlyfLocaBuilder::new();
    for name in &compiled.glyph_order {
        let glyph = match name.as_str() {
            "A" => Glyph::Simple(rect(100, 0, 300, 200)),
            "B" => Glyph::Simple(rect(10, 20, 60, 70)),
            "C" => pair("A", Anchor::Point { base: 2, component: 0 }),
            "D" => Glyph::Composite(CompositeGlyph::new(Component::new(id("B"), Anchor::Offset { x: 100, y: 40 }, half, scaled), bbox)),
            "E" => pair("C", Anchor::Point { base: 4, component: 0 }),
            "F" => pair("A", Anchor::Point { base: 9, component: 0 }),
            _ => Glyph::Empty,
        };
        builder.add_glyph(&glyph).unwrap();
    }
    let (glyf, loca, format) = builder.build();
    let base = FontRef::new(&compiled.bytes).unwrap();
    let mut head: Head = base.head().unwrap().to_owned_table();
    head.index_to_loc_format = if format == LocaFormat::Long { 1 } else { 0 };
    let mut out = FontBuilder::new();
    out.add_table(&glyf).unwrap().add_table(&loca).unwrap().add_table(&head).unwrap();
    out.copy_missing_tables(base);
    out.build()
}

#[test]
fn matched_points_and_scaled_offsets_place_components_where_renderers_do() {
    let d = crate::decompile(&composites(), None).unwrap();
    let placed = |name: &str| -> Vec<(String, f64, f64)> {
        d.font.glyph(name).unwrap().layers[0]
            .shapes
            .iter()
            .map(|s| {
                let Shape::Component(c) = s else { panic!("{name} keeps components: {s:?}") };
                let [.., x, y] = c.affine().as_coeffs();
                (c.glyph.clone(), x, y)
            })
            .collect()
    };
    let of = |glyph: &str, x: f64, y: f64| (glyph.to_string(), x, y);
    assert_eq!(placed("C"), [of("A", 0.0, 0.0), of("B", 290.0, 180.0)]);
    assert_eq!(placed("D"), [of("B", 50.0, 20.0)]);
    assert_eq!(placed("E"), [of("C", 0.0, 0.0), of("B", 290.0, 180.0)]);
    assert_eq!(placed("F"), [of("A", 0.0, 0.0)]);
    assert!(d.warnings.iter().any(|w| w.starts_with("1 components placed by point matching")), "{:?}", d.warnings);
}
