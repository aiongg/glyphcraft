//! `COLR`, `CPAL` and `VARC` in a merge of the two weight fonts of [`super::var_tests`].
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_compile::var::VarFlavour;
use read_fonts::tables::colr::{Colr as RColr, Paint};
use read_fonts::types::{F2Dot14, GlyphId};
use read_fonts::{FontData, FontRead};
use write_fonts::tables::variations::ivs_builder::VariationStoreBuilder;
use write_fonts::tables::variations::{RegionAxisCoordinates, VariationRegion};

use super::var_tests::{at, one_in, two_in};
use super::*;
use crate::instance::varied_values;
use crate::reorder::glyph_names;
use crate::subset::varc::tests::{Described, NO, axis_condition, comp, component, condition_list, describe, index2, packed, table};

fn gid(font: &SfntFont, name: &str) -> u16 {
    glyph_names(font).unwrap().iter().position(|n| n == name).unwrap() as u16
}

fn be16(t: &mut Vec<u8>, v: u16) {
    t.extend_from_slice(&v.to_be_bytes());
}

fn be32(t: &mut Vec<u8>, v: u32) {
    t.extend_from_slice(&v.to_be_bytes());
}

/// An item variation store on the one weight axis: delta set `i` of `deltas` varies by
/// `deltas[i]` at the heaviest weight (0 for no deltas).
fn store(deltas: &[i32]) -> Vec<u8> {
    let up = VariationRegion::new(vec![RegionAxisCoordinates::new(F2Dot14::from_f32(0.0), F2Dot14::from_f32(1.0), F2Dot14::from_f32(1.0))]);
    let mut builder = VariationStoreBuilder::new_with_implicit_indices(1);
    for d in deltas {
        if *d == 0 {
            builder.add_deltas::<i32>(Vec::new());
        } else {
            builder.add_deltas(vec![(up.clone(), *d)]);
        }
    }
    write_fonts::dump_table(&builder.build().0).unwrap()
}

/// `CPAL` version 0 with `palettes` (each a list of BGRA colors).
fn cpal(palettes: &[&[[u8; 4]]]) -> Vec<u8> {
    let entries = palettes[0].len();
    let mut t = Vec::new();
    for v in [0, entries, palettes.len(), entries * palettes.len()] {
        be16(&mut t, v as u16);
    }
    be32(&mut t, (12 + 2 * palettes.len()) as u32);
    for i in 0..palettes.len() {
        be16(&mut t, (i * entries) as u16);
    }
    palettes.iter().flat_map(|p| p.iter()).for_each(|c| t.extend_from_slice(c));
    t
}

