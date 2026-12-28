use glyphcraft_compile::{Options, compile_ttf};
use glyphcraft_geom::Shape as _;
use glyphcraft_model::{Font, Shape};
use skrifa::MetadataProvider;
use skrifa::outline::DrawSettings;
use skrifa::prelude::{LocationRef, Size};
use skrifa::raw::{FontRef, TableProvider};
use write_fonts::FontBuilder;
use write_fonts::from_obj::ToOwnedTable;
use write_fonts::tables::fvar::{AxisInstanceArrays, Fvar, VariationAxisRecord};
use write_fonts::tables::glyf::{Anchor, Bbox, Component, ComponentFlags, CompositeGlyph, Contour, GlyfLocaBuilder, Glyph, SimpleGlyph, Transform};
use write_fonts::tables::gvar::{GlyphDelta, GlyphDeltas, GlyphVariations, Gvar, Tent};
use write_fonts::tables::head::Head;
use write_fonts::tables::loca::LocaFormat;
use write_fonts::types::{F2Dot14, Fixed, GlyphId, GlyphId16, NameId, Tag};

fn rect(x0: i16, y0: i16, x1: i16, y1: i16) -> SimpleGlyph {
    use skrifa::raw::tables::glyf::CurvePoint;
    let points = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|(x, y)| CurvePoint::new(x, y, true)).to_vec();
    let bbox = Bbox { x_min: x0, y_min: y0, x_max: x1, y_max: y1 };
    SimpleGlyph { bbox, contours: vec![Contour::from(points)], instructions: Vec::new(), overlaps: false }
}

type Ids<'a> = &'a dyn Fn(&str) -> GlyphId16;

const BBOX: Bbox = Bbox { x_min: 0, y_min: 0, x_max: 400, y_max: 400 };
const AT: Anchor = Anchor::Offset { x: 0, y: 0 };

/// A composite glyph of `parts` as they are.
fn composite(id: Ids, parts: &[(&str, Anchor)]) -> Glyph {
    let mut parts = parts.iter().map(|(name, anchor)| Component::new(id(name), *anchor, Transform::default(), ComponentFlags::default()));
    let mut glyph = CompositeGlyph::new(parts.next().unwrap(), BBOX);
    parts.for_each(|part| glyph.add_component(part, BBOX));
    Glyph::Composite(glyph)
}

/// - `A` is a rectangle whose third point is (300, 200), `B` a small one from (10, 20);
/// - `C` is `A` and `B`, whose first point meets the third of `A`;
/// - `D` is `B` at half size, its offset (100, 40) in its own scale;
/// - `E` is `C` and `B`, whose first point meets the fifth of `C` (the first of its `B`);
/// - `F` matches a point `A` does not have.
fn composites(name: &str, id: Ids) -> Glyph {
    let half = Transform { xx: F2Dot14::from_f32(0.5), yy: F2Dot14::from_f32(0.5), ..Transform::default() };
    let scaled = ComponentFlags { scaled_component_offset: true, ..ComponentFlags::default() };
    let matched = |base: u16| Anchor::Point { base, component: 0 };
    match name {
        "A" => Glyph::Simple(rect(100, 0, 300, 200)),
        "B" => Glyph::Simple(rect(10, 20, 60, 70)),
        "C" => composite(id, &[("A", AT), ("B", matched(2))]),
        "D" => Glyph::Composite(CompositeGlyph::new(Component::new(id("B"), Anchor::Offset { x: 100, y: 40 }, half, scaled), BBOX)),
        "E" => composite(id, &[("C", AT), ("B", matched(4))]),
        "F" => composite(id, &[("A", AT), ("B", matched(9))]),
        _ => Glyph::Empty,
    }
}

/// The font of the glyphs `draw` gives, with a weight axis where `vary` gives the deltas of its glyphs at the bold end.
fn font(draw: impl Fn(&str, Ids) -> Glyph, vary: Option<&dyn Fn(&str) -> Vec<(i16, i16)>>) -> Vec<u8> {
    let compiled = compile_ttf(&Font::new("Composites"), &Options::default()).unwrap();
    let id = |name: &str| GlyphId16::new(compiled.glyph_order.iter().position(|n| n == name).unwrap() as u16);
    let mut builder = GlyfLocaBuilder::new();
    for name in &compiled.glyph_order {
        builder.add_glyph(&draw(name, &id)).unwrap();
    }
    let (glyf, loca, format) = builder.build();
    let base = FontRef::new(&compiled.bytes).unwrap();
    let mut head: Head = base.head().unwrap().to_owned_table();
    head.index_to_loc_format = if format == LocaFormat::Long { 1 } else { 0 };
    let mut out = FontBuilder::new();
    out.add_table(&glyf).unwrap().add_table(&loca).unwrap().add_table(&head).unwrap();
    if let Some(vary) = vary {
        let variation = |(gid, name): (usize, &String)| {
            let deltas: Vec<GlyphDelta> = vary(name).into_iter().map(|(x, y)| GlyphDelta::required(x, y)).collect();
            let bold = vec![Tent::new(F2Dot14::from_f32(1.0), None)];
            let deltas = if deltas.is_empty() { Vec::new() } else { vec![GlyphDeltas::new(bold, deltas)] };
            GlyphVariations::new(GlyphId::new(gid as u32), deltas)
        };
        let gvar = Gvar::new(compiled.glyph_order.iter().enumerate().map(variation).collect(), 1).unwrap();
        let user = Fixed::from_f64;
        let weight = VariationAxisRecord::new(Tag::new(b"wght"), user(400.0), user(400.0), user(700.0), 0, NameId::new(2));
        let fvar = Fvar::new(AxisInstanceArrays::new(vec![weight], Vec::new()));
        out.add_table(&gvar).unwrap().add_table(&fvar).unwrap();
    }
    out.copy_missing_tables(base);
    out.build()
}

