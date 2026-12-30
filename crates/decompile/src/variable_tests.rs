use crate::decompile;
use glyphcraft_compile::{Options, compile_ttf};
use glyphcraft_geom::Shape as _;
use glyphcraft_model::{Axis, Component, Font, Glyph, GlyphTable, Layer, Master, Path, PerAxis, Shape, Transform};
use skrifa::MetadataProvider;
use skrifa::outline::DrawSettings;
use skrifa::prelude::{LocationRef, Size};
use skrifa::raw::types::{F2Dot14, GlyphId};
use write_fonts::FontBuilder;
use write_fonts::tables::avar::{Avar, AxisValueMap, SegmentMaps};
use write_fonts::tables::fvar::{AxisInstanceArrays, Fvar, InstanceRecord, VariationAxisRecord};
use write_fonts::tables::gvar::{GlyphDelta, GlyphDeltas, GlyphVariations, Gvar, Tent};
use write_fonts::tables::name::{Name, NameRecord};
use write_fonts::tables::stat::{AxisRecord, AxisValue as StatValue, AxisValueTableFlags, Stat};
use write_fonts::types::{Fixed, NameId, Tag};

use super::*;

/// A, B: rectangles; C: A as a component, 50 units to the right.
fn source() -> (Font, glyphcraft_compile::Compiled) {
    let mut f = Font::new("Var Test");
    for name in ["A", "B"] {
        let mut g = f.glyph_mut(name).unwrap();
        g.layers[0].shapes.push(Shape::Path(Path::rect(60.0, 0.0, 560.0, 700.0)));
        g.layers[0].width = 620.0;
    }
    let mut c = f.glyph_mut("C").unwrap();
    c.layers[0].shapes.push(Shape::Component(Component {
        id: Default::default(),
        glyph: "A".into(),
        transform: Transform::Matrix([1.0, 0.0, 0.0, 1.0, 50.0, 0.0]),
        info: Default::default(),
        extra: Default::default(),
    }));
    c.layers[0].width = 700.0;
    drop(c);
    let compiled = compile_ttf(&f, &Options::default()).unwrap();
    (f, compiled)
}

fn tent(peak: f64) -> Vec<Tent> {
    vec![Tent::new(write_fonts::types::F2Dot14::from_f64(peak), None)]
}

/// Deltas for a rectangle: points right of x 300 move by `dx`, points above y 350 by `dy`, the
/// advance by `advance`. Every other point is left for the reader to infer.
fn rect_deltas(points: &[(i16, i16)], dx: i16, dy: i16, advance: i16) -> Vec<GlyphDelta> {
    let mut v: Vec<GlyphDelta> = points
        .iter()
        .enumerate()
        .map(|(i, (x, y))| {
            let (ddx, ddy) = (if *x > 300 { dx } else { 0 }, if *y > 350 { dy } else { 0 });
            if i % 2 == 0 { GlyphDelta::required(ddx, ddy) } else { GlyphDelta::optional(ddx, ddy) }
        })
        .collect();
    v.extend([GlyphDelta::required(0, 0), GlyphDelta::required(advance, 0), GlyphDelta::required(0, 0), GlyphDelta::required(0, 0)]);
    v
}

/// The source compiled, then given a weight axis 300–400–700 with an `avar` point (550 → 625
/// in design units), named instances, STAT labels and these variations:
/// - A: −1 narrows it by 50, +1 widens it by 100 (advance too);
/// - B: as A, plus a region peaking at 0.5 that only B uses, raising its top by 80;
/// - C: its component moves −20 at −1 and +30 at +1; the advance follows A's.
fn variable_font() -> Vec<u8> {
    let (_, compiled) = source();
    let base = FontRef::new(&compiled.bytes).unwrap();
    let glyf = base.glyf().unwrap();
    let loca = base.loca(None).unwrap();
    let mut variations = Vec::new();
    for (gid, name) in compiled.glyph_order.iter().enumerate() {
        let id = write_fonts::types::GlyphId::new(gid as u32);
        let deltas = match (name.as_str(), loca.get(id, &glyf)) {
            ("A" | "B", Some(LocaGlyph::Glyph(RawGlyph::Simple(s)))) => {
                let points: Vec<(i16, i16)> = s.points().map(|p| (p.x, p.y)).collect();
                let mut d = vec![
                    GlyphDeltas::new(tent(-1.0), rect_deltas(&points, -50, 0, -50)),
                    GlyphDeltas::new(tent(1.0), rect_deltas(&points, 100, 0, 100)),
                ];
                if name == "B" {
                    let mid = Tent::new(
                        write_fonts::types::F2Dot14::from_f64(0.5),
                        Some((write_fonts::types::F2Dot14::from_f64(0.0), write_fonts::types::F2Dot14::from_f64(1.0))),
                    );
                    d.push(GlyphDeltas::new(vec![mid], rect_deltas(&points, 0, 80, 0)));
                }
                d
            }
            ("C", Some(LocaGlyph::Glyph(RawGlyph::Composite(_)))) => {
                let phantoms =
                    |adv| [GlyphDelta::required(0, 0), GlyphDelta::required(adv, 0), GlyphDelta::required(0, 0), GlyphDelta::required(0, 0)];
                let mut low = vec![GlyphDelta::required(-20, 0)];
                low.extend(phantoms(-50));
                let mut high = vec![GlyphDelta::required(30, 0)];
                high.extend(phantoms(100));
                vec![GlyphDeltas::new(tent(-1.0), low), GlyphDeltas::new(tent(1.0), high)]
            }
            ("C", _) => panic!("C compiles to a composite glyph"),
            _ => Vec::new(),
        };
        variations.push(GlyphVariations::new(id, deltas));
    }
    let gvar = Gvar::new(variations, 1).unwrap();
    let wght = Tag::new(b"wght");
    let instance = |name: u16, user: f64| InstanceRecord {
        subfamily_name_id: NameId::new(name),
        flags: 0,
        coordinates: vec![Fixed::from_f64(user)],
        post_script_name_id: None,
    };
    let fvar = Fvar::new(AxisInstanceArrays::new(
        vec![VariationAxisRecord::new(wght, Fixed::from_f64(300.0), Fixed::from_f64(400.0), Fixed::from_f64(700.0), 0, NameId::new(256))],
        vec![instance(258, 300.0), instance(2, 400.0), instance(259, 550.0), instance(257, 700.0)],
    ));
    let f2 = write_fonts::types::F2Dot14::from_f64;
    let avar = Avar::new(vec![SegmentMaps::new(vec![
        AxisValueMap::new(f2(-1.0), f2(-1.0)),
        AxisValueMap::new(f2(0.0), f2(0.0)),
        AxisValueMap::new(f2(0.5), f2(0.75)),
        AxisValueMap::new(f2(1.0), f2(1.0)),
    ])]);
    let record = |id: u16, s: &str| NameRecord::new(3, 1, 0x409, NameId::new(id), write_fonts::OffsetMarker::new(s.to_string()));
    let name = Name::new(vec![
        record(0, "Copyright 2026 Var Type"),
        record(1, "Var Test"),
        record(2, "Regular"),
        record(9, "Vera Designer"),
        record(256, "Weight"),
        record(257, "Bold"),
        record(258, "Light"),
        record(259, "Medium"),
    ]);
    let stat = Stat::new(
        vec![AxisRecord::new(wght, NameId::new(256), 0)],
        vec![
            StatValue::format_1(0, AxisValueTableFlags::empty(), NameId::new(257), Fixed::from_f64(700.0)),
            StatValue::format_3(0, AxisValueTableFlags::ELIDABLE_AXIS_VALUE_NAME, NameId::new(2), Fixed::from_f64(400.0), Fixed::from_f64(700.0)),
        ],
        NameId::new(2),
    );
    let mut builder = FontBuilder::new();
    builder.add_table(&fvar).unwrap().add_table(&avar).unwrap().add_table(&gvar).unwrap().add_table(&name).unwrap().add_table(&stat).unwrap();
    builder.copy_missing_tables(base);
    builder.build()
}