const RED: [u8; 4] = [0, 0, 255, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [255, 0, 0, 255];
const YELLOW: [u8; 4] = [0, 255, 255, 255];

/// Font one: `o` a version 0 glyph (layer `a` in palette entry 1); `a` a variable solid of
/// entry 1 whose alpha (0.5) gains 0.25 at Black, in a variable clip box whose xMax (500) gains
/// 50. No variation index map. Palette: red, green.
fn colr_one() -> SfntFont {
    let mut font = one_in(VarFlavour::TrueType);
    let (a, o) = (gid(&font, "a"), gid(&font, "o"));
    let mut t = Vec::new();
    be16(&mut t, 1);
    be16(&mut t, 1);
    for v in [34u32, 40] {
        be32(&mut t, v);
    }
    be16(&mut t, 1);
    for v in [44u32, 0, 63, 0, 88] {
        be32(&mut t, v);
    }
    // 34: o's record, 40: its layer.
    for v in [o, 0, 1, a, 1] {
        be16(&mut t, v);
    }
    // 44: the base glyph list; a's paint at +10.
    be32(&mut t, 1);
    be16(&mut t, a);
    be32(&mut t, 10);
    // 54: a variable solid, entry 1, alpha 0.5, variation index 0.
    t.push(3);
    be16(&mut t, 1);
    be16(&mut t, 0x2000);
    be32(&mut t, 0);
    // 63: the clip list, a's box at +12.
    t.push(1);
    be32(&mut t, 1);
    be16(&mut t, a);
    be16(&mut t, a);
    t.extend_from_slice(&[0, 0, 12]);
    // 75: a variable clip box, variation indices 1 to 4.
    t.push(2);
    for v in [0u16, 0, 500, 700] {
        be16(&mut t, v);
    }
    be32(&mut t, 1);
    assert_eq!(t.len(), 88);
    t.extend(store(&[4096, 0, 0, 50, 0]));
    font.insert(*b"COLR", t);
    font.insert(*b"CPAL", cpal(&[&[RED, GREEN]]));
    font
}

/// Font two: `c` a version 0 glyph (layer `b` in entry 0); `b` draws `c` with a variable linear
/// gradient whose x1 (500) gains 100 at Black and whose first stop's alpha (1.0) loses 0.5,
/// through a variation index map. Palettes: blue, and yellow.
fn colr_two() -> SfntFont {
    let mut font = two_in(VarFlavour::TrueType);
    let (b, c) = (gid(&font, "b"), gid(&font, "c"));
    let mut t = Vec::new();
    be16(&mut t, 1);
    be16(&mut t, 1);
    for v in [34u32, 40] {
        be32(&mut t, v);
    }
    be16(&mut t, 1);
    for v in [44u32, 0, 0, 103, 115] {
        be32(&mut t, v);
    }
    for v in [c, 0, 1, b, 0] {
        be16(&mut t, v);
    }
    be32(&mut t, 1);
    be16(&mut t, b);
    be32(&mut t, 10);
    // 54: draw c with the gradient at +6.
    t.extend_from_slice(&[10, 0, 0, 6]);
    be16(&mut t, c);
    // 60: the gradient, its color line at +20, map entries 0 to 5.
    t.extend_from_slice(&[5, 0, 0, 20]);
    for v in [0u16, 0, 500, 0, 0, 500] {
        be16(&mut t, v);
    }
    be32(&mut t, 0);
    // 80: two stops of entry 0; the first's offset and alpha are map entries 6 and 7.
    t.push(0);
    be16(&mut t, 2);
    for (offset, var) in [(0u16, 6u32), (0x4000, NO)] {
        be16(&mut t, offset);
        be16(&mut t, 0);
        be16(&mut t, 0x4000);
        be32(&mut t, var);
    }
    // 103: the map, one-byte entries with four inner bits: x1 → delta set 1, alpha → 2.
    t.extend_from_slice(&[0, 0x03]);
    be16(&mut t, 8);
    t.extend_from_slice(&[0, 0, 1, 0, 0, 0, 0, 2]);
    assert_eq!(t.len(), 115);
    t.extend(store(&[0, 100, -8192]));
    font.insert(*b"COLR", t);
    font.insert(*b"CPAL", cpal(&[&[BLUE], &[YELLOW]]));
    font
}

/// The palette index of the first stop of the gradient glyph `g` draws.
fn stop_palette(font: &SfntFont, g: u16) -> u16 {
    let colr = RColr::read(FontData::new(font.get(*b"COLR").unwrap())).unwrap();
    let (paint, _) = colr.v1_base_glyph(GlyphId::new(u32::from(g))).expect("a version 1 glyph");
    let Paint::Glyph(glyph) = paint else { panic!("not a glyph paint") };
    let Paint::VarLinearGradient(gradient) = glyph.paint().unwrap() else { panic!("not a variable gradient") };
    gradient.color_line().unwrap().color_stops()[0].palette_index()
}

/// The version 0 records: base glyph → (layer glyph, palette index).
fn v0_records(font: &SfntFont) -> Vec<(u16, Vec<(u16, u16)>)> {
    let colr = RColr::read(FontData::new(font.get(*b"COLR").unwrap())).unwrap();
    let layers = colr.layer_records().unwrap().unwrap();
    colr.base_glyph_records()
        .unwrap()
        .unwrap()
        .iter()
        .map(|r| {
            let first = usize::from(r.first_layer_index());
            let list = layers[first..first + usize::from(r.num_layers())].iter().map(|l| (l.glyph_id().to_u16(), l.palette_index())).collect();
            (r.glyph_id().to_u16(), list)
        })
        .collect()
}

#[test]
fn variable_colr_merges_with_joined_palettes_and_stores() {
    let (one, two) = (colr_one(), colr_two());
    let report = merge_with_report(&[one.clone(), two.clone()], &MergeOptions::default()).unwrap();
    let merged = report.font;
    assert!(report.warnings.iter().all(|w| !w.contains("COLR") && !w.contains("CPAL")), "{:?}", report.warnings);
    assert_eq!(merged.get(*b"CPAL").unwrap(), cpal(&[&[RED, GREEN, BLUE], &[RED, GREEN, YELLOW]]).as_slice());
    let g = |name: &str| gid(&merged, name);
    assert_eq!(v0_records(&merged), vec![(g("o"), vec![(g("a"), 1)]), (g("c"), vec![(g("b"), 2)])]);
    assert_eq!(stop_palette(&merged, g("b")), 2, "font two's entry 0 follows font one's two entries");

    for wght in [100.0, 500.0, 900.0] {
        let instanced = at(&merged, wght);
        let separately = merge(&[at(&one, wght), at(&two, wght)], &MergeOptions::default()).unwrap();
        assert_eq!(
            varied_values(instanced.get(*b"COLR").unwrap()),
            varied_values(separately.get(*b"COLR").unwrap()),
            "varied COLR values at wght {wght}"
        );
    }
    // Each font's deltas reach its own fields: alpha 0.75, xMax 550, x1 600, stop alpha 0.5.
    let black: Vec<Vec<i64>> = varied_values(at(&merged, 900.0).get(*b"COLR").unwrap()).into_iter().map(|(v, _)| v).collect();
    for want in [vec![0x3000], vec![0, 0, 550, 700], vec![0, 0, 600, 0, 0, 500], vec![0, 0x2000]] {
        assert!(black.contains(&want), "{want:?} in {black:?}");
    }
}

/// A `CPAL` that counts entries but has no palette: the entries still take their place, so the
/// next font's colors stay where its color glyphs look for them.
#[test]
fn palette_entries_without_a_palette_are_filled() {
    let mut one = colr_two();
    let mut empty = Vec::new();
    for v in [0u16, 2, 0, 0] {
        be16(&mut empty, v);
    }
    be32(&mut empty, 12);
    one.remove(*b"COLR");
    one.insert(*b"CPAL", empty);
    let mut two = colr_one();
    two.remove(*b"COLR");
    two.insert(*b"CPAL", cpal(&[&[BLUE]]));
    let merged = merge(&[one, two], &MergeOptions::default()).unwrap();
    assert_eq!(merged.get(*b"CPAL").unwrap(), cpal(&[&[[0; 4], [0; 4], BLUE]]).as_slice());
}

#[test]
fn colr_of_a_static_result_keeps_the_default_values() {
    let options = MergeOptions { drop_tables: vec![*b"fvar"], ..MergeOptions::default() };
    let merged = merge(&[colr_one(), colr_two()], &options).unwrap();
    let colr = merged.get(*b"COLR").unwrap();
    assert_eq!(&colr[26..34], &[0; 8], "no variation index map and no store");
    let values = varied_values(colr);
    assert!(values.iter().all(|(_, base)| *base == NO), "{values:?}");
    assert!(values.iter().any(|(v, _)| *v == vec![0x2000]), "{values:?}");
}

/// A multi-item variation store on the one weight axis: `regions` as (start, peak, end) and
/// delta set lists of (region indices, delta sets).
fn multi_store(regions: &[(i16, i16, i16)], lists: &[(&[u16], &[&[i16]])]) -> Vec<u8> {
    let region_bytes: Vec<Vec<u8>> = regions
        .iter()
        .map(|(s, p, e)| {
            let mut r = Vec::new();
            be16(&mut r, 1);
            be32(&mut r, 6);
            for v in [0, *s as u16, *p as u16, *e as u16] {
                be16(&mut r, v);
            }
            r
        })
        .collect();
    let mut list = (regions.len() as u32).to_be_bytes().to_vec();
    let mut at = 4 + 4 * regions.len();
    for r in &region_bytes {
        be32(&mut list, at as u32);
        at += r.len();
    }
    region_bytes.iter().for_each(|r| list.extend(r));
    let datas: Vec<Vec<u8>> = lists
        .iter()
        .map(|(regions, sets)| {
            let mut out = vec![1];
            be16(&mut out, regions.len() as u16);
            regions.iter().for_each(|r| be16(&mut out, *r));
            let at = out.len() as u32 + 4;
            be32(&mut out, at);
            out.extend(index2(&sets.iter().map(|s| packed(s)).collect::<Vec<_>>()));
            out
        })
        .collect();
    let head = 8 + 4 * datas.len();
    let mut out = vec![0, 1];
    be32(&mut out, head as u32);
    be16(&mut out, datas.len() as u16);
    let mut at = head + list.len();
    for d in &datas {
        be32(&mut out, at as u32);
        at += d.len();
    }
    out.extend(list);
    datas.iter().for_each(|d| out.extend(d));
    out
}

/// Font one: `a` is `o` at wght 0.5 when wght is 0.5 to 1, its axis value varying by delta
/// set (0, 0). Font two: `b` is `c` at wght 1 when wght is 0 to 1, its axis value and
/// transform varying by delta sets (0, 0) and (0, 1) of a store with a region font one lacks.
fn varc_fonts() -> (SfntFont, SfntFont) {
    let mut one = one_in(VarFlavour::TrueType);
    let (a, o) = (gid(&one, "a"), gid(&one, "o"));
    let record = component(o, Some(0), Some((0, &[8192])), Some(0), None, Some((10, 20)));
    one.insert(
        *b"VARC",
        table(
            &[a],
            Some(multi_store(&[(0, 16384, 16384)], &[(&[0], &[&[100]])])),
            Some(condition_list(&[axis_condition(0, 8192, 16384)])),
            Some(index2(&[packed(&[0])])),
            index2(&[record]),
        ),
    );
    let mut two = two_in(VarFlavour::TrueType);
    let (b, c) = (gid(&two, "b"), gid(&two, "c"));
    let record = component(c, Some(0), Some((0, &[16384])), Some(0), Some(1), None);
    two.insert(
        *b"VARC",
        table(
            &[b],
            Some(multi_store(&[(0, 8192, 16384), (0, 16384, 16384)], &[(&[0, 1], &[&[5, 6], &[7, 8]])])),
            Some(condition_list(&[axis_condition(0, 0, 16384)])),
            Some(index2(&[packed(&[0])])),
            index2(&[record]),
        ),
    );
    (one, two)
}

#[test]
fn varc_merges_with_joined_lists_and_stores() {
    let (one, two) = varc_fonts();
    let report = merge_with_report(&[one, two], &MergeOptions::default()).unwrap();
    assert!(report.warnings.iter().all(|w| !w.contains("VARC")), "{:?}", report.warnings);
    let merged = report.font;
    let g = |name: &str| gid(&merged, name);
    assert_eq!(
        describe(&merged).unwrap(),
        Described {
            coverage: vec![g("a"), g("b")],
            records: vec![
                vec![comp(u32::from(g("o")), Some(0), Some(0), &[8192], 0x0, NO, (10.0, 20.0))],
                vec![comp(u32::from(g("c")), Some(1), Some(1), &[16384], 0x1_0000, 0x1_0001, (0.0, 0.0))],
            ],
            axis_indices: vec![vec![0], vec![0]],
            conditions: vec!["axis 0 0.5 1".into(), "axis 0 0 1".into()],
            // Font two's region at wght 1 is font one's region 0; its region at 0.5 is new.
            store: vec![(vec![0], vec![vec![100]]), (vec![1, 0], vec![vec![5, 6], vec![7, 8]])],
            regions: vec![vec![0], vec![0]],
        }
    );
}

#[test]
fn varc_of_a_static_result_is_left_out_with_a_warning() {
    let (one, two) = varc_fonts();
    let options = MergeOptions { drop_tables: vec![*b"fvar"], ..MergeOptions::default() };
    let report = merge_with_report(&[one, two], &options).unwrap();
    assert!(report.font.get(*b"VARC").is_none());
    assert!(report.warnings.iter().any(|w| w.contains("'VARC' (font 1) is left out")), "{:?}", report.warnings);
}