/// The components of a layer: glyph and offset.
fn placed(font: &Font, name: &str, layer: usize) -> Vec<(String, f64, f64)> {
    let part = |s: &Shape| {
        let Shape::Component(c) = s else { panic!("{name} keeps components: {s:?}") };
        let [.., x, y] = c.affine().as_coeffs();
        (c.glyph.clone(), x, y)
    };
    font.glyph(name).unwrap().layers[layer].shapes.iter().map(part).collect()
}

fn of(glyph: &str, x: f64, y: f64) -> (String, f64, f64) {
    (glyph.to_string(), x, y)
}

#[test]
fn matched_points_and_scaled_offsets_place_components_where_renderers_do() {
    let d = crate::decompile(&font(composites, None), None).unwrap();
    let placed = |name: &str| placed(&d.font, name, 0);
    assert_eq!(placed("C"), [of("A", 0.0, 0.0), of("B", 290.0, 180.0)]);
    assert_eq!(placed("D"), [of("B", 50.0, 20.0)]);
    assert_eq!(placed("E"), [of("C", 0.0, 0.0), of("B", 290.0, 180.0)]);
    assert_eq!(placed("F"), [of("A", 0.0, 0.0)]);
    assert!(d.warnings.iter().any(|w| w.starts_with("components placed by point matching")), "{:?}", d.warnings);
}

/// The deltas of [`composites`]: the right side of `A` moves by 100 and its top by 50, `B` by 10, the `A` of `C` by 20. Those of
/// the matched `B` of `C` say nothing.
fn bold(name: &str) -> Vec<(i16, i16)> {
    let own: &[(i16, i16)] = match name {
        "A" => &[(0, 0), (100, 0), (100, 50), (0, 50)],
        "B" => &[(10, 0); 4],
        "C" => &[(20, 0), (500, 500)],
        _ => return Vec::new(),
    };
    own.iter().copied().chain([(0, 0); 4]).collect()
}

#[test]
fn a_variable_font_keeps_matched_components_at_every_master() {
    let fixed = crate::decompile(&font(composites, None), None).unwrap();
    let bytes = font(composites, Some(&bold));
    let d = crate::decompile(&bytes, None).unwrap();
    assert_eq!(d.font.masters.len(), 2, "{:?}", d.warnings);
    for name in ["C", "D", "E", "F"] {
        assert_eq!(placed(&d.font, name, 0), placed(&fixed.font, name, 0), "{name} as in a static font");
    }
    // The third point of A is at (400, 250) now, 20 further to the right in C, and the first of B at (20, 20).
    assert_eq!(placed(&d.font, "C", 1), [of("A", 20.0, 0.0), of("B", 400.0, 230.0)]);
    assert_eq!(placed(&d.font, "E", 1), [of("C", 0.0, 0.0), of("B", 400.0, 230.0)]);
    assert_eq!(placed(&d.font, "F", 1), [of("A", 0.0, 0.0)], "left out of both masters");
    // A renderer draws C there too.
    let read = FontRef::new(&bytes).unwrap();
    let gid = d.font.glyphs.iter().position(|g| g.name == "C").unwrap();
    let mut pen = crate::CubicPen::default();
    let coords = [F2Dot14::from_f32(1.0)];
    let drawing = DrawSettings::unhinted(Size::unscaled(), LocationRef::new(&coords));
    read.outline_glyphs().get(GlyphId::new(gid as u32)).unwrap().draw(drawing, &mut pen).unwrap();
    let bounds = pen.finish().iter().map(|p| p.to_bez().unwrap().bounding_box()).reduce(|a, b| a.union(b)).unwrap();
    assert_eq!((bounds.x0, bounds.y0, bounds.x1, bounds.y1), (120.0, 0.0, 470.0, 300.0));
}

/// `X` matches a point behind ten levels of components, `Y` one behind components of an empty glyph, 40 to the 7th of them.
#[test]
fn matched_points_that_cannot_be_reached_leave_the_component_out_of_every_master() {
    let draw = |name: &str, id: Ids| {
        let matched = Anchor::Point { base: 0, component: 0 };
        let next = |chain: &str| chain.split_once(name).and_then(|(_, rest)| rest.chars().next()).map(String::from);
        match name {
            "X" => composite(id, &[("N", AT), ("B", matched)]),
            "Y" => composite(id, &[("G", AT), ("B", matched)]),
            _ => match (next("GHIJKLMZ"), next("NOPQRSTUVWA")) {
                (Some(part), _) => composite(id, &vec![(part.as_str(), AT); 40]),
                (_, Some(part)) => composite(id, &[(part.as_str(), AT)]),
                _ => composites(name, id),
            },
        }
    };
    let d = crate::decompile(&font(draw, Some(&bold)), None).unwrap();
    assert_eq!(d.font.masters.len(), 2, "{:?}", d.warnings);
    for layer in [0, 1] {
        assert_eq!(placed(&d.font, "X", layer), [of("N", 0.0, 0.0)]);
        assert_eq!(placed(&d.font, "Y", layer), [of("G", 0.0, 0.0)]);
        assert_eq!(placed(&d.font, "C", layer).len(), 2);
    }
    assert!(d.warnings.iter().any(|w| w.starts_with("components placed by point matching") && w.ends_with("(3)")), "{:?}", d.warnings);
}