/// The bounds skrifa draws a glyph with at `coords`, and its advance there.
fn drawn(bytes: &[u8], gid: u32, coords: &[F2Dot14]) -> (Option<glyphcraft_geom::Rect>, f64) {
    let font = FontRef::new(bytes).unwrap();
    let id = GlyphId::new(gid);
    let mut pen = crate::CubicPen::default();
    if let Some(outline) = font.outline_glyphs().get(id) {
        outline.draw(DrawSettings::unhinted(Size::unscaled(), LocationRef::new(coords)), &mut pen).unwrap();
    }
    let bounds = pen.finish().iter().map(|p| p.to_bez().unwrap().bounding_box()).reduce(|a, b| a.union(b));
    let advance = font.glyph_metrics(Size::unscaled(), LocationRef::new(coords)).advance_width(id).unwrap();
    (bounds, f64::from(advance).round())
}

fn assert_near(a: Option<glyphcraft_geom::Rect>, b: Option<glyphcraft_geom::Rect>, what: &str) {
    match (a, b) {
        (None, None) => {}
        (Some(a), Some(b)) => {
            let far = [(a.x0, b.x0), (a.y0, b.y0), (a.x1, b.x1), (a.y1, b.y1)].iter().any(|(p, q)| (p - q).abs() > 1.0);
            assert!(!far, "{what}: {a:?} vs {b:?}");
        }
        _ => panic!("{what}: {a:?} vs {b:?}"),
    }
}

fn bounds_of(b: glyphcraft_geom::BezPath) -> Option<glyphcraft_geom::Rect> {
    (!b.elements().is_empty()).then(|| b.bounding_box())
}

#[test]
fn a_variable_font_opens_with_the_font_information_of_a_static_one() {
    let f = decompile(&variable_font(), None).unwrap().font;
    assert_eq!(f.info.properties.value("copyrights"), Some("Copyright 2026 Var Type"));
    assert_eq!(f.info.properties.value("designers"), Some("Vera Designer"));
    // The axis mappings the reader adds sit beside the table values.
    assert!(f.info.params.get("Axis Mappings").is_some());
}

#[test]
fn a_variable_font_opens_into_masters_and_intermediate_layers() {
    let bytes = variable_font();
    let d = decompile(&bytes, None).unwrap();
    assert!(!d.warnings.iter().any(|w| w.starts_with(DEFAULT_ONLY)), "{:?}", d.warnings);
    assert!(!d.warnings.iter().any(|w| w.contains("gvar") || w.contains("fvar")), "{:?}", d.warnings);
    let f = d.font;

    // The axis, its user range and its STAT labels.
    assert_eq!(f.axes.len(), 1);
    let axis = &f.axes[0];
    assert_eq!((axis.tag.as_str(), axis.name.as_str(), axis.hidden), ("wght", "Weight", false));
    assert_eq!(axis.range, Some(AxisRange { minimum: 300.0, default: 400.0, maximum: 700.0 }));
    let labels: Vec<_> = axis.labels.iter().map(|l| (l.name.as_str(), l.user_value, l.elidable, l.linked_user_value)).collect();
    assert_eq!(labels, vec![("Bold", 700.0, false, None), ("Regular", 400.0, true, Some(700.0))]);
    assert_eq!(axis.ordering, Some(0));

    // The avar map as the Axis Mappings parameter: user 550 sits at design 625.
    assert_eq!(glyphcraft_model::axes::mapping_parameter(&f, "wght"), Some(vec![(300.0, 300.0), (400.0, 400.0), (550.0, 625.0), (700.0, 700.0)]));

    // The default master first and named as the origin, then one master per axis end.
    let masters: Vec<_> = f.masters.iter().map(|m| (m.id.as_str(), m.name.as_str(), m.location.in_order(&f.axes).into_owned())).collect();
    assert_eq!(masters, vec![("m01", "Regular", vec![400.0]), ("m02", "Light", vec![300.0]), ("m03", "Bold", vec![700.0])]);
    assert_eq!(f.info.params.get(glyphcraft_model::axes::ORIGIN).and_then(Value::as_str), Some("m01"));
    let instances: Vec<_> = f.instances.iter().map(|i| (i.name.as_str(), i.location.in_order(&f.axes).into_owned())).collect();
    assert_eq!(instances, vec![("Light", vec![300.0]), ("Regular", vec![400.0]), ("Medium", vec![625.0]), ("Bold", vec![700.0])]);

    // Master layers, with the inferred points and advances varied.
    let a = f.glyph("A").unwrap();
    assert_eq!(a.layers.iter().map(|l| (l.id.as_str(), l.width)).collect::<Vec<_>>(), vec![("m01", 620.0), ("m02", 570.0), ("m03", 720.0)]);
    let right = |l: &Layer| match l.shapes.first() {
        Some(Shape::Path(p)) => p.nodes.iter().map(|n| n.x).fold(f64::MIN, f64::max),
        _ => f64::NAN,
    };
    assert_eq!((right(&a.layers[1]), right(&a.layers[2])), (510.0, 660.0));
    let c = f.glyph("C").unwrap();
    let Some(Shape::Component(comp)) = c.layers[2].shapes.first() else { panic!("C keeps its component: {:?}", c.layers[2].shapes) };
    assert_eq!((comp.glyph.as_str(), comp.transform, c.layers[2].width), ("A", Transform::Matrix([1.0, 0.0, 0.0, 1.0, 80.0, 0.0]), 800.0));

    // The region only B uses becomes an intermediate layer of B at design 550.
    assert_eq!(a.layers.len(), 3);
    let b = f.glyph("B").unwrap();
    assert_eq!(b.layers.len(), 4);
    let brace = &b.layers[3];
    assert_eq!(brace.info.attrs.coordinates, PerAxis::as_read(vec![Some(550.0)]));
    // Equally near the default and the Bold master: the first, the default.
    assert_eq!(brace.master, "m01");
    assert_eq!(brace.width, 670.0);

    // Every layer draws as the font does at its location.
    let order = {
        let font = FontRef::new(&bytes).unwrap();
        (0..f.glyphs.len() as u32).map(|g| font.glyph_names().get(GlyphId::new(g)).map(|n| n.as_str().to_string())).collect::<Vec<_>>()
    };
    let at = |bits: i16| vec![F2Dot14::from_bits(bits)];
    for (gid, g) in f.glyphs.iter().enumerate() {
        assert_eq!(order.get(gid).cloned().flatten().as_deref(), Some(g.name.as_str()));
        for (master, bits) in [("m01", 0), ("m02", -16384), ("m03", 16384)] {
            let (bounds, advance) = drawn(&bytes, gid as u32, &at(bits));
            assert_near(bounds_of(f.outline(&g.name, master).unwrap()), bounds, &format!("{} {master}", g.name));
            assert_eq!(g.layers.iter().find(|l| l.id == master).unwrap().width, advance, "{} {master}", g.name);
        }
    }
    let gid_b = f.glyphs.position("B").unwrap() as u32;
    let (bounds, advance) = drawn(&bytes, gid_b, &at(8192));
    let Some(Shape::Path(p)) = brace.shapes.first() else { panic!("a path") };
    assert_near(Some(p.to_bez().unwrap().bounding_box()), bounds, "B at 0.5");
    assert_eq!(brace.width, advance);
}

