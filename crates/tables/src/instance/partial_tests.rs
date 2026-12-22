//! Partial instances of a two-axis font built in code. The values of the pinning test come from
//! fontTools 4.66.1 `varLib.instancer.instantiateVariableFont` run on the same font built with
//! `fontBuilder` (same glyphs, deltas and axes). The other tests check the instancer's own
//! invariant: inside the new ranges, the partial instance pinned at a location gives the
//! original font pinned there, to within one unit of rounding.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic, clippy::expect_used)]

use read_fonts::{FontData, FontRead};
use write_fonts::tables::avar::{Avar, AxisValueMap, SegmentMaps};
use write_fonts::tables::fvar::{AxisInstanceArrays, Fvar, InstanceRecord, VariationAxisRecord};
use write_fonts::tables::gvar::{GlyphDelta, GlyphDeltas, GlyphVariations, Gvar};
use write_fonts::tables::hvar::Hvar;
use write_fonts::tables::mvar::{Mvar, ValueRecord};
use write_fonts::tables::variations::ivs_builder::VariationStoreBuilder;
use write_fonts::tables::variations::{RegionAxisCoordinates, Tent as WTent, VariationRegion};
use write_fonts::types::{F2Dot14, Fixed, GlyphId, MajorMinor, NameId, Tag as WTag};

use super::super::glyf::{self, Component, Composite, Glyph, Simple};
use super::super::{AxisLimit, InstanceOptions, full, instantiate, static_tables};
use super::*;
use crate::sfnt::Flavour;

const WGHT: Tag = *b"wght";
const WDTH: Tag = *b"wdth";

fn be16(v: &mut Vec<u8>, x: u16) {
    v.extend_from_slice(&x.to_be_bytes());
}