#[test]
fn damaged_variable_fonts_are_errors_not_panics() {
    let good = variable_font();
    for i in (0..good.len()).step_by(7) {
        let mut bad = good.clone();
        bad[i] = bad[i].wrapping_add(97);
        let _ = decompile(&bad, None);
        let _ = open_variable(&bad, None);
    }
    for cut in (0..good.len()).step_by(53) {
        let _ = open_variable(good.get(..cut).unwrap_or_default(), None);
    }
}

#[test]
fn a_static_font_opens_as_the_static_reader_opens_it() {
    let (_, compiled) = source();
    let a = open_variable(&compiled.bytes, None).unwrap().font;
    let b = decompile(&compiled.bytes, None).unwrap().font;
    assert_eq!(a, b);
    assert_eq!(a.masters.len(), 1);
}

/// The measure of this package: compile, open, compile again, and the two fonts draw the same
/// at every master and in between.
#[test]
#[ignore = "needs the variable compile (M9.5)"]
fn a_reopened_variable_font_compiles_to_the_same_outlines_and_advances() {
    let bytes = variable_font();
    let opened = decompile(&bytes, None).unwrap().font;
    let again = glyphcraft_compile::var::compile_variable(&opened, None, &Options::default(), &Default::default()).unwrap().compiled;
    let one = FontRef::new(&bytes).unwrap();
    let two = FontRef::new(&again.bytes).unwrap();
    let names_one: Vec<String> =
        (0..one.maxp().unwrap().num_glyphs() as u32).map(|g| one.glyph_names().get(GlyphId::new(g)).unwrap().as_str().to_string()).collect();
    for user in [300.0, 350.0, 400.0, 475.0, 550.0, 625.0, 700.0] {
        let loc_one = one.axes().location([("wght", user)]);
        let loc_two = two.axes().location([("wght", user)]);
        for (gid, name) in names_one.iter().enumerate() {
            let Some(gid_two) = again.glyph_order.iter().position(|n| n == name) else { panic!("{name} is compiled again") };
            let (b1, a1) = drawn(&bytes, gid as u32, loc_one.coords());
            let (b2, a2) = drawn(&again.bytes, gid_two as u32, loc_two.coords());
            assert_near(b1, b2, &format!("{name} at {user}"));
            assert_eq!(a1, a2, "{name} at {user}");
        }
    }
}

/// One region of an `avar` version 2 store, `(start, peak, end)` per axis, and its delta.
pub(crate) type RegionDelta = (Vec<(f64, f64, f64)>, i32);

/// The static font given `axes` (tag, minimum, default, maximum), an `avar` map per axis and a
/// variation store with one row of deltas (in F2Dot14 units) per axis.
pub(crate) fn avar2_font(axes: &[(&[u8; 4], f64, f64, f64)], maps: &[&[(f64, f64)]], rows: &[Vec<RegionDelta>]) -> Vec<u8> {
    use write_fonts::NullableOffsetMarker;
    use write_fonts::tables::variations::ivs_builder::VariationStoreBuilder;
    use write_fonts::tables::variations::{DeltaSetIndexMap, RegionAxisCoordinates, VariationRegion};
    let f2 = write_fonts::types::F2Dot14::from_f64;
    let (_, compiled) = source();
    let base = FontRef::new(&compiled.bytes).unwrap();
    let records = axes
        .iter()
        .map(|&(tag, lo, de, hi)| {
            VariationAxisRecord::new(Tag::new(tag), Fixed::from_f64(lo), Fixed::from_f64(de), Fixed::from_f64(hi), 0, NameId::new(1))
        })
        .collect();
    let fvar = Fvar::new(AxisInstanceArrays::new(records, Vec::new()));
    let mut avar =
        Avar::new(maps.iter().map(|m| SegmentMaps::new(m.iter().map(|&(from, to)| AxisValueMap::new(f2(from), f2(to))).collect())).collect());
    let region_axes = rows.iter().flatten().map(|(region, _)| region.len()).max().unwrap();
    let mut store = VariationStoreBuilder::new(region_axes as u16);
    let ids: Vec<_> = rows
        .iter()
        .map(|row| {
            let region = |tents: &[(f64, f64, f64)]| {
                VariationRegion::new(tents.iter().map(|&(start, peak, end)| RegionAxisCoordinates::new(f2(start), f2(peak), f2(end))).collect())
            };
            store.add_deltas(row.iter().map(|(tents, delta)| (region(tents), *delta)).collect::<Vec<_>>())
        })
        .collect();
    let (store, remap) = store.build();
    let map: DeltaSetIndexMap = ids
        .into_iter()
        .map(|id| remap.get(id).map_or(0xFFFF_FFFF, |v| (u32::from(v.delta_set_outer_index) << 16) | u32::from(v.delta_set_inner_index)))
        .collect();
    avar.axis_index_map = NullableOffsetMarker::new(Some(map));
    avar.var_store = NullableOffsetMarker::new(Some(store));
    let mut builder = FontBuilder::new();
    builder.add_table(&fvar).unwrap().add_table(&avar).unwrap();
    builder.copy_missing_tables(base);
    builder.build()
}

/// The stored cross-axis mappings, input and output as `tag value` pairs, sorted.
fn cross_axis(f: &Font) -> Vec<(String, String)> {
    let Some(root) = f.info.user_data.get(fc_keys::CROSS_AXIS_MAPPINGS) else { return Vec::new() };
    let side = |d: &Dict, key: &str| {
        let side = d.get(key).and_then(Value::as_dict).unwrap();
        assert!(!side.entries.is_empty(), "each side names an axis");
        side.entries.iter().map(|(tag, v)| format!("{} {}", tag.as_str(), v.as_num().unwrap().as_f64())).collect::<Vec<_>>().join(", ")
    };
    let list = root.as_dict().unwrap().get("mappings").and_then(Value::as_array).unwrap();
    let mut out: Vec<_> = list.items.iter().map(|m| m.as_dict().unwrap()).map(|m| (side(m, "input"), side(m, "output"))).collect();
    out.sort();
    out
}

const IDENTITY: &[(f64, f64)] = &[(-1.0, -1.0), (0.0, 0.0), (1.0, 1.0)];
/// A region axis that does not take part.
const ANY: (f64, f64, f64) = (0.0, 0.0, 0.0);

#[test]
fn avar_version_2_opens_as_cross_axis_mappings_in_design_coordinates() {
    // The weight axis has a map of its own: user 650 is design 775 (normalized 0.75). There the
    // width narrows to -0.25 and the weight itself drops by 1638 units; at the full weight the
    // width is at -0.5. The narrowest width adds 0.125 to the weight.
    let weight: &[(f64, f64)] = &[(-1.0, -1.0), (0.0, 0.0), (0.5, 0.75), (1.0, 1.0)];
    let narrow = vec![ANY, (-1.0, -1.0, 0.0)];
    let (bolder, boldest) = (vec![(0.0, 0.75, 1.0), ANY], vec![(0.75, 1.0, 1.0), ANY]);
    let bytes = avar2_font(
        &[(b"wght", 100.0, 400.0, 900.0), (b"wdth", 75.0, 100.0, 125.0)],
        &[weight, IDENTITY],
        &[vec![(narrow, 2048), (bolder.clone(), -1638)], vec![(bolder, -4096), (boldest, -8192)]],
    );
    let d = open_variable(&bytes, None).unwrap();
    let want = [("wdth 75", "wght 462.5"), ("wght 775", "wdth 93.75, wght 725.012"), ("wght 900", "wdth 87.5")];
    assert_eq!(cross_axis(&d.font), want.map(|(i, o)| (i.to_string(), o.to_string())));
    assert_eq!(
        glyphcraft_model::axes::mapping_parameter(&d.font, "wght"),
        Some(vec![(100.0, 100.0), (400.0, 400.0), (650.0, 775.0), (900.0, 900.0)])
    );
    assert!(!d.warnings.iter().any(|w| w.contains("avar") || w.contains("cross-axis")), "{:?}", d.warnings);

    // Without a variation store there are no mappings.
    assert!(cross_axis(&open_variable(&variable_font(), None).unwrap().font).is_empty());
}

#[test]
fn avar_version_2_mappings_at_the_edges_of_the_axes() {
    // The optical size has no values below its default. The region there is out of reach; the
    // width at +1 is sent to 1.1, beyond its range.
    let bytes = avar2_font(
        &[(b"opsz", 10.0, 10.0, 20.0), (b"wdth", 75.0, 100.0, 125.0)],
        &[IDENTITY, IDENTITY],
        &[vec![(vec![ANY, (-1.0, -1.0, 0.0)], 8192)], vec![(vec![(-1.0, -1.0, 0.0), ANY], 4096), (vec![ANY, (0.0, 1.0, 1.0)], 1638)]],
    );
    let d = open_variable(&bytes, None).unwrap();
    assert_eq!(cross_axis(&d.font), [("wdth 125", "wdth 125"), ("wdth 75", "opsz 15")].map(|(i, o)| (i.to_string(), o.to_string())));
    assert!(d.warnings.iter().any(|w| w.starts_with("1 cross-axis mapping value beyond")), "{:?}", d.warnings);

    // A location where the deltas cancel out bounds the mapping before it: it stays, mapped to itself.
    let axes: &[(&[u8; 4], f64, f64, f64)] = &[(b"wght", 100.0, 400.0, 900.0), (b"wdth", 75.0, 100.0, 125.0)];
    let bytes =
        avar2_font(axes, &[IDENTITY, IDENTITY], &[Vec::new(), vec![(vec![(0.0, 0.5, 1.0), ANY], -4096), (vec![(0.5, 0.75, 1.0), ANY], 2048)]]);
    let d = open_variable(&bytes, None).unwrap();
    assert_eq!(cross_axis(&d.font), [("wght 650", "wdth 93.75"), ("wght 775", "wght 775")].map(|(i, o)| (i.to_string(), o.to_string())));
    assert!(!d.warnings.iter().any(|w| w.contains("avar")), "{:?}", d.warnings);

    // A region that ends where nothing is mapped comes from no set of mappings: the reader says so.
    let bytes = avar2_font(axes, &[IDENTITY, IDENTITY], &[Vec::new(), vec![(vec![(0.0, 0.25, 0.5), ANY], -4096)]]);
    let d = open_variable(&bytes, None).unwrap();
    assert_eq!(cross_axis(&d.font), [("wght 525".to_string(), "wdth 93.75".to_string())]);
    assert!(d.warnings.iter().any(|w| w.contains("only approximate")), "{:?}", d.warnings);

    // The default location itself moves.
    let bytes = avar2_font(axes, &[IDENTITY, IDENTITY], &[Vec::new(), vec![(vec![ANY, ANY], -4096)]]);
    let d = open_variable(&bytes, None).unwrap();
    assert_eq!(cross_axis(&d.font), [("wdth 100".to_string(), "wdth 93.75".to_string())]);
    assert!(d.warnings.iter().any(|w| w.contains("only approximate")), "{:?}", d.warnings);
}

#[test]
fn an_avar_version_2_store_that_cannot_be_read_leaves_the_mappings_out() {
    let axes: &[(&[u8; 4], f64, f64, f64)] = &[(b"wght", 100.0, 400.0, 900.0), (b"wdth", 75.0, 100.0, 125.0)];
    let weight: &[(f64, f64)] = &[(-1.0, -1.0), (0.0, 0.0), (0.5, 0.75), (1.0, 1.0)];
    // A region on a third axis the font does not have; and a corner count past the limit, from
    // eleven axes with two corners each.
    let third = vec![vec![(vec![ANY, ANY, (0.0, 1.0, 1.0)], 100)]];
    let many: Vec<(&[u8; 4], f64, f64, f64)> =
        [b"AAAA", b"BBBB", b"CCCC", b"DDDD", b"EEEE", b"FFFF", b"GGGG", b"HHHH", b"IIII", b"JJJJ", b"KKKK"].map(|t| (t, -100.0, 0.0, 100.0)).to_vec();
    let corners = vec![vec![(vec![(0.25, 0.5, 0.75); 11], 100)]];
    let mut maps = vec![weight];
    maps.resize(11, IDENTITY);
    for (bytes, why) in [
        (avar2_font(axes, &[weight, IDENTITY], &third), "more axes than the fvar table"),
        (avar2_font(&many, &maps, &corners), "more than the limit"),
    ] {
        let d = open_variable(&bytes, None).unwrap();
        assert!(d.font.info.user_data.get(fc_keys::CROSS_AXIS_MAPPINGS).is_none());
        assert!(d.warnings.iter().any(|w| w.contains("version 2") && w.contains(why)), "{:?}", d.warnings);
        // The font still opens with its axes and their own maps.
        let tag = d.font.axes[0].tag.clone();
        assert_eq!(glyphcraft_model::axes::mapping_parameter(&d.font, &tag).unwrap().len(), 4, "{tag}");
    }
}

/// `glyphs` empty glyphs on a weight axis (no `avar`, no named instances); glyph 1 has a `gvar`
/// tuple at each of `peaks` distinct locations, so every one of them becomes a master.
fn many_locations(glyphs: u16, peaks: u16) -> Vec<u8> {
    use write_fonts::from_obj::ToOwnedTable;
    use write_fonts::tables::{glyf, head::Head, hhea::Hhea, hmtx, loca::LocaFormat, maxp::Maxp};
    let (_, compiled) = source();
    let base = FontRef::new(&compiled.bytes).unwrap();
    let mut builder = glyf::GlyfLocaBuilder::new();
    for _ in 0..glyphs {
        builder.add_glyph(&glyf::Glyph::Empty).unwrap();
    }
    let (glyf_table, loca_table, format) = builder.build();
    let mut head: Head = base.head().unwrap().to_owned_table();
    head.index_to_loc_format = if format == LocaFormat::Long { 1 } else { 0 };
    let mut hhea: Hhea = base.hhea().unwrap().to_owned_table();
    hhea.number_of_h_metrics = 1;
    let hmtx_table = hmtx::Hmtx::new(vec![hmtx::LongMetric::new(500, 0)], vec![0; usize::from(glyphs) - 1]);
    let mut maxp: Maxp = base.maxp().unwrap().to_owned_table();
    maxp.num_glyphs = glyphs;
    let phantoms = || vec![GlyphDelta::required(0, 0), GlyphDelta::required(10, 0), GlyphDelta::required(0, 0), GlyphDelta::required(0, 0)];
    let variations: Vec<GlyphVariations> = (0..glyphs)
        .map(|gid| {
            let deltas = if gid == 1 { (1..=peaks).map(|k| GlyphDeltas::new(tent(f64::from(k) / 1024.0), phantoms())).collect() } else { Vec::new() };
            GlyphVariations::new(write_fonts::types::GlyphId::new(u32::from(gid)), deltas)
        })
        .collect();
    let gvar = Gvar::new(variations, 1).unwrap();
    let fvar = Fvar::new(AxisInstanceArrays::new(
        vec![VariationAxisRecord::new(
            Tag::new(b"wght"),
            Fixed::from_f64(100.0),
            Fixed::from_f64(400.0),
            Fixed::from_f64(900.0),
            0,
            NameId::new(256),
        )],
        Vec::new(),
    ));
    let mut out = FontBuilder::new();
    out.add_table(&glyf_table).unwrap().add_table(&loca_table).unwrap().add_table(&head).unwrap().add_table(&hhea).unwrap();
    out.add_table(&hmtx_table).unwrap().add_table(&maxp).unwrap().add_table(&gvar).unwrap().add_table(&fvar).unwrap();
    out.copy_missing_tables(base);
    out.build()
}