fn head(long: bool) -> Vec<u8> {
    let mut h = vec![0u8; 54];
    h[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    h[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
    h[18..20].copy_from_slice(&1000u16.to_be_bytes());
    h[50..52].copy_from_slice(&u16::from(long).to_be_bytes());
    h
}

fn maxp(glyphs: u16) -> Vec<u8> {
    let mut m = vec![0u8; 32];
    m[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    m[4..6].copy_from_slice(&glyphs.to_be_bytes());
    m
}

fn hhea(long: u16) -> Vec<u8> {
    let mut h = vec![0u8; 36];
    h[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    h[4..6].copy_from_slice(&800i16.to_be_bytes());
    h[6..8].copy_from_slice(&(-200i16).to_be_bytes());
    h[34..36].copy_from_slice(&long.to_be_bytes());
    h
}

/// `OS/2` version 4 with weight 400, width 5 and an x-height of 500.
fn os2() -> Vec<u8> {
    let mut o = vec![0u8; 96];
    o[0..2].copy_from_slice(&4u16.to_be_bytes());
    o[4..6].copy_from_slice(&400u16.to_be_bytes());
    o[6..8].copy_from_slice(&5u16.to_be_bytes());
    o[86..88].copy_from_slice(&500i16.to_be_bytes());
    o
}

fn tents(wght: (f32, f32, f32), wdth: (f32, f32, f32)) -> Vec<WTent> {
    let t = |(s, p, e): (f32, f32, f32)| WTent::new(F2Dot14::from_f32(p), Some((F2Dot14::from_f32(s), F2Dot14::from_f32(e))));
    vec![t(wght), t(wdth)]
}

const UP: (f32, f32, f32) = (0.0, 1.0, 1.0);
const DOWN: (f32, f32, f32) = (-1.0, -1.0, 0.0);
const OFF: (f32, f32, f32) = (0.0, 0.0, 0.0);

fn region(wght: (f32, f32, f32), wdth: (f32, f32, f32)) -> VariationRegion {
    let c = |(s, p, e): (f32, f32, f32)| RegionAxisCoordinates::new(F2Dot14::from_f32(s), F2Dot14::from_f32(p), F2Dot14::from_f32(e));
    VariationRegion::new(vec![c(wght), c(wdth)])
}

/// `.notdef` (empty), `A` (a square 100,0–500,700, advance 600) and `B` (A offset by 50,
/// advance 700) on wght 100–400–900 and wdth 75–100–125. A has deltas at each axis end, at the
/// corner wght+1 wdth+1, and an intermediate wght region (0, 0.5, 1); its wght+1 tuple leaves
/// two points to inference. B's component moves at wght+1. `MVAR` varies the x-height, `HVAR`
/// the advances; `avar`, when asked, maps wght 0.5 to 0.25. One named instance at wght 650,
/// wdth 100.
fn variable_font(with_avar: bool) -> SfntFont {
    let square = Glyph::Simple(Simple {
        bbox: [100, 0, 500, 700],
        end_pts: vec![3],
        instructions: Vec::new(),
        flags: vec![1; 4],
        points: vec![(100.0, 0.0), (100.0, 700.0), (500.0, 700.0), (500.0, 0.0)],
    });
    let composite = Glyph::Composite(Composite {
        bbox: [150, 0, 550, 700],
        components: vec![Component { flags: 0x0006, gid: 1, dx: 50.0, dy: 0.0, points: (0, 0), transform_raw: Vec::new(), transform: None }],
        instructions: None,
    });
    let (glyf_bytes, loca, long) = glyf::write_glyf(&[Glyph::Empty, square, composite]).unwrap();
    let mut hmtx = Vec::new();
    for (adv, lsb) in [(500u16, 0i16), (600, 100), (700, 150)] {
        be16(&mut hmtx, adv);
        be16(&mut hmtx, lsb as u16);
    }
    let r = GlyphDelta::required;
    let o = GlyphDelta::optional;
    let all = |d: [(i16, i16); 8]| d.iter().map(|&(x, y)| r(x, y)).collect::<Vec<_>>();
    let gvar = Gvar::new(
        vec![
            GlyphVariations::new(GlyphId::new(0), vec![]),
            GlyphVariations::new(
                GlyphId::new(1),
                vec![
                    GlyphDeltas::new(tents(UP, OFF), vec![r(-20, 0), o(-20, 50), r(20, 50), o(20, 0), o(0, 0), r(40, 0), o(0, 0), o(0, 0)]),
                    GlyphDeltas::new(tents(DOWN, OFF), all([(10, 0), (10, -30), (-10, -30), (-10, 0), (0, 0), (-20, 0), (0, 0), (0, 0)])),
                    GlyphDeltas::new(tents(OFF, UP), all([(0, 0), (0, 0), (100, 0), (100, 0), (0, 0), (100, 0), (0, 0), (0, 0)])),
                    GlyphDeltas::new(tents(OFF, DOWN), all([(0, 0), (0, 0), (-50, 0), (-50, 0), (0, 0), (-50, 0), (0, 0), (0, 0)])),
                    GlyphDeltas::new(tents(UP, UP), all([(0, 0), (0, 10), (30, 10), (30, 0), (0, 0), (30, 0), (0, 0), (0, 0)])),
                    GlyphDeltas::new(tents((0.0, 0.5, 1.0), OFF), all([(0, 0), (0, 20), (0, 20), (0, 0), (0, 0), (0, 0), (0, 0), (0, 0)])),
                ],
            ),
            GlyphVariations::new(GlyphId::new(2), vec![GlyphDeltas::new(tents(UP, OFF), vec![r(30, 10), r(0, 0), r(60, 0), r(0, 0), r(0, 0)])]),
        ],
        2,
    )
    .unwrap();
    let axis = |tag: &[u8; 4], min: f64, def: f64, max: f64, name: u16| {
        VariationAxisRecord::new(WTag::new(tag), Fixed::from_f64(min), Fixed::from_f64(def), Fixed::from_f64(max), 0, NameId::new(name))
    };
    let instance = InstanceRecord {
        subfamily_name_id: NameId::new(258),
        flags: 0,
        coordinates: vec![Fixed::from_f64(650.0), Fixed::from_f64(100.0)],
        post_script_name_id: None,
    };
    let fvar =
        Fvar::new(AxisInstanceArrays::new(vec![axis(b"wght", 100.0, 400.0, 900.0, 256), axis(b"wdth", 75.0, 100.0, 125.0, 257)], vec![instance]));

    let mut builder = VariationStoreBuilder::new(2);
    let temp = builder.add_deltas(vec![(region(UP, OFF), 40), (region(OFF, UP), 10)]);
    let (store, remap) = builder.build();
    let index = remap.get(temp).unwrap();
    let mvar = Mvar::new(
        MajorMinor::new(1, 0),
        Some(store),
        vec![ValueRecord::new(WTag::new(b"xhgt"), index.delta_set_outer_index, index.delta_set_inner_index)],
    );
    let mut builder = VariationStoreBuilder::new_with_implicit_indices(2);
    builder.add_deltas::<i32>(Vec::new());
    builder.add_deltas(vec![(region(UP, OFF), 40), (region(DOWN, OFF), -20), (region(OFF, UP), 100), (region(OFF, DOWN), -50)]);
    builder.add_deltas(vec![(region(UP, OFF), 60)]);
    let (hstore, _) = builder.build();
    let hvar = Hvar::new(hstore, None, None, None);

    let mut post = vec![0u8; 32];
    post[0..4].copy_from_slice(&0x0003_0000u32.to_be_bytes());
    let mut font = SfntFont::new(Flavour::TrueType);
    font.insert(*b"head", head(long));
    font.insert(*b"maxp", maxp(3));
    font.insert(*b"hhea", hhea(3));
    font.insert(*b"hmtx", hmtx);
    font.insert(*b"OS/2", os2());
    font.insert(*b"post", post);
    font.insert(*b"loca", loca);
    font.insert(*b"glyf", glyf_bytes);
    font.insert(*b"gvar", write_fonts::dump_table(&gvar).unwrap());
    font.insert(*b"fvar", write_fonts::dump_table(&fvar).unwrap());
    font.insert(*b"MVAR", write_fonts::dump_table(&mvar).unwrap());
    font.insert(*b"HVAR", write_fonts::dump_table(&hvar).unwrap());
    if with_avar {
        let map = |a: i16, b: i16| AxisValueMap::new(F2Dot14::from_bits(a), F2Dot14::from_bits(b));
        let avar =
            Avar::new(vec![SegmentMaps::new(vec![map(-16384, -16384), map(0, 0), map(8192, 4096), map(16384, 16384)]), SegmentMaps::new(vec![])]);
        font.insert(*b"avar", write_fonts::dump_table(&avar).unwrap());
    }
    font
}

/// A's points, B's component offset, every advance and the x-height.
#[derive(Debug, PartialEq)]
struct Outline {
    a: Vec<(f64, f64)>,
    b: (f64, f64),
    advances: Vec<u16>,
    x_height: i16,
}

fn outline(font: &SfntFont) -> Outline {
    let long = static_tables::u16_at(font.get(*b"head").unwrap(), 50).unwrap() != 0;
    let glyphs = glyf::read_glyf(font.get(*b"glyf").unwrap(), font.get(*b"loca").unwrap(), long, 3).unwrap();
    let Glyph::Simple(a) = &glyphs[1] else { panic!("A stays simple") };
    let Glyph::Composite(b) = &glyphs[2] else { panic!("B stays composite") };
    let hmtx = glyf::read_metrics(font.get(*b"hmtx").unwrap(), font.get(*b"hhea").unwrap(), 3).unwrap();
    Outline {
        a: a.points.clone(),
        b: (b.components[0].dx, b.components[0].dy),
        advances: hmtx.advances,
        x_height: static_tables::u16_at(font.get(*b"OS/2").unwrap(), 86).unwrap() as i16,
    }
}

fn close(got: &Outline, want: &Outline, what: &str) {
    let near = |a: f64, b: f64| (a - b).abs() <= 1.0;
    assert_eq!(got.a.len(), want.a.len(), "{what}");
    for (g, w) in got.a.iter().zip(&want.a) {
        assert!(near(g.0, w.0) && near(g.1, w.1), "{what}: {got:?} != {want:?}");
    }
    assert!(near(got.b.0, want.b.0) && near(got.b.1, want.b.1), "{what}: {got:?} != {want:?}");
    for (g, w) in got.advances.iter().zip(&want.advances) {
        assert!(near(f64::from(*g), f64::from(*w)), "{what}: {got:?} != {want:?}");
    }
    assert!((got.x_height - want.x_height).abs() <= 1, "{what}: {got:?} != {want:?}");
}

fn options(limits: Vec<(Tag, AxisLimit)>) -> InstanceOptions {
    InstanceOptions { limits, ..InstanceOptions::default() }
}

fn axes_of(font: &SfntFont) -> Vec<(Tag, f64, f64, f64)> {
    crate::variations::fvar_axes(font).unwrap().into_iter().map(|a| (a.tag, a.minimum, a.default, a.maximum)).collect()
}

#[test]
fn pinning_one_of_two_axes_matches_the_instancer() {
    let font = variable_font(false);
    let partial = instantiate(&font, &options(vec![(WGHT, AxisLimit::Pin(650.0))])).unwrap();
    assert_eq!(axes_of(&partial), vec![(WDTH, 75.0, 100.0, 125.0)]);
    let gvar = read_fonts::tables::gvar::Gvar::read(FontData::new(partial.get(*b"gvar").unwrap())).unwrap();
    assert_eq!(gvar.axis_count(), 1);
    let fvar = read_fonts::tables::fvar::Fvar::read(FontData::new(partial.get(*b"fvar").unwrap())).unwrap();
    assert_eq!(fvar.instance_count(), 1, "the named instance sits at the pinned weight");
    // fontTools: A [(90, 0), (90, 745), (510, 745), (510, 0)], B at (65, 5), advances 620 and 730.
    let at_default = outline(&partial);
    assert_eq!(at_default.a, vec![(90.0, 0.0), (90.0, 745.0), (510.0, 745.0), (510.0, 0.0)]);
    assert_eq!(at_default.b, (65.0, 5.0));
    assert_eq!(at_default.advances, vec![500, 620, 730]);
    assert_eq!(at_default.x_height, 520, "half of MVAR's wght delta of 40");
    let hmtx = glyf::read_metrics(partial.get(*b"hmtx").unwrap(), partial.get(*b"hhea").unwrap(), 3).unwrap();
    assert_eq!(hmtx.bearings, vec![0, 90, 155]);
    // HVAR and MVAR keep only their wdth regions.
    for tag in [*b"HVAR", *b"MVAR"] {
        let data = partial.get(tag).unwrap();
        let offset = if tag == *b"MVAR" {
            usize::from(static_tables::u16_at(data, 10).unwrap())
        } else {
            usize::from(static_tables::u16_at(data, 6).unwrap())
        };
        let store = read_fonts::tables::variations::ItemVariationStore::read(FontData::new(&data[offset..])).unwrap();
        let regions = store.variation_region_list().unwrap();
        assert_eq!(regions.axis_count(), 1, "{}", tag_str(tag));
        assert!(regions.region_count() >= 1, "{}", tag_str(tag));
    }

    // fontTools, the partial font pinned again: wdth 125 and 87.5.
    let wide = outline(&full::full_instance(&partial, &[(WDTH, 125.0)]).unwrap());
    assert_eq!(wide.a, vec![(90.0, 0.0), (90.0, 750.0), (625.0, 750.0), (625.0, 0.0)]);
    assert_eq!(wide.advances, vec![500, 735, 730]);
    assert_eq!(wide.x_height, 530);
    let narrow = outline(&full::full_instance(&partial, &[(WDTH, 87.5)]).unwrap());
    assert_eq!(narrow.a, vec![(90.0, 0.0), (90.0, 745.0), (485.0, 745.0), (485.0, 0.0)]);
    assert_eq!(narrow.advances, vec![500, 595, 730]);
}

/// Pins the partial instance at each location and compares with the original pinned there.
fn check_invariant(font: &SfntFont, partial: &SfntFont, weights: &[f64], widths: &[f64]) {
    for &w in weights {
        for &d in widths {
            let mut location = Vec::new();
            if crate::variations::fvar_axes(partial).unwrap().iter().any(|a| a.tag == WGHT) {
                location.push((WGHT, w));
            }
            if crate::variations::fvar_axes(partial).unwrap().iter().any(|a| a.tag == WDTH) {
                location.push((WDTH, d));
            }
            let got = outline(&full::full_instance(partial, &location).unwrap());
            let want = outline(&full::full_instance(font, &[(WGHT, w), (WDTH, d)]).unwrap());
            close(&got, &want, &format!("wght {w}, wdth {d}"));
        }
    }
}

#[test]
fn limiting_a_range_keeps_the_font_inside_it() {
    let font = variable_font(false);
    let limits = vec![(WGHT, AxisLimit::Range { min: f64::NEG_INFINITY, default: None, max: 700.0 })];
    let partial = instantiate(&font, &options(limits)).unwrap();
    assert_eq!(axes_of(&partial), vec![(WGHT, 100.0, 400.0, 700.0), (WDTH, 75.0, 100.0, 125.0)]);
    assert_eq!(outline(&partial), outline(&font), "the default does not move");
    check_invariant(&font, &partial, &[100.0, 250.0, 400.0, 520.0, 650.0, 700.0], &[75.0, 100.0, 112.5, 125.0]);
}

#[test]
fn a_range_with_a_new_default_moves_the_default_and_rebases_avar() {
    let font = variable_font(true);
    let limits = vec![(WGHT, AxisLimit::Range { min: 300.0, default: Some(600.0), max: 900.0 })];
    let partial = instantiate(&font, &options(limits)).unwrap();
    assert_eq!(axes_of(&partial), vec![(WGHT, 300.0, 600.0, 900.0), (WDTH, 75.0, 100.0, 125.0)]);
    close(&outline(&partial), &outline(&full::full_instance(&font, &[(WGHT, 600.0)]).unwrap()), "the new default");
    assert_eq!(static_tables::u16_at(partial.get(*b"OS/2").unwrap(), 4), Some(600), "usWeightClass follows the new default");
    check_invariant(&font, &partial, &[300.0, 350.0, 400.0, 500.0, 600.0, 650.0, 800.0, 900.0], &[75.0, 100.0, 125.0]);
    let fvar = read_fonts::tables::fvar::Fvar::read(FontData::new(partial.get(*b"fvar").unwrap())).unwrap();
    assert_eq!(fvar.instance_count(), 1, "650 lies inside the new range");
}

#[test]
fn dropping_an_axis_pins_it_at_its_default() {
    let font = variable_font(false);
    let partial = instantiate(&font, &options(vec![(WDTH, AxisLimit::Drop)])).unwrap();
    assert_eq!(axes_of(&partial), vec![(WGHT, 100.0, 400.0, 900.0)]);
    assert_eq!(outline(&partial), outline(&font));
    check_invariant(&font, &partial, &[100.0, 300.0, 400.0, 650.0, 900.0], &[100.0]);
}

#[test]
fn a_range_clamped_to_one_value_gives_a_static_font() {
    let font = variable_font(false);
    let limits = vec![(WGHT, AxisLimit::Range { min: 950.0, default: None, max: 1000.0 }), (WDTH, AxisLimit::Drop)];
    let out = instantiate(&font, &options(limits)).unwrap();
    assert!(out.get(*b"fvar").is_none(), "both axes end up pinned");
    close(&outline(&out), &outline(&full::full_instance(&font, &[(WGHT, 900.0)]).unwrap()), "pinned at the maximum");
}

#[test]
fn bad_ranges_are_refused_and_change_nothing() {
    let font = variable_font(false);
    let before = font.clone();
    for limit in [
        AxisLimit::Range { min: 700.0, default: None, max: 300.0 },
        AxisLimit::Range { min: 300.0, default: Some(800.0), max: 700.0 },
        AxisLimit::Range { min: f64::NAN, default: None, max: 700.0 },
    ] {
        let err = instantiate(&font, &options(vec![(WGHT, limit)])).unwrap_err();
        assert!(matches!(err, TablesError::BadOptions(_)), "{err}");
    }
    let err = instantiate(&font, &options(vec![(*b"opsz", AxisLimit::Range { min: 8.0, default: None, max: 12.0 })])).unwrap_err();
    assert!(matches!(err, TablesError::BadOptions(_)), "{err}");
    let mut v2 = font.clone();
    let mut avar = vec![0u8, 3, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0];
    avar.extend_from_slice(&[0; 8]);
    v2.insert(*b"avar", avar);
    let err = instantiate(&v2, &options(vec![(WGHT, AxisLimit::Pin(500.0))])).unwrap_err();
    assert!(matches!(err, TablesError::Unsupported(_)), "{err}");
    assert_eq!(font, before);
}

#[test]
fn many_distinct_feature_variation_conditions_are_kept_in_linear_time() {
    // 200,000 records, each with its own wght filter range: comparing every kept condition set
    // with every earlier one could not finish.
    let font = variable_font(false);
    let limits = resolve_limits(&font, &[(WGHT, AxisLimit::Range { min: 300.0, default: None, max: 900.0 })]).unwrap();
    let count = 200_000u32;
    let records: Vec<FeatureVariationRecord> = (0..count)
        .map(|k| {
            let min = F2Dot14::from_bits((k % 16_000) as i16);
            let max = F2Dot14::from_bits(16_384 - (k / 16_000) as i16);
            FeatureVariationRecord::new(Some(ConditionSet::new(vec![Condition::Format1AxisRange(ConditionFormat1::new(0, min, max))])), None)
        })
        .collect();
    let mut features = OffsetMarker::new(FeatureList::new(Vec::new()));
    let mut variations = NullableOffsetMarker::new(Some(FeatureVariations::new(records)));
    partial_feature_variations(&mut features, &mut variations, &limits, None).unwrap();
    let kept = variations.as_ref().map_or(0, |v| v.feature_variation_records.len());
    assert_eq!(kept, count as usize, "every condition set differs");
}

#[test]
fn a_cvar_too_large_to_hold_is_refused_before_its_deltas_are_made() {
    // 4,095 tuples over a cvt of 524,288 values: 17 GB of deltas held together.
    let mut font = variable_font(false);
    font.insert(*b"cvt ", vec![0u8; 1 << 20]);
    let tuples = 0x0FFFu16;
    let mut cvar = Vec::new();
    for v in [1u16, 0, tuples, 8 + 8 * tuples] {
        be16(&mut cvar, v);
    }
    for _ in 0..tuples {
        for v in [2u16, 0xA000, 0x4000, 0] {
            be16(&mut cvar, v);
        }
    }
    for _ in 0..tuples {
        cvar.extend_from_slice(&[0x00, 0x80]);
    }
    font.insert(*b"cvar", cvar);
    let limits = vec![(WGHT, AxisLimit::Range { min: 300.0, default: None, max: 900.0 })];
    let r = instantiate(&font, &options(limits));
    assert!(matches!(r, Err(TablesError::TooLarge { what: "the bytes of deltas one item holds while rebasing", .. })), "{r:?}");
}

/// [`variable_font`] with an `avar` version 2 table: the wdth coordinate moves by +0.5 at wght
/// +1 (its row in the store), wght's row is empty; with `with_v1`, wght's segment map is the one
/// of `variable_font(true)`.
fn avar2_font(with_v1: bool) -> SfntFont {
    let mut font = variable_font(false);
    let map = |a: i16, b: i16| AxisValueMap::new(F2Dot14::from_bits(a), F2Dot14::from_bits(b));
    let wght = if with_v1 { vec![map(-16384, -16384), map(0, 0), map(8192, 4096), map(16384, 16384)] } else { Vec::new() };
    let mut builder = VariationStoreBuilder::new_with_implicit_indices(2);
    builder.add_deltas::<i32>(Vec::new());
    builder.add_deltas(vec![(region(UP, OFF), 8192)]);
    let (store, _) = builder.build();
    let avar = Avar {
        axis_segment_maps: vec![SegmentMaps::new(wght), SegmentMaps::new(Vec::new())],
        axis_index_map: NullableOffsetMarker::new(None),
        var_store: NullableOffsetMarker::new(Some(store)),
    };
    font.insert(*b"avar", write_fonts::dump_table(&avar).unwrap());
    font
}

fn fvar_flags(font: &SfntFont) -> Vec<u16> {
    let fvar = read_fonts::tables::fvar::Fvar::read(FontData::new(font.get(*b"fvar").unwrap())).unwrap();
    fvar.axes().unwrap().iter().map(|a| a.flags()).collect()
}

#[test]
fn avar2_partial_instances_match_the_instancer() {
    // fontTools 4.66.1 on the same font built with `fontBuilder`: each partial instance, and A's
    // points and advance in the static instances of the original at the locations.
    let a = |x0: f64, x1: f64, top: f64, advance: u16| (vec![(x0, 0.0), (x0, top), (x1, top), (x1, 0.0)], advance);
    type Case = (bool, Vec<(Tag, AxisLimit)>, Vec<(Tag, f64, f64, f64)>, Vec<(Vec<(Tag, f64)>, (Vec<(f64, f64)>, u16))>);
    let cases: Vec<Case> = vec![
        // wght's row is empty: the pinned axis is self-contained and leaves the font.
        (
            false,
            vec![(WGHT, AxisLimit::Pin(650.0))],
            vec![(WDTH, 75.0, 100.0, 125.0)],
            vec![
                (vec![(WDTH, 75.0)], a(90.0, 473.0, 745.0, 583)),
                (vec![(WDTH, 110.0)], a(90.0, 585.0, 748.0, 695)),
                (vec![(WDTH, 125.0)], a(90.0, 625.0, 750.0, 735)),
            ],
        ),
        // wdth's row varies with wght: the pinned axis stays, hidden.
        (
            false,
            vec![(WDTH, AxisLimit::Pin(110.0))],
            vec![(WGHT, 100.0, 400.0, 900.0), (WDTH, 110.0, 110.0, 110.0)],
            vec![
                (vec![(WGHT, 100.0)], a(110.0, 530.0, 670.0, 620)),
                (vec![(WGHT, 650.0)], a(90.0, 585.0, 748.0, 695)),
                (vec![(WGHT, 900.0)], a(80.0, 637.0, 759.0, 757)),
            ],
        ),
        // A new default under a segment map with an interior point.
        (
            true,
            vec![(WGHT, AxisLimit::Range { min: 300.0, default: Some(600.0), max: 900.0 })],
            vec![(WGHT, 300.0, 600.0, 900.0), (WDTH, 75.0, 100.0, 125.0)],
            vec![
                (vec![(WGHT, 300.0), (WDTH, 75.0)], a(103.0, 447.0, 690.0, 543)),
                (vec![(WGHT, 450.0), (WDTH, 110.0)], a(99.0, 544.0, 705.0, 645)),
                (vec![(WGHT, 600.0), (WDTH, 100.0)], a(96.0, 515.0, 718.0, 619)),
                (vec![(WGHT, 800.0), (WDTH, 125.0)], a(86.0, 635.0, 754.0, 749)),
            ],
        ),
        (
            false,
            vec![(WDTH, AxisLimit::Range { min: 90.0, default: None, max: 120.0 })],
            vec![(WGHT, 100.0, 400.0, 900.0), (WDTH, 90.0, 100.0, 120.0)],
            vec![(vec![(WGHT, 900.0), (WDTH, 90.0)], a(80.0, 533.0, 751.0, 653)), (vec![(WGHT, 650.0), (WDTH, 120.0)], a(90.0, 625.0, 750.0, 735))],
        ),
    ];
    for (with_v1, limits, axes, locations) in cases {
        let font = avar2_font(with_v1);
        let what = format!("{limits:?}");
        let pins: Vec<(Tag, f64)> = limits.iter().filter_map(|(t, l)| if let AxisLimit::Pin(v) = l { Some((*t, *v)) } else { None }).collect();
        let partial = instantiate(&font, &options(limits)).unwrap();
        assert_eq!(axes_of(&partial), axes, "{what}");
        assert_eq!(static_tables::u16_at(partial.get(*b"avar").unwrap(), 0), Some(2), "{what}: avar stays version 2");
        let hidden: Vec<u16> = axes.iter().map(|(_, min, _, max)| u16::from(min == max)).collect();
        assert_eq!(fvar_flags(&partial), hidden, "{what}");
        let near = |x: f64, y: f64| (x - y).abs() <= 1.0;
        for (location, (points, advance)) in locations {
            let direct: Vec<(Tag, f64)> = location.iter().chain(&pins).copied().collect();
            for (source, at, label) in [(&font, &direct, "the original"), (&partial, &location, "the partial instance")] {
                let got = outline(&full::full_instance(source, at).unwrap());
                let same = got.a.iter().zip(&points).all(|(g, w)| near(g.0, w.0) && near(g.1, w.1));
                assert!(
                    same && near(f64::from(got.advances[1]), f64::from(advance)),
                    "{what}, {label} at {at:?}: {:?} {} != {points:?} {advance}",
                    got.a,
                    got.advances[1]
                );
            }
        }
    }
}

/// [`variable_font`] with a `COLR` table: A paints a variable solid whose alpha (0.5) gains
/// 0.25 at wght +1, inside a variable clip box (0, 0, 500, 700) whose xMax gains 50 at wght +1
/// and yMax 20 at wdth +1.
fn colr_font() -> SfntFont {
    let mut font = variable_font(false);
    let mut builder = VariationStoreBuilder::new_with_implicit_indices(2);
    builder.add_deltas(vec![(region(UP, OFF), 4096)]);
    builder.add_deltas::<i32>(Vec::new());
    builder.add_deltas::<i32>(Vec::new());
    builder.add_deltas(vec![(region(UP, OFF), 50)]);
    builder.add_deltas(vec![(region(OFF, UP), 20)]);
    let (store, _) = builder.build();
    let store = write_fonts::dump_table(&store).unwrap();
    let mut t = Vec::new();
    for v in [1u16, 0, 0, 0, 0, 0, 0] {
        be16(&mut t, v);
    }
    for v in [34u32, 0, 53, 0, 78] {
        t.extend_from_slice(&v.to_be_bytes());
    }
    // 34: the base glyph list, A's paint at +10.
    t.extend_from_slice(&1u32.to_be_bytes());
    be16(&mut t, 1);
    t.extend_from_slice(&10u32.to_be_bytes());
    // 44: a variable solid, palette entry 0, alpha 0.5, variation index 0.
    t.push(3);
    be16(&mut t, 0);
    be16(&mut t, 0x2000);
    t.extend_from_slice(&0u32.to_be_bytes());
    // 53: the clip list, A's box at +12.
    t.push(1);
    t.extend_from_slice(&1u32.to_be_bytes());
    be16(&mut t, 1);
    be16(&mut t, 1);
    t.extend_from_slice(&[0, 0, 12]);
    // 65: a variable clip box, variation indexes 1 to 4.
    t.push(2);
    for v in [0u16, 0, 500, 700] {
        be16(&mut t, v);
    }
    t.extend_from_slice(&1u32.to_be_bytes());
    assert_eq!(t.len(), 78);
    t.extend_from_slice(&store);
    font.insert(*b"COLR", t);
    font
}

#[test]
fn variable_colr_fields_take_their_default_deltas() {
    let font = colr_font();
    let colr_store_axes = |f: &SfntFont| {
        let data = f.get(*b"COLR").unwrap();
        let offset = u32::from_be_bytes(data[30..34].try_into().unwrap()) as usize;
        (offset != 0).then(|| {
            let store = read_fonts::tables::variations::ItemVariationStore::read(FontData::new(&data[offset..])).unwrap();
            store.variation_region_list().unwrap().axis_count()
        })
    };
    // Static: wght 650 is 0.5 (alpha + 2048 units, xMax + 25), wdth 110 is 0.4 (yMax + 8).
    let static_ = full::full_instance(&font, &[(WGHT, 650.0), (WDTH, 110.0)]).unwrap();
    assert_eq!(
        super::super::colr::varied_values(static_.get(*b"COLR").unwrap()),
        vec![(vec![0x2800], 0xFFFF_FFFF), (vec![0, 0, 525, 708], 0xFFFF_FFFF)]
    );
    assert_eq!(colr_store_axes(&static_), None, "the variation data goes");
    // Partial: wght pinned at 650; wdth keeps its region and the indexes stay.
    let partial = instantiate(&font, &options(vec![(WGHT, AxisLimit::Pin(650.0))])).unwrap();
    assert_eq!(super::super::colr::varied_values(partial.get(*b"COLR").unwrap()), vec![(vec![0x2800], 0), (vec![0, 0, 525, 700], 1)]);
    assert_eq!(colr_store_axes(&partial), Some(1));
    let wide = full::full_instance(&partial, &[(WDTH, 125.0)]).unwrap();
    assert_eq!(super::super::colr::varied_values(wide.get(*b"COLR").unwrap())[1].0, vec![0, 0, 525, 720]);
}

#[test]
fn a_feature_variation_settled_by_the_pinned_axis_holds_where_the_ones_before_it_do_not() {
    // wdth from 0.5 swaps in lookup 1, else wght from 0.5 lookup 2. With wght pinned at 0.6 the
    // second always holds: lookup 2 at the default and wherever the first does not hold.
    let font = variable_font(false);
    let feature = |lookup: u16| write_fonts::tables::layout::Feature::new(None, vec![lookup]);
    let record = |axis: u16, lookup: u16| {
        let condition = Condition::format_1_axis_range(axis, F2Dot14::from_f32(0.5), F2Dot14::ONE);
        let subst = write_fonts::tables::layout::FeatureTableSubstitutionRecord::new(0, feature(lookup));
        FeatureVariationRecord::new(Some(ConditionSet::new(vec![condition])), Some(FeatureTableSubstitution::new(vec![subst])))
    };
    let lookups_of =
        |r: &FeatureVariationRecord| r.feature_table_substitution.as_ref().map(|s| s.substitutions[0].alternate_feature.lookup_list_indices.clone());
    let run = |records: Vec<FeatureVariationRecord>, weight: f64| {
        let limits = resolve_limits(&font, &[(WGHT, AxisLimit::Pin(weight))]).unwrap();
        let rvrn = write_fonts::tables::layout::FeatureRecord::new(WTag::new(b"rvrn"), feature(0));
        let mut features = OffsetMarker::new(FeatureList::new(vec![rvrn]));
        let mut variations = NullableOffsetMarker::new(Some(FeatureVariations::new(records)));
        partial_feature_variations(&mut features, &mut variations, &limits, None).unwrap();
        let kept: Vec<(usize, Option<Vec<u16>>)> = variations
            .as_ref()
            .map(|v| {
                v.feature_variation_records.iter().map(|r| (r.condition_set.as_ref().map_or(0, |s| s.conditions.len()), lookups_of(r))).collect()
            })
            .unwrap_or_default();
        (features.feature_records[0].feature.lookup_list_indices.clone(), kept)
    };
    assert_eq!(run(vec![record(1, 1), record(0, 2)], 700.0), (vec![2], vec![(1, Some(vec![1])), (0, Some(vec![2]))]));
    // First in the list, it hides the record after it, and the features alone say so.
    assert_eq!(run(vec![record(0, 2), record(1, 1)], 700.0), (vec![2], vec![]));
    // Pinned where it does not hold, it goes, and nothing holds at the default.
    assert_eq!(run(vec![record(1, 1), record(0, 2)], 400.0), (vec![0], vec![(1, Some(vec![1]))]));
}

#[test]
fn a_record_that_leaves_out_a_feature_the_new_default_changes_restores_it() {
    use write_fonts::tables::layout as wl;
    // wdth from 0.5 swaps lookup 11 into feature 1, else wght from 0.5 lookup 12 into feature 0, else wdth to
    // −0.5 substitutes nothing. The default moves to wght 700, where the second holds.
    let font = variable_font(false);
    let feature = |lookup: u16| wl::Feature::new(None, vec![lookup]);
    let record = |condition: Condition, subst: Option<(u16, u16)>| {
        let subst = subst.map(|(f, l)| FeatureTableSubstitution::new(vec![wl::FeatureTableSubstitutionRecord::new(f, feature(l))]));
        FeatureVariationRecord::new(Some(ConditionSet::new(vec![condition])), subst)
    };
    let records =
        vec![record(between(1, 0.5, 1.0), Some((1, 11))), record(between(0, 0.5, 1.0), Some((0, 12))), record(between(1, -1.0, -0.5), None)];
    let limit = AxisLimit::Range { min: 400.0, default: Some(700.0), max: 900.0 };
    let limits = resolve_limits(&font, &[(WGHT, limit)]).unwrap();
    let mut features = OffsetMarker::new(FeatureList::new(
        [(b"liga", 0), (b"rvrn", 1)].iter().map(|(tag, l)| wl::FeatureRecord::new(WTag::new(tag), feature(*l))).collect(),
    ));
    let mut variations = NullableOffsetMarker::new(Some(FeatureVariations::new(records)));
    partial_feature_variations(&mut features, &mut variations, &limits, None).unwrap();
    let applied: Vec<Vec<u16>> = features.feature_records.iter().map(|r| r.feature.lookup_list_indices.clone()).collect();
    assert_eq!(applied, [[12], [1]]);
    let got: Vec<Vec<(u16, Vec<u16>)>> = variations
        .as_ref()
        .unwrap()
        .feature_variation_records
        .iter()
        .map(|r| {
            let subst = r.feature_table_substitution.as_ref().unwrap();
            subst.substitutions.iter().map(|s| (s.feature_index, s.alternate_feature.lookup_list_indices.clone())).collect()
        })
        .collect();
    assert_eq!(got, [vec![(0, vec![0]), (1, vec![11])], vec![(0, vec![12])], vec![(0, vec![0])], vec![(0, vec![0])]]);
}

#[test]
fn a_cvar_without_control_values_goes() {
    let mut font = variable_font(false);
    font.insert(*b"cvar", vec![0, 1, 0, 0, 0, 0, 0, 8]);
    let partial = instantiate(&font, &options(vec![(WGHT, AxisLimit::Pin(650.0))])).unwrap();
    assert!(partial.get(*b"cvar").is_none());
}

/// [`colr_font`] with A's paint a chain of `n` composites, each drawing the next one twice.
fn doubling_colr_font(n: usize) -> SfntFont {
    let mut font = colr_font();
    let mut t = font.get(*b"COLR").unwrap().to_vec();
    let paint = t.len() as u32 - 34;
    t[40..44].copy_from_slice(&paint.to_be_bytes());
    for _ in 0..n {
        t.extend_from_slice(&[32, 0, 0, 8, 3, 0, 0, 8]);
    }
    // A solid of palette entry 0.
    t.extend_from_slice(&[2, 0, 0, 0x40, 0]);
    font.insert(*b"COLR", t);
    font
}

#[test]
fn colr_paints_that_multiply_or_nest_too_deep_are_refused() {
    let limits = || options(vec![(WGHT, AxisLimit::Pin(650.0))]);
    assert!(instantiate(&doubling_colr_font(4), &limits()).is_ok());
    let r = instantiate(&doubling_colr_font(40), &limits());
    assert!(matches!(r, Err(TablesError::TooLarge { .. })), "2^40 paints");
    let r = instantiate(&doubling_colr_font(100), &limits());
    assert!(matches!(&r, Err(TablesError::Invalid(m)) if m.contains("nests paints")), "100 levels");
    // A gradient whose colour line claims more stops than any table holds, named by every layer.
    let mut font = colr_font();
    let mut t = font.get(*b"COLR").unwrap().to_vec();
    let list = t.len() as u32;
    t[18..22].copy_from_slice(&list.to_be_bytes());
    let layers = 1000u32;
    t.extend_from_slice(&layers.to_be_bytes());
    for _ in 0..layers {
        t.extend_from_slice(&(4 + 4 * layers).to_be_bytes());
    }
    t.extend_from_slice(&[5, 0, 0, 20]);
    t.extend_from_slice(&[0; 16]);
    t.extend_from_slice(&[0, 0xFF, 0xFF]);
    font.insert(*b"COLR", t);
    let r = instantiate(&font, &limits());
    assert!(matches!(r, Err(TablesError::TooLarge { what: "the colour stops of a COLR table", .. })));
}

/// A condition that `axis` lies between two normalised values.
fn between(axis: u16, min: f32, max: f32) -> Condition {
    Condition::format_1_axis_range(axis, F2Dot14::from_f32(min), F2Dot14::from_f32(max))
}

fn all_of(list: Vec<Condition>) -> Condition {
    Condition::format_3_and(list.len() as u8, list)
}

fn any_of(list: Vec<Condition>) -> Condition {
    Condition::format_4_or(list.len() as u8, list)
}

/// [`variable_font`] with a `GSUB` whose one feature has lookup 0, or the lookup of the first
/// record that holds (`None`: no substitution table), and a `GDEF` store of two items: 64 at
/// wght 1 and −32 at wght −1; 80 at wdth 1.
fn font_with_records(records: Vec<(Option<Vec<Condition>>, Option<u16>)>) -> SfntFont {
    use write_fonts::tables::layout as wl;
    let feature = |lookup: u16| wl::Feature::new(None, vec![lookup]);
    let records = records
        .into_iter()
        .map(|(conditions, lookup)| {
            let subst = lookup.map(|l| FeatureTableSubstitution::new(vec![wl::FeatureTableSubstitutionRecord::new(0, feature(l))]));
            FeatureVariationRecord::new(conditions.map(ConditionSet::new), subst)
        })
        .collect();
    let features = FeatureList::new(vec![wl::FeatureRecord::new(WTag::new(b"rvrn"), feature(0))]);
    let lookups = wl::LookupList::new(Vec::<write_fonts::tables::gsub::SubstitutionLookup>::new());
    let mut gsub = Gsub::new(wl::ScriptList::new(Vec::new()), features, lookups);
    gsub.feature_variations = NullableOffsetMarker::new(Some(FeatureVariations::new(records)));
    let mut builder = VariationStoreBuilder::new_with_implicit_indices(2);
    builder.add_deltas(vec![(region(UP, OFF), 64), (region(DOWN, OFF), -32)]);
    builder.add_deltas(vec![(region(OFF, UP), 80)]);
    let gdef = Gdef { item_var_store: NullableOffsetMarker::new(Some(builder.build().0)), ..Default::default() };
    let mut font = variable_font(false);
    font.insert(*b"GSUB", write_fonts::dump_table(&gsub).unwrap());
    font.insert(*b"GDEF", write_fonts::dump_table(&gdef).unwrap());
    font
}

/// The lookups of the feature of [`font_with_records`], and how many records `GSUB` has left.
fn lookups_and_records(font: &SfntFont) -> (Vec<u16>, usize) {
    let gsub = read_fonts::tables::gsub::Gsub::read(FontData::new(font.get(*b"GSUB").unwrap())).unwrap();
    let list = gsub.feature_list().unwrap();
    let feature = list.feature_records()[0].feature(list.offset_data()).unwrap();
    let lookups = feature.lookup_list_indices().iter().map(|l| l.get()).collect();
    (lookups, gsub.feature_variations().map_or(0, |v| v.unwrap().feature_variation_records().len()))
}

#[test]
fn feature_variations_of_every_condition_format_follow_the_new_ranges() {
    let value = |default: i16, item: u32| Condition::format_2_variable_value(default, item);
    let not = Condition::format_5_negate;
    let records = || -> Vec<(Option<Vec<Condition>>, Option<u16>)> {
        vec![
            (Some(vec![value(-40, 0)]), Some(1)),
            (Some(vec![all_of(vec![between(0, 0.25, 1.0), between(1, 0.25, 1.0)])]), Some(2)),
            (Some(vec![value(-20, 1), not(between(0, -1.0, 0.1))]), Some(3)),
            (Some(vec![any_of(vec![between(0, -1.0, -0.6), value(-60, 1)])]), Some(4)),
            (Some(vec![not(any_of(vec![between(1, -1.0, 0.3), between(0, -0.05, 1.0)]))]), Some(5)),
        ]
    };
    // Without more; with a record that holds everywhere (no condition set) at the end; and with
    // one before the last two that holds from wdth 0.45 and substitutes nothing.
    let mut everywhere = records();
    everywhere.push((None, Some(6)));
    let mut nothing = records();
    nothing.insert(3, (Some(vec![between(1, 0.45, 1.0)]), None));
    let range = |min: f64, default: f64, max: f64| AxisLimit::Range { min, default: Some(default), max };
    let limits: [Vec<(Tag, AxisLimit)>; 12] = [
        vec![(WGHT, AxisLimit::Pin(100.0))],
        vec![(WGHT, AxisLimit::Pin(350.0))],
        vec![(WGHT, AxisLimit::Pin(400.0))],
        vec![(WGHT, AxisLimit::Pin(475.0))],
        vec![(WGHT, AxisLimit::Pin(800.0))],
        vec![(WDTH, AxisLimit::Pin(100.0))],
        vec![(WDTH, AxisLimit::Pin(120.0))],
        vec![(WGHT, range(300.0, 400.0, 700.0))],
        vec![(WGHT, range(500.0, 800.0, 900.0))],
        vec![(WGHT, range(300.0, 600.0, 900.0))],
        vec![(WDTH, range(75.0, 112.5, 115.0))],
        vec![(WGHT, range(100.0, 160.0, 750.0)), (WDTH, range(100.0, 100.0, 125.0))],
    ];
    let weights = [100.0, 160.0, 300.0, 350.0, 400.0, 475.0, 500.0, 560.0, 650.0, 700.0, 750.0, 800.0, 900.0];
    let widths = [75.0, 90.0, 100.0, 107.0, 110.0, 112.5, 115.0, 120.0, 125.0];
    let mut wrong = Vec::new();
    for list in [records(), everywhere, nothing] {
        let font = font_with_records(list);
        let mut seen: HashSet<Vec<u16>> = HashSet::new();
        for limit in &limits {
            let partial = instantiate(&font, &options(limit.clone())).unwrap();
            let axes = axes_of(&partial);
            let inside = |tag: Tag, v: f64| match (axes.iter().find(|a| a.0 == tag), limit.iter().find(|(t, _)| *t == tag)) {
                (Some(a), _) => a.1 <= v && v <= a.3,
                (None, Some((_, AxisLimit::Pin(pin)))) => *pin == v,
                _ => false,
            };
            for w in weights.iter().copied().filter(|w| inside(WGHT, *w)) {
                for d in widths.iter().copied().filter(|d| inside(WDTH, *d)) {
                    let whole = [(WGHT, w), (WDTH, d)];
                    let left: Vec<(Tag, f64)> = whole.iter().copied().filter(|(t, _)| axes.iter().any(|a| a.0 == *t)).collect();
                    let want = lookups_and_records(&full::full_instance(&font, &whole).unwrap()).0;
                    let got = lookups_and_records(&full::full_instance(&partial, &left).unwrap()).0;
                    if got != want {
                        wrong.push(format!("{limit:?} at wght {w}, wdth {d}: {got:?}, expected {want:?}"));
                    }
                    seen.insert(want);
                }
            }
        }
        assert_eq!(seen.len(), 6, "the locations reach only {seen:?}");
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn records_no_layout_engine_can_match_are_passed_over() {
    // A condition of format 9, one on axis 7, one joined with that; then one that always holds.
    let marked = Condition::format_1_axis_range(0, F2Dot14::from_bits(0x0123), F2Dot14::from_bits(0x0456));
    let mut font = font_with_records(vec![
        (Some(vec![marked]), Some(1)),
        (Some(vec![between(7, -1.0, 1.0)]), Some(2)),
        (Some(vec![Condition::format_5_negate(between(7, 0.5, 1.0))]), Some(3)),
        (Some(vec![between(0, -1.0, 1.0)]), Some(4)),
    ]);
    let mut gsub = font.get(*b"GSUB").unwrap().to_vec();
    let at = gsub.windows(8).position(|w| w == [0, 1, 0, 0, 0x01, 0x23, 0x04, 0x56]).unwrap();
    gsub[at + 1] = 9;
    font.insert(*b"GSUB", gsub);
    // wght 415 lies inside the range the unknown condition held before its format changed.
    let static_ = instantiate(&font, &options(vec![(WGHT, AxisLimit::Pin(415.0)), (WDTH, AxisLimit::Drop)])).unwrap();
    assert_eq!(lookups_and_records(&static_), (vec![4], 0));
    let partial = instantiate(&font, &options(vec![(WDTH, AxisLimit::Drop)])).unwrap();
    assert_eq!(lookups_and_records(&partial), (vec![4], 0), "the last record always holds, so the features alone say so");
}

/// `InstantiateFeatureVariationsTest.test_partial_instance` of fontTools' instancer tests (MIT,
/// Copyright (c) 2019 Google LLC and the fontTools authors), its `cntr` axis called wdth here.
/// Lookup 1 is both substitutions, 2 the one of low weights, 3 of wide, 4 of heavy fonts.
#[test]
fn axis_range_records_match_the_reference_tests() {
    use write_fonts::tables::layout as wl;
    type Kept = (Vec<(u16, f64, f64)>, u16);
    let font = variable_font(false);
    let feature = |lookup: u16| wl::Feature::new(None, vec![lookup]);
    let wght = |v: f64| if v < 0.0 { 400.0 + 300.0 * v } else { 400.0 + 500.0 * v };
    let wdth = |v: f64| 100.0 + 25.0 * v;
    let range = |min: f64, default: f64, max: f64| AxisLimit::Range { min: wdth(min), default: Some(wdth(default)), max: wdth(max) };
    // The limit, the lookup applied at the default, and the records left. Where a record always
    // holds once an axis is pinned (wght 1, cntr 1), the reference drops it and lets its catch-all
    // record take the substitution back away from the default; ours ends the list with it.
    let cases: [((Tag, AxisLimit), u16, Vec<Kept>); 8] = [
        ((WGHT, AxisLimit::Pin(wght(0.0))), 0, vec![(vec![(0, 0.75, 1.0)], 3)]),
        ((WGHT, AxisLimit::Pin(wght(-1.0))), 2, vec![(vec![(0, 0.0, 0.25)], 2), (vec![(0, 0.75, 1.0)], 3), (vec![], 0)]),
        ((WGHT, AxisLimit::Pin(wght(1.0))), 4, vec![(vec![(0, 0.75, 1.0)], 1), (vec![], 4)]),
        ((WDTH, AxisLimit::Pin(wdth(0.0))), 0, vec![(vec![(0, -1.0, -0.45654)], 2), (vec![(0, 0.20886, 1.0)], 4)]),
        ((WDTH, AxisLimit::Pin(wdth(1.0))), 3, vec![(vec![(0, 0.20886, 1.0)], 1), (vec![], 3)]),
        (
            (WDTH, range(-0.5, 0.0, 1.0)),
            0,
            vec![
                (vec![(0, 0.20886, 1.0), (1, 0.75, 1.0)], 1),
                (vec![(0, -1.0, -0.45654), (1, 0.0, 0.25)], 2),
                (vec![(1, 0.75, 1.0)], 3),
                (vec![(0, 0.20886, 1.0)], 4),
            ],
        ),
        ((WDTH, range(0.8, 0.9, 1.0)), 3, vec![(vec![(0, 0.20886, 1.0)], 1), (vec![], 3)]),
        (
            (WDTH, range(0.7, 0.9, 1.0)),
            3,
            vec![(vec![(0, 0.20886, 1.0), (1, -0.75, 1.0)], 1), (vec![(1, -0.75, 1.0)], 3), (vec![(0, 0.20886, 1.0)], 4), (vec![], 0)],
        ),
    ];
    for (limit, applied, want) in cases {
        let record = |conditions: Vec<Condition>, lookup: u16| {
            let subst = FeatureTableSubstitution::new(vec![wl::FeatureTableSubstitutionRecord::new(0, feature(lookup))]);
            FeatureVariationRecord::new(Some(ConditionSet::new(conditions)), Some(subst))
        };
        let records = vec![
            record(vec![between(0, 0.20886, 1.0), between(1, 0.75, 1.0)], 1),
            record(vec![between(0, -1.0, -0.45654), between(1, 0.0, 0.25)], 2),
            record(vec![between(1, 0.75, 1.0)], 3),
            record(vec![between(0, 0.20886, 1.0)], 4),
        ];
        let limits = resolve_limits(&font, &[limit]).unwrap();
        let mut features = OffsetMarker::new(FeatureList::new(vec![wl::FeatureRecord::new(WTag::new(b"rvrn"), feature(0))]));
        let mut variations = NullableOffsetMarker::new(Some(FeatureVariations::new(records)));
        partial_feature_variations(&mut features, &mut variations, &limits, None).unwrap();
        assert_eq!(features.feature_records[0].feature.lookup_list_indices, vec![applied], "{limit:?}");
        let got: Vec<Kept> = variations
            .as_ref()
            .unwrap()
            .feature_variation_records
            .iter()
            .map(|r| {
                let conditions: Vec<Condition> =
                    r.condition_set.as_ref().map(|s| s.conditions.iter().map(|c| (**c).clone()).collect()).unwrap_or_else(Vec::new);
                let ranges = conditions
                    .iter()
                    .map(|c| match c {
                        Condition::Format1AxisRange(c) => (c.axis_index, f2_value(c.filter_range_min_value), f2_value(c.filter_range_max_value)),
                        other => panic!("{other:?}"),
                    })
                    .collect();
                (ranges, r.feature_table_substitution.as_ref().unwrap().substitutions[0].alternate_feature.lookup_list_indices[0])
            })
            .collect();
        // Two units of F2Dot14: the ranges given in user values are quantised first.
        let near = |a: f64, b: f64| (a - b).abs() <= 2.0 / 16384.0;
        let same = got.len() == want.len()
            && got.iter().zip(&want).all(|((g, gl), (w, wl))| {
                gl == wl && g.len() == w.len() && g.iter().zip(w).all(|(a, b)| a.0 == b.0 && near(a.1, b.1) && near(a.2, b.2))
            });
        assert!(same, "{limit:?}: {got:?}, expected {want:?}");
    }
}