#[test]
fn a_font_that_would_open_into_too_many_layers_falls_back_to_its_default() {
    // 65,535 glyphs times 1,023 masters: tens of millions of layers, almost all of them empty.
    let bytes = many_locations(u16::MAX, 1_023);
    let refused = open_variable(&bytes, None).err();
    assert!(matches!(&refused, Some(DecompileError::Unreadable(m)) if m.contains("layers")), "{refused:?}");
    let opened = decompile(&bytes, None).unwrap();
    assert_eq!(opened.font.masters.len(), 1);
    assert!(opened.warnings.iter().any(|w| w.contains("only the default instance")), "{:?}", opened.warnings);
    // A few glyphs at a few locations still open.
    let small = open_variable(&many_locations(8, 40), None).unwrap();
    assert_eq!(small.font.masters.len(), 41);
}

#[test]
fn an_avar_map_with_too_many_points_falls_back_to_the_default() {
    let (_, compiled) = source();
    let base = FontRef::new(&compiled.bytes).unwrap();
    let f2 = write_fonts::types::F2Dot14::from_f64;
    let count = 20_000u32;
    let points: Vec<AxisValueMap> = (0..=count)
        .map(|k| {
            let v = -1.0 + 2.0 * f64::from(k) / f64::from(count);
            AxisValueMap::new(f2(v), f2(v))
        })
        .collect();
    let avar = Avar::new(vec![SegmentMaps::new(points)]);
    let instances: Vec<InstanceRecord> = (0..2_000)
        .map(|k| InstanceRecord {
            subfamily_name_id: NameId::new(2),
            flags: 0,
            coordinates: vec![Fixed::from_f64(300.0 + f64::from(k) * 0.2)],
            post_script_name_id: None,
        })
        .collect();
    let fvar = Fvar::new(AxisInstanceArrays::new(
        vec![VariationAxisRecord::new(Tag::new(b"wght"), Fixed::from_f64(300.0), Fixed::from_f64(400.0), Fixed::from_f64(700.0), 0, NameId::new(2))],
        instances,
    ));
    let mut builder = FontBuilder::new();
    builder.add_table(&fvar).unwrap().add_table(&avar).unwrap();
    builder.copy_missing_tables(base);
    let bytes = builder.build();
    let refused = open_variable(&bytes, None).err();
    assert!(matches!(&refused, Some(DecompileError::Unreadable(m)) if m.contains("avar")), "{refused:?}");
    let opened = decompile(&bytes, None).unwrap();
    assert!(opened.warnings.iter().any(|w| w.contains("only the default instance")), "{:?}", opened.warnings);
}

#[test]
fn many_named_instances_read_their_names_from_one_pass_over_the_name_table() {
    // 3,000 instances, each with a name record of its own: looking each one up by scanning the
    // whole name table would make millions of record checks. The name table's 16-bit
    // offsets reach 64 KB, records and text together, so the names are short numbers.
    let (_, compiled) = source();
    let base = FontRef::new(&compiled.bytes).unwrap();
    let count = 3_000u16;
    let mut records = vec![NameRecord::new(3, 1, 0x409, NameId::new(1), write_fonts::OffsetMarker::new("Var Test".to_string()))];
    records.extend((0..count).map(|k| NameRecord::new(3, 1, 0x409, NameId::new(256 + k), write_fonts::OffsetMarker::new(k.to_string()))));
    let instances: Vec<InstanceRecord> = (0..count)
        .map(|k| InstanceRecord {
            subfamily_name_id: NameId::new(256 + k),
            flags: 0,
            coordinates: vec![Fixed::from_f64(400.0)],
            post_script_name_id: None,
        })
        .collect();
    let fvar = Fvar::new(AxisInstanceArrays::new(
        vec![VariationAxisRecord::new(Tag::new(b"wght"), Fixed::from_f64(300.0), Fixed::from_f64(400.0), Fixed::from_f64(700.0), 0, NameId::new(1))],
        instances,
    ));
    let mut builder = FontBuilder::new();
    builder.add_table(&fvar).unwrap().add_table(&Name::new(records)).unwrap();
    builder.copy_missing_tables(base);
    let opened = open_variable(&builder.build(), None).unwrap();
    assert_eq!(opened.font.instances.len(), usize::from(count));
    assert_eq!(opened.font.instances.last().unwrap().name, (count - 1).to_string());
}

#[test]
fn many_instances_naming_one_id_with_many_records_choose_the_record_once() {
    // 5,000 records in other languages and one English record all under name ID 256, and 5,000
    // instances naming it: choosing the record per lookup would make 25 million record checks.
    // The English record (English, Singapore) sorts after the others, so a per-lookup search
    // passes all of them each time. The name table's 16-bit storage offset caps the record count
    // near 5,400.
    let (_, compiled) = source();
    let base = FontRef::new(&compiled.bytes).unwrap();
    let count = 5_000u16;
    // In the table's sort order: platform, encoding, language, then name ID.
    let mut records = vec![
        NameRecord::new(3, 1, 0x409, NameId::new(1), write_fonts::OffsetMarker::new("Var Test".to_string())),
        NameRecord::new(3, 1, 0x4809, NameId::new(256), write_fonts::OffsetMarker::new("Book".to_string())),
    ];
    // A name table holds one record per platform, encoding, language and name ID, so each of
    // the other records has a language of its own, none of them English (primary language 9).
    let others = (0x412u16..).filter(|l| l & 0x3ff != 0x09).take(usize::from(count));
    records
        .extend(others.enumerate().map(|(k, l)| NameRecord::new(3, 1, l, NameId::new(256), write_fonts::OffsetMarker::new(format!("k{}", k % 10)))));
    records.sort();
    let font = |instances: u16| {
        let instances: Vec<InstanceRecord> = (0..instances)
            .map(|_| InstanceRecord {
                subfamily_name_id: NameId::new(256),
                flags: 0,
                coordinates: vec![Fixed::from_f64(400.0)],
                post_script_name_id: None,
            })
            .collect();
        let fvar = Fvar::new(AxisInstanceArrays::new(
            vec![VariationAxisRecord::new(
                Tag::new(b"wght"),
                Fixed::from_f64(300.0),
                Fixed::from_f64(400.0),
                Fixed::from_f64(700.0),
                0,
                NameId::new(1),
            )],
            instances,
        ));
        let mut builder = FontBuilder::new();
        builder.add_table(&fvar).unwrap().add_table(&Name::new(records.clone())).unwrap();
        builder.copy_missing_tables(base.clone());
        builder.build()
    };
    // The fastest of three opens, so a busy machine does not decide the comparison.
    let open_time = |bytes: &[u8]| {
        let mut runs: Vec<_> = (0..3)
            .map(|_| {
                let started = std::time::Instant::now();
                let opened = open_variable(bytes, None).unwrap();
                (started.elapsed(), opened)
            })
            .collect();
        runs.sort_by_key(|(t, _)| *t);
        runs.swap_remove(0)
    };
    let (few, many) = (font(50), font(count));
    let (few_time, _) = open_time(&few);
    let (many_time, opened) = open_time(&many);
    // Lookups that each search the records grow with the instances (a hundredfold here); one
    // choice per ID does not.
    assert!(many_time < few_time * 2 + std::time::Duration::from_millis(60), "{many_time:?} for {count} instances, {few_time:?} for 50");
    assert_eq!(opened.font.instances.len(), usize::from(count));
    assert!(opened.font.instances.iter().all(|i| i.name == "Book"));
}

/// A and V in a Thin (wght 100) and a Black (900) master, whose glyphs are `widen` wider; `A V`
/// kerns −50 and −100, `V A` −30 at both.
fn kerned_two_masters(widen: f64) -> Vec<u8> {
    compiled(&two_kerned_masters(widen))
}

fn compiled(f: &Font) -> Vec<u8> {
    glyphcraft_compile::var::compile_variable(f, None, &Options::default(), &Default::default()).unwrap().compiled.bytes
}

/// The font of [`kerned_two_masters`].
fn two_kerned_masters(widen: f64) -> Font {
    let mut f = Font::new("Kern Test");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    f.masters = Arc::new(vec![
        Master { id: "thin".into(), name: "Thin".into(), location: PerAxis::as_read(vec![100.0]), ..Master::default() },
        Master { id: "black".into(), name: "Black".into(), location: PerAxis::as_read(vec![900.0]), ..Master::default() },
    ]);
    let glyph = |name: &str, unicode: u32| {
        let mut g = Glyph::new(name);
        g.unicodes = vec![unicode];
        g.layers = [("thin", 100.0), ("black", 100.0 + widen)]
            .map(|(master, w)| {
                let mut l = Layer::new(master, w + 200.0);
                l.id = master.into();
                l.shapes = vec![Shape::Path(Path::rect(0.0, 0.0, w, 700.0))];
                l
            })
            .to_vec();
        Arc::new(g)
    };
    f.glyphs = GlyphTable::from_glyphs(vec![glyph("A", 0x41), glyph("V", 0x56)]);
    let kerning = Arc::make_mut(&mut f.kerning);
    for (master, first, second, value) in
        [("thin", "A", "V", -50.0), ("black", "A", "V", -100.0), ("thin", "V", "A", -30.0), ("black", "V", "A", -30.0)]
    {
        kerning.ltr.set(master, first, second, value);
    }
    f
}

/// The pair kerns −20 at wght 500, where the masters give −75. Only `H` has an intermediate layer there, so the location is
/// no master and the document has no place for the value.
#[test]
fn kerning_that_peaks_between_the_masters_is_warned_about() {
    let mut f = two_kerned_masters(200.0);
    f.kerning = Arc::default();
    let layer = |master: &str, id: &str, w: f64| {
        let mut l = Layer::new(master, 600.0);
        l.id = id.into();
        l.shapes = vec![Shape::Path(Path::rect(0.0, 0.0, w, 700.0))];
        l
    };
    let mut h = Glyph::new("H");
    h.unicodes = vec![0x48];
    h.layers = vec![layer("thin", "thin", 100.0), layer("black", "black", 300.0), layer("thin", "h-500", 280.0)];
    h.layers[2].info.attrs.coordinates = PerAxis::as_read(vec![Some(500.0)]);
    f.glyphs.push(h);
    let code = "pos A V (-50 wght=500:-20 wght=900:-100);";
    Arc::make_mut(&mut f.features).features.push(glyphcraft_model::Snippet { name: "kern".into(), code: code.into(), ..Default::default() });
    let d = decompile(&compiled(&f), None).unwrap();
    let warned = d.warnings.iter().any(|w| w.starts_with(crate::peaks::KERNING_BETWEEN) && w.contains("(1 value)"));
    // Read as kerning it is warned about; kept as feature code it holds the value.
    assert_eq!(warned, !d.font.kerning.is_empty(), "{:?}", d.warnings);
    assert!(warned || d.font.features.features.iter().any(|s| s.code.contains("wght=0.5n:-20")), "{:?}", d.font.features);
    assert!(!decompile(&kerned_two_masters(200.0), None).unwrap().warnings.iter().any(|w| w.starts_with(crate::peaks::KERNING_BETWEEN)));
}

#[test]
fn a_variable_font_opens_with_the_kerning_of_every_master() {
    // The second font's glyphs are the same in both masters: only the kerning varies.
    for widen in [200.0, 0.0] {
        opens_with_both_kernings(&kerned_two_masters(widen));
    }
}

fn opens_with_both_kernings(bytes: &[u8]) {
    let d = decompile(bytes, None).unwrap();
    assert!(!d.warnings.iter().any(|w| w.contains("kerning")), "{:?}", d.warnings);
    let f = d.font;
    assert_eq!(f.masters.len(), 2);
    let pair = |at: f64, first: &str, second: &str| {
        let master = f.masters.iter().find(|m| m.location.values().next().is_some_and(|l| (l - at).abs() < 0.5)).unwrap();
        f.kerning.ltr.get(&master.id, first, second)
    };
    assert_eq!(pair(100.0, "A", "V"), Some(-50.0));
    assert_eq!(pair(900.0, "A", "V"), Some(-100.0));
    // A value with no device is the same at both.
    assert_eq!(pair(100.0, "V", "A"), Some(-30.0));
    assert_eq!(pair(900.0, "V", "A"), Some(-30.0));
}

/// Past the work the masters may take, the rest get the default master's kerning, and the document says so.
#[test]
fn masters_whose_kerning_is_not_read_get_the_defaults() {
    let bytes = kerned_two_masters(200.0);
    let sfnt = FontRef::new(&bytes).unwrap();
    let mut font = decompile(&bytes, None).unwrap().font;
    let names: Vec<String> = font.glyphs.iter().map(|g| g.name.clone()).collect();
    let sources: Vec<Source> = [(MASTER, 0.0), ("second", 0.5), ("third", 1.0)]
        .into_iter()
        .map(|(master, at)| Source { peak: Vec::new(), coords: vec![F2Dot14::from_f64(at)], master: master.into() })
        .collect();
    Arc::make_mut(&mut font.kerning).ltr.0.retain(|m| m.master == MASTER);
    for (steps, second, third, warned) in [(0, -50.0, -50.0, true), (1, -75.0, -50.0, true), (MAX_MASTER_KERNING, -75.0, -100.0, false)] {
        let (mut f, mut warnings) = (font.clone(), Vec::new());
        vary_kerning(&sfnt, &mut f, &sources, &names, steps, &mut warnings);
        let pair = |master: &str| f.kerning.ltr.get(master, "A", "V");
        assert_eq!((pair(MASTER), pair("second"), pair("third")), (Some(-50.0), Some(second), Some(third)), "{steps}");
        assert_eq!(warnings.iter().any(|w| w.starts_with("kerning was read only in part")), warned, "{steps}: {warnings:?}");
    }
}

#[test]
fn design_coordinates_normalize_back_to_the_fonts_own_values() {
    for (min, default, max) in [(0.0, 0.0, 1.0), (100.0, 400.0, 900.0), (-0.25, 0.0, 0.5), (0.0, 1000.0, 65_535.0)] {
        for bits in (-ONE..=ONE).step_by(7).chain([-ONE, 0, ONE]) {
            let design = design_coordinate(min, default, max, norm(bits));
            let span = if design < default { default - min } else { max - default };
            let back = if span == 0.0 { 0.0 } else { (design - default) / span };
            let want = if bits < 0 && min == default { 0 } else { bits };
            assert_eq!((back * f64::from(ONE)).round() as i16, want, "{min} {default} {max} at {bits}");
        }
    }
    assert_eq!(design_coordinate(100.0, 400.0, 900.0, 0.5), 650.0);
    // Three decimals are enough on a wide axis.
    assert_eq!(design_coordinate(100.0, 100.0, 900.0, norm(5461)), 366.65);
}

/// Thin and Black whose metrics vary: the ascender and descender (800, −200 and 860, −240), the
/// underline position (−100 and −150) and the vertical metrics of `A`; `B` states none.
#[test]
fn metrics_and_vertical_metrics_follow_the_masters() {
    use glyphcraft_model::plist::{Number, Value};
    let mut f = Font::new("Vertical");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    f.masters = Arc::new(vec![
        Master { id: "thin".into(), name: "Thin".into(), location: PerAxis::as_read(vec![100.0]), ..Master::default() },
        Master { id: "black".into(), name: "Black".into(), location: PerAxis::as_read(vec![900.0]), ..Master::default() },
    ]);
    for (id, ascender, descender) in [("thin", 800.0, -200.0), ("black", 860.0, -240.0)] {
        f.set_metric_pos(id, metric::ASCENDER, ascender).unwrap();
        f.set_metric_pos(id, metric::DESCENDER, descender).unwrap();
    }
    let int = |v: i64| Value::Number(Number::int(v));
    for (name, v) in [("vheaVertAscender", 500), ("vheaVertDescender", -500), ("vheaVertLineGap", 0)] {
        Arc::make_mut(&mut f.info).params.set(name, int(v));
    }
    Arc::make_mut(&mut f.masters)[1].params.set("underlinePosition", int(-150));
    let glyph = |name: &str, unicode: u32, own: Option<[(f64, f64); 2]>| {
        let mut g = Glyph::new(name);
        g.unicodes = vec![unicode];
        for (i, (master, w)) in [("thin", 500.0), ("black", 560.0)].into_iter().enumerate() {
            let mut l = Layer::new(master, w + 100.0);
            l.shapes = vec![Shape::Path(Path::rect(0.0, 0.0, w, 700.0))];
            if let Some(own) = own {
                (l.info.vert_width, l.info.vert_origin) = (Some(own[i].0), Some(own[i].1));
            }
            g.layers.push(l);
        }
        Arc::new(g)
    };
    f.glyphs = GlyphTable::from_glyphs(vec![glyph("A", 0x41, Some([(1010.0, 20.0), (1130.0, 50.0)])), glyph("B", 0x42, None)]);
    let bytes = glyphcraft_compile::var::compile_variable(&f, None, &Options::default(), &Default::default()).unwrap().compiled.bytes;

    let d = decompile(&bytes, None).unwrap();
    assert!(!d.warnings.iter().any(|w| w.contains("VVAR") || w.contains("MVAR")), "{:?}", d.warnings);
    let vertical = |name: &str| -> Vec<(Option<f64>, Option<f64>)> {
        d.font.glyph(name).unwrap().layers.iter().map(|l| (l.info.vert_width, l.info.vert_origin)).collect()
    };
    assert_eq!(vertical("A"), [(Some(1010.0), Some(20.0)), (Some(1130.0), Some(50.0))]);
    assert_eq!(vertical("B"), [(None, None), (None, None)]);
    let black = &d.font.masters[1];
    assert_eq!(d.font.metric_pos(black, metric::ASCENDER, 0.0), 860.0);
    assert_eq!(black.params.get("underlinePosition").and_then(Value::as_num).map(|n| n.as_f64()), Some(-150.0));
    assert!(black.params.get("winAscent").is_none(), "it follows from the master's ascender: {:?}", black.params);
}

/// Hinting at each master (H7.open.5).
mod hinting {
    use std::sync::Arc;

    use glyphcraft_compile::var::{VarFlavour, VariableOptions, compile_variable};
    use glyphcraft_compile::{CffOptions, Compiled};
    use glyphcraft_hinting::settings::CVT_TABLE;
    use glyphcraft_hinting::{Edge, NodeRef, PsHint, PsHintKind, ps_hints, set_ps_hints};
    use glyphcraft_model::plist::{Str, Value};
    use glyphcraft_model::{AlignmentZone, Axis, Font, Path, Shape};
    use skrifa::MetadataProvider;
    use skrifa::raw::FontRef;
    use skrifa::raw::ps::cff::CffFontRef;
    use skrifa::raw::types::Tag;

    use super::*;

    /// Two masters on a weight axis (m01 at 100, m02 at 200); `H` is a box 100 wide in the first and
    /// 300 in the second, the only glyph that varies.
    fn two_masters() -> Font {
        let mut f = Font::new("Hint Var");
        f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() }].into();
        let masters = Arc::make_mut(&mut f.masters);
        masters[0].location = PerAxis::as_read(vec![100.0]);
        let mut bold = masters[0].clone();
        bold.id = "m02".into();
        bold.name = "Bold".into();
        bold.location = PerAxis::as_read(vec![200.0]);
        masters.push(bold);
        for i in 0..f.glyphs.len() {
            let mut g = f.glyphs.get_mut_at(i).unwrap();
            let mut layer = g.layers[0].clone();
            layer.id = "m02".into();
            layer.master = "m02".into();
            g.layers.push(layer);
        }
        let mut h = f.glyph_mut("H").unwrap();
        h.layers[0].shapes = vec![Shape::Path(Path::rect(0.0, 0.0, 100.0, 700.0))];
        h.layers[1].shapes = vec![Shape::Path(Path::rect(0.0, 0.0, 300.0, 700.0))];
        drop(h);
        f
    }

    fn table(c: &Compiled, tag: &[u8; 4]) -> Option<Vec<u8>> {
        FontRef::new(&c.bytes).unwrap().table_data(Tag::new(tag)).map(|t| t.as_bytes().to_vec())
    }

    #[test]
    fn each_master_of_an_opened_truetype_font_keeps_its_control_values() {
        let mut f = two_masters();
        let masters = Arc::make_mut(&mut f.masters);
        masters[0].params.set(CVT_TABLE, Value::String(Str::new("100, 50, -10")));
        masters[1].params.set(CVT_TABLE, Value::String(Str::new("121, 50, -20")));
        let first = compile_variable(&f, None, &Options::default(), &VariableOptions::default()).unwrap().compiled;
        assert!(table(&first, b"cvar").is_some(), "{:?}", first.warnings);

        let d = decompile(&first.bytes, None).unwrap();
        let cvt = |id: &str| d.font.master(id).unwrap().params.get(CVT_TABLE).and_then(Value::as_str).map(str::to_owned);
        assert_eq!(cvt("m01").as_deref(), Some("100, 50, -10"));
        assert_eq!(cvt("m02").as_deref(), Some("121, 50, -20"));
        assert!(!d.warnings.iter().any(|w| w.contains("cvar")), "{:?}", d.warnings);

        let second = compile_variable(&d.font, None, &Options::default(), &VariableOptions::default()).unwrap().compiled;
        assert_eq!(table(&second, b"cvt "), table(&first, b"cvt "));
        assert_eq!(table(&second, b"cvar"), table(&first, b"cvar"), "{:?}", second.warnings);
    }

    /// The BlueValues zones of the `CFF2` Private DICT of `c` at `wght`.
    fn blues(c: &Compiled, wght: f32) -> Vec<(i32, i32)> {
        let font = FontRef::new(&c.bytes).unwrap();
        let data = font.table_data(Tag::new(b"CFF2")).unwrap();
        let cff = CffFontRef::new_cff2(data.as_bytes(), None).unwrap();
        let location = font.axes().location([("wght", wght)]);
        let (_, params) = cff.subfont_hinted(0, location.coords()).unwrap();
        params.blues.values().iter().map(|(lo, hi)| (lo.to_i32(), hi.to_i32())).collect()
    }

    #[test]
    fn cff2_outlines_are_rounded_to_whole_units_at_every_master() {
        let mut f = two_masters();
        {
            let mut h = f.glyph_mut("H").unwrap();
            h.layers[0].shapes = vec![Shape::Path(Path::rect(0.0, 0.0, 100.75, 744.75))];
            h.layers[1].shapes = vec![Shape::Path(Path::rect(0.0, 0.0, 300.5, 744.75))];
        }
        let cff = CffOptions { round_tolerance: Some(0.0), ..Default::default() };
        let options = Options { cff, ..Options::default() };
        let var = VariableOptions { flavour: VarFlavour::Cff2, ..VariableOptions::default() };
        let bytes = compile_variable(&f, None, &options, &var).unwrap().compiled.bytes;
        let back = decompile(&bytes, None).unwrap().font;
        let h = back.glyph("H").unwrap();
        for (master, corner) in [("m01", (101.0, 745.0)), ("m02", (301.0, 745.0))] {
            let layer = h.layers.iter().find(|l| l.master == master).unwrap();
            let Shape::Path(p) = &layer.shapes[0] else { panic!("a path") };
            assert!(p.nodes.iter().any(|n| (n.x, n.y) == corner), "{master}: {:?}", p.nodes);
        }
    }

    #[test]
    fn a_cff2_font_with_points_on_one_place_in_one_master_opens_compatible_and_exports_again() {
        let var = VariableOptions { flavour: VarFlavour::Cff2, ..VariableOptions::default() };
        let corners = [(0.0, 0.0), (400.0, 0.0), (500.0, 300.0), (400.0, 700.0), (0.0, 700.0)];
        let outline = |corners: &[(f64, f64)]| {
            Shape::Path(Path::new(true, corners.iter().map(|&(x, y)| glyphcraft_model::Node::new(x, y, glyphcraft_model::NodeKind::Line)).collect()))
        };
        for master in 0..2 {
            for i in 0..corners.len() {
                let mut f = two_masters();
                let mut moved = corners;
                moved[i] = corners[(i + 1) % corners.len()];
                {
                    let mut h = f.glyph_mut("H").unwrap();
                    h.layers[master].shapes = vec![outline(&moved)];
                    h.layers[1 - master].shapes = vec![outline(&corners)];
                }
                let bytes = compile_variable(&f, None, &Options::default(), &var).unwrap().compiled.bytes;
                let back = decompile(&bytes, None).unwrap().font;
                let h = back.glyph("H").unwrap();
                for layer in &h.layers {
                    let Shape::Path(p) = &layer.shapes[0] else { panic!("a path") };
                    assert_eq!(p.nodes.len(), corners.len(), "master {master}, corner {i}: {:?}", p.nodes);
                }
                compile_variable(&back, None, &Options::default(), &var).unwrap();
            }
        }
    }

    #[test]
    fn each_master_of_an_opened_cff2_font_keeps_its_zones_and_stems() {
        let node = |p, n| Edge::Node(NodeRef::new(p, n));
        let mut f = two_masters();
        for (i, (pos, size)) in [(600.0, 10.0), (610.0, 12.0)].into_iter().enumerate() {
            Arc::make_mut(&mut f.masters)[i].zones = vec![AlignmentZone { pos, size }];
        }
        {
            // A stem from the bottom left node up to 80 and one across the box.
            let hints = [PsHint::stem(true, node(0, 0), Edge::Value(80.0)), PsHint::stem(false, node(0, 0), node(0, 1))];
            let mut h = f.glyph_mut("H").unwrap();
            set_ps_hints(&mut h.layers[0], &hints).unwrap();
        }
        let options = Options { subroutinize: Some(false), ..Options::default() };
        let var = VariableOptions { flavour: VarFlavour::Cff2, ..VariableOptions::default() };
        let first = compile_variable(&f, None, &options, &var).unwrap().compiled;
        assert_ne!(blues(&first, 100.0), blues(&first, 200.0), "the zones vary in the source");

        let d = decompile(&first.bytes, None).unwrap();
        assert!(!d.warnings.iter().any(|w| w.contains("hints were not kept")), "{:?}", d.warnings);
        // Each master layer's stems, as numbers.
        let h = d.font.glyph("H").unwrap();
        for (master, width) in [("m01", 100.0), ("m02", 300.0)] {
            let layer = h.layers.iter().find(|l| l.master == master).unwrap().clone();
            let got: Vec<(bool, PsHintKind, (f64, f64))> =
                ps_hints(&layer).unwrap().into_iter().map(|(_, hint)| (hint.horizontal, hint.kind, hint.edges(&layer).unwrap())).collect();
            for want in [(true, PsHintKind::Stem, (0.0, 80.0)), (false, PsHintKind::Stem, (0.0, width))] {
                assert!(got.contains(&want), "{master}: {got:?}");
            }
        }
        // Each master's zones.
        for (master, pos, size) in [("m01", 600.0, 10.0), ("m02", 610.0, 12.0)] {
            let zones = &d.font.master(master).unwrap().zones;
            assert!(zones.iter().any(|z| z.pos == pos && z.size == size), "{master}: {zones:?}");
        }

        // Without its axes it is a static font, which has the ones of the default master.
        let whole = FontRef::new(&first.bytes).unwrap();
        let mut fixed = write_fonts::FontBuilder::new();
        for record in whole.table_directory.table_records().iter().filter(|r| r.tag() != Tag::new(b"fvar")) {
            fixed.add_raw(record.tag(), whole.table_data(record.tag()).unwrap().as_bytes().to_vec());
        }
        let opened = decompile(&fixed.build(), None).unwrap().font;
        let layer = &opened.glyph("H").unwrap().layers[0];
        let edges: Vec<(bool, (f64, f64))> =
            ps_hints(layer).unwrap().into_iter().map(|(_, hint)| (hint.horizontal, hint.edges(layer).unwrap())).collect();
        assert!(edges.contains(&(true, (0.0, 80.0))) && edges.contains(&(false, (0.0, 100.0))), "{edges:?}");
        assert!(opened.masters[0].zones.iter().any(|z| z.pos == 600.0 && z.size == 10.0), "{:?}", opened.masters[0].zones);

        let second = compile_variable(&d.font, None, &options, &var).unwrap().compiled;
        for wght in [100.0, 150.0, 200.0] {
            assert_eq!(blues(&second, wght), blues(&first, wght), "at {wght}");
        }
    }
}
