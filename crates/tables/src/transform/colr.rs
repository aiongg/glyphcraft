//! Scaling `COLR` version 1 to new units per em. Every paint value in font units (gradient
//! points and radii, translations, centres) and every clip box is scaled where it lies, so the
//! paint graph keeps its shape. fontTools' `scaleUpem` reaches the same drawing by wrapping: a
//! scale around each base glyph and its inverse around each glyph inside.
//!
//! In a table with a variation store, values in font units may share their deltas with angles,
//! scales and alphas, which stay. So the store gets a scaled copy of each delta set that a value
//! in font units uses, and every `varIndexBase` a run of entries in a new variation index map that
//! names the scaled or the kept delta set of each value ([`scale_deltas`]). Version 0 holds no font
//! units.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use super::fixed::{scale_i16, scale_u16, u16_at};
use super::layout::Scaler;
use crate::reorder::be::{Data, to_u32};
use crate::subset::var::store::{MAX_STORE_DELTAS, NO_VARIATION, Store, read_whole_index_map, write_glyph_map};
use crate::{Result, TablesError};

const COLR: crate::sfnt::Tag = *b"COLR";

/// Where the parts of a paint in font units lie, and the paints below it.
struct Paint {
    /// Signed 16-bit fields.
    fields: &'static [usize],
    /// Unsigned 16-bit fields.
    radii: &'static [usize],
    /// 24-bit offsets to paints.
    paints: &'static [usize],
}

/// A `varIndexBase` field: its place in the table and, for each value it gives deltas in order,
/// whether the value is in font units.
type Site = (usize, &'static [bool]);

/// Where a variable paint keeps its `varIndexBase`, and which of its values are in font units. A
/// variable transform keeps it in its matrix, a gradient's color line in each color stop.
fn paint_site(format: u8) -> Option<Site> {
    let site = |at: usize, units: &'static [bool]| Some((at, units));
    match format {
        3 => site(5, &[false]),
        5 | 7 => site(16, &[true; 6]),
        9 => site(12, &[true, true, false, false]),
        15 => site(8, &[true, true]),
        17 | 29 => site(8, &[false, false]),
        19 | 31 => site(12, &[false, false, true, true]),
        21 | 25 => site(6, &[false]),
        23 | 27 => site(10, &[false, true, true]),
        _ => None,
    }
}

/// The matrix of a variable transform: four factors, then the translation.
const MATRIX_SITE: Site = (24, &[false, false, false, false, true, true]);
/// A variable color stop: its offset and alpha.
const STOP_SITE: Site = (6, &[false, false]);
/// A variable clip box.
const CLIP_SITE: Site = (9, &[true; 4]);

/// The layout of each paint format; `None` for an unknown one. The formats a variable font adds
/// carry the same fields before their variation index.
fn paint(format: u8) -> Option<Paint> {
    let p = |fields, radii, paints| Some(Paint { fields, radii, paints });
    match format {
        // Layers, solid colours, another glyph's paint, sweep gradients.
        1..=3 | 11 => p(&[], &[], &[]),
        4 | 5 => p(&[4, 6, 8, 10, 12, 14], &[], &[]),
        6 | 7 => p(&[4, 6, 10, 12], &[8, 14], &[]),
        8 | 9 => p(&[4, 6], &[], &[]),
        // A glyph, a transform (its table is scaled apart), scales, rotations and skews.
        10 | 12 | 13 | 16 | 17 | 20 | 21 | 24 | 25 | 28 | 29 => p(&[], &[], &[1]),
        14 | 15 => p(&[4, 6], &[], &[1]),
        // The same around a centre.
        18 | 19 | 30 | 31 => p(&[8, 10], &[], &[1]),
        22 | 23 | 26 | 27 => p(&[6, 8], &[], &[1]),
        32 => p(&[], &[], &[1, 5]),
        _ => None,
    }
}

fn cut() -> TablesError {
    TablesError::invalid("the COLR table is cut short")
}

fn u32_at(t: &[u8], at: usize) -> Result<usize> {
    let hi = u16_at(t, at).ok_or_else(cut)?;
    let lo = u16_at(t, at + 2).ok_or_else(cut)?;
    Ok((usize::from(hi) << 16) | usize::from(lo))
}

/// The 32-bit offset at `at`, which must lie within the table.
fn offset_at(t: &[u8], at: usize) -> Result<usize> {
    u32_at(t, at).and_then(|v| if v <= t.len() { Ok(v) } else { Err(cut()) })
}

fn u24_at(t: &[u8], at: usize) -> Result<usize> {
    let bytes = t.get(at..at + 3).ok_or_else(cut)?;
    Ok(bytes.iter().fold(0, |v, b| (v << 8) | usize::from(*b)))
}

/// Scales the table and, when it varies, its deltas.
pub(super) fn scale_colr(t: &mut Vec<u8>, s: Scaler) -> Result<()> {
    if u16_at(t, 0).ok_or_else(cut)? == 0 {
        return Ok(());
    }
    let mut sites: Vec<Site> = Vec::new();
    // The last place a part of the table other than the index map and the store starts at.
    let mut last = offset_at(t, 4)?.max(offset_at(t, 8)?);
    let what = "a COLR paint coordinate";
    let mut stack: Vec<usize> = Vec::new();
    // The records of the base glyph list are a glyph id and an offset, those of the layer list an
    // offset.
    for (header, size, skip) in [(14, 6, 2), (18, 4, 0)] {
        let list = offset_at(t, header)?;
        last = last.max(list);
        if list == 0 {
            continue;
        }
        for i in 0..u32_at(t, list)? {
            let offset = offset_at(t, list + 4 + size * i + skip)?;
            if offset != 0 {
                stack.push(list + offset);
            }
        }
    }
    // Paints share subgraphs, and transforms their matrices: each is scaled once.
    let mut paints: HashSet<usize> = HashSet::new();
    let mut matrices: HashSet<usize> = HashSet::new();
    let mut color_lines: HashSet<usize> = HashSet::new();
    while let Some(at) = stack.pop() {
        if !paints.insert(at) {
            continue;
        }
        last = last.max(at);
        let format = *t.get(at).ok_or_else(cut)?;
        let layout = paint(format).ok_or_else(|| TablesError::Unsupported(format!("a COLR paint of format {format}")))?;
        for field in layout.fields {
            scale_i16(t, at + field, s, what)?;
        }
        for field in layout.radii {
            scale_u16(t, at + field, s, "a COLR gradient radius")?;
        }
        if let Some((field, units)) = paint_site(format) {
            sites.push((at + field, units));
        }
        if matches!(format, 4..=9) {
            let line = at + u24_at(t, at + 1)?;
            last = last.max(line);
            if format % 2 == 1 && color_lines.insert(line) {
                for stop in 0..usize::from(u16_at(t, line + 1).ok_or_else(cut)?) {
                    sites.push((line + 3 + 10 * stop + STOP_SITE.0, STOP_SITE.1));
                }
                // Color lines that overlap could list far more stops than the table holds.
                if sites.len() > t.len() {
                    return Err(TablesError::invalid("the COLR table's color lines overlap"));
                }
            }
        }
        if matches!(format, 12 | 13) {
            let matrix = at + u24_at(t, at + 4)?;
            last = last.max(matrix);
            if matrices.insert(matrix) {
                scale_fixed(t, matrix + 16, s)?;
                scale_fixed(t, matrix + 20, s)?;
                if format == 13 {
                    sites.push((matrix + MATRIX_SITE.0, MATRIX_SITE.1));
                }
            }
        }
        for field in layout.paints {
            let offset = u24_at(t, at + field)?;
            if offset != 0 {
                stack.push(at + offset);
            }
        }
    }
    let clips = offset_at(t, 22)?;
    last = last.max(clips);
    if clips != 0 {
        let mut boxes: HashSet<usize> = HashSet::new();
        for i in 0..u32_at(t, clips + 1)? {
            let at = clips + u24_at(t, clips + 5 + 7 * i + 4)?;
            if boxes.insert(at) {
                for field in [1, 3, 5, 7] {
                    scale_i16(t, at + field, s, "a COLR clip box")?;
                }
                last = last.max(at);
                if t.get(at) == Some(&2) {
                    sites.push((at + CLIP_SITE.0, CLIP_SITE.1));
                }
            }
        }
    }
    if offset_at(t, 30)? != 0 { scale_deltas(t, s, &sites, last) } else { Ok(()) }
}

/// Points the `varIndexBase` fields `sites` at a new variation index map, over a store whose
/// values in font units have scaled deltas. `last`: the last place another part of the table
/// starts at; an index map and a store after it are replaced, else the new ones follow them.
fn scale_deltas(t: &mut Vec<u8>, s: Scaler, sites: &[Site], last: usize) -> Result<()> {
    let (map_at, store_at) = (offset_at(t, 26)?, offset_at(t, 30)?);
    let mut store = Store::read(COLR, t.get(store_at..).unwrap_or_default())?.whole()?;
    let old_map = if map_at == 0 { None } else { Some(read_whole_index_map(Data::new(COLR, t), map_at)?) };
    // The delta set a variation index names: through the map, whose last entry stands for the
    // indices after it, or directly.
    let delta_set = |index: u32| match &old_map {
        Some(map) => usize::try_from(index).ok().and_then(|i| map.get(i)).or(map.last()).copied().unwrap_or(NO_VARIATION),
        None => index,
    };
    // Each run once: fields with one base and the same kinds of value share their entries.
    let mut runs: BTreeMap<(u32, &'static [bool]), usize> = BTreeMap::new();
    let mut entries: Vec<(u32, bool)> = Vec::new();
    let mut moved: Vec<(usize, usize)> = Vec::with_capacity(sites.len());
    for &(at, units) in sites {
        let base = u32::try_from(u32_at(t, at)?).unwrap_or(NO_VARIATION);
        if base == NO_VARIATION {
            continue;
        }
        let start = *runs.entry((base, units)).or_insert_with(|| {
            let start = entries.len();
            for (i, scaled) in (0u32..).zip(units.iter()) {
                entries.push((base.checked_add(i).map_or(NO_VARIATION, &delta_set), *scaled));
            }
            start
        });
        moved.push((at, start));
    }
    if entries.len() > MAX_STORE_DELTAS {
        return Err(TablesError::TooLarge { what: "the COLR variation index map", limit: MAX_STORE_DELTAS });
    }
    let wanted: BTreeSet<u32> = entries.iter().filter(|(_, scaled)| *scaled).map(|(v, _)| *v).collect();
    let scaled = store.add_scaled(&wanted, &|v| s.i32(v))?;
    let map: Vec<u32> = entries.iter().map(|(v, in_units)| if *in_units { scaled.get(v).copied().unwrap_or(NO_VARIATION) } else { *v }).collect();
    for (at, start) in moved {
        let start = to_u32(start, "the COLR variation index map")?;
        t.get_mut(at..at + 4).ok_or_else(cut)?.copy_from_slice(&start.to_be_bytes());
    }
    let tail = if map_at == 0 { store_at } else { map_at.min(store_at) };
    if tail > last {
        t.truncate(tail);
    }
    let map_offset = if map.is_empty() { 0 } else { to_u32(t.len(), "the COLR table")? };
    if !map.is_empty() {
        t.extend(write_glyph_map(&map)?);
    }
    let store_offset = to_u32(t.len(), "the COLR table")?;
    t.extend(store.write()?);
    for (at, offset) in [(26, map_offset), (30, store_offset)] {
        t.get_mut(at..at + 4).ok_or_else(cut)?.copy_from_slice(&offset.to_be_bytes());
    }
    Ok(())
}

/// Scales the 16.16 number at `at`.
fn scale_fixed(t: &mut [u8], at: usize, s: Scaler) -> Result<()> {
    let v = (f64::from(u32_at(t, at)? as u32 as i32) * s.factor).round();
    if !(f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&v) {
        return Err(TablesError::Invalid(format!("a COLR translation would be {}, outside ±32,767", v / 65_536.0)));
    }
    t.get_mut(at..at + 4).ok_or_else(cut)?.copy_from_slice(&(v as i32).to_be_bytes());
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;

    fn be(out: &mut Vec<u8>, v: i32, bytes: usize) {
        out.extend_from_slice(&v.to_be_bytes()[4 - bytes..]);
    }

    /// Two base glyphs whose paint is one shared translation of a transform of a radial gradient
    /// in a glyph, one layer (a scale around a centre of a linear gradient) and a clip box.
    fn table() -> (Vec<u8>, [usize; 5]) {
        let mut t = Vec::new();
        be(&mut t, 1, 2);
        be(&mut t, 0, 2);
        be(&mut t, 0, 4);
        be(&mut t, 0, 4);
        be(&mut t, 0, 2);
        let list = 34;
        let layers = list + 4 + 12;
        let clips = layers + 8;
        let clip_box = clips + 5 + 7;
        let translate = clip_box + 9;
        let transform = translate + 8;
        let glyph = transform + 7;
        let radial = glyph + 6;
        let matrix = radial + 16;
        let scale = matrix + 24;
        for v in [list, layers, clips] {
            be(&mut t, v, 4);
        }
        be(&mut t, 0, 4);
        be(&mut t, 0, 4);
        be(&mut t, 2, 4);
        for gid in [1, 2] {
            be(&mut t, gid, 2);
            be(&mut t, translate - list, 4);
        }
        be(&mut t, 1, 4);
        be(&mut t, scale - layers, 4);
        be(&mut t, 1, 1);
        be(&mut t, 1, 4);
        be(&mut t, 1, 2);
        be(&mut t, 2, 2);
        be(&mut t, clip_box - clips, 3);
        be(&mut t, 1, 1);
        [-10, -20, 500, 700].iter().for_each(|v| be(&mut t, *v, 2));
        be(&mut t, 14, 1);
        be(&mut t, transform - translate, 3);
        be(&mut t, 30, 2);
        be(&mut t, -40, 2);
        be(&mut t, 12, 1);
        be(&mut t, glyph - transform, 3);
        be(&mut t, matrix - transform, 3);
        be(&mut t, 10, 1);
        be(&mut t, radial - glyph, 3);
        be(&mut t, 3, 2);
        be(&mut t, 6, 1);
        be(&mut t, 0, 3);
        [100, 110, 5, 120, 130, 250].iter().for_each(|v| be(&mut t, *v, 2));
        // xx, yx, xy, yy, dx (1.5), dy
        [65_536, 0, 0, 65_536, 98_304, -65_536].iter().for_each(|v| be(&mut t, *v, 4));
        // Scales of 0.5 and 1 around a centre.
        be(&mut t, 18, 1);
        be(&mut t, 12, 3);
        [8_192, 16_384, 60, 70].iter().for_each(|v| be(&mut t, *v, 2));
        be(&mut t, 4, 1);
        be(&mut t, 0, 3);
        [1, 2, 3, 4, 5, 6].iter().for_each(|v| be(&mut t, *v, 2));
        (t, [clip_box, translate, radial, matrix, scale].map(|v| v as usize))
    }

    fn words(t: &[u8], at: usize, count: usize) -> Vec<i16> {
        (0..count).map(|i| i16::from_be_bytes([t[at + 2 * i], t[at + 2 * i + 1]])).collect()
    }

    #[test]
    fn values_in_font_units_scale_once_and_the_others_stay() {
        let (mut t, [clip_box, translate, radial, matrix, scale]) = table();
        scale_colr(&mut t, Scaler { factor: 2.0 }).unwrap();
        assert_eq!(words(&t, clip_box + 1, 4), [-20, -40, 1000, 1400]);
        assert_eq!(words(&t, translate + 4, 2), [60, -80], "two glyphs share it");
        assert_eq!(words(&t, radial + 4, 6), [200, 220, 10, 240, 260, 500]);
        assert_eq!(t[matrix..matrix + 4], 65_536i32.to_be_bytes(), "the matrix keeps its scale");
        assert_eq!(t[matrix + 16..matrix + 20], 196_608i32.to_be_bytes());
        assert_eq!(t[matrix + 20..matrix + 24], (-131_072i32).to_be_bytes());
        assert_eq!(words(&t, scale + 4, 4), [8_192, 16_384, 120, 140], "a scale has no units, its centre has");
        assert_eq!(words(&t, scale + 16, 6), [2, 4, 6, 8, 10, 12]);
    }

    /// One base glyph: a variable translation, of a variable rotation around a centre, of a
    /// glyph filled with a variable solid color, and a variable clip box. The store's two delta sets
    /// are 10 and -30 at the axis' end. With `map` the variation indices go through one that names
    /// set 1, then set 0 for every later index; without it each `varIndexBase` names a delta
    /// set and the values after it the sets after that.
    fn variable_table(map: bool) -> Vec<u8> {
        let mut t = Vec::new();
        be(&mut t, 1, 2);
        be(&mut t, 0, 2);
        be(&mut t, 0, 4);
        be(&mut t, 0, 4);
        be(&mut t, 0, 2);
        let list = 34;
        let clips = list + 4 + 6;
        let clip_box = clips + 5 + 7;
        let translate = clip_box + 13;
        let rotate = translate + 12;
        let glyph = rotate + 14;
        let solid = glyph + 6;
        let index_map = solid + 9;
        let store = index_map + 6;
        for v in [list, 0, clips, if map { index_map } else { 0 }, store] {
            be(&mut t, v, 4);
        }
        be(&mut t, 1, 4);
        be(&mut t, 1, 2);
        be(&mut t, translate - list, 4);
        be(&mut t, 1, 1);
        be(&mut t, 1, 4);
        be(&mut t, 1, 2);
        be(&mut t, 1, 2);
        be(&mut t, clip_box - clips, 3);
        be(&mut t, 2, 1);
        [0, 0, 500, 700].iter().for_each(|v| be(&mut t, *v, 2));
        be(&mut t, -1, 4);
        be(&mut t, 15, 1);
        be(&mut t, rotate - translate, 3);
        [30, 40, 0, 0].iter().for_each(|v| be(&mut t, *v, 2));
        be(&mut t, 27, 1);
        be(&mut t, glyph - rotate, 3);
        [8_192, 60, 70, 0, 0].iter().for_each(|v| be(&mut t, *v, 2));
        be(&mut t, 10, 1);
        be(&mut t, solid - glyph, 3);
        be(&mut t, 3, 2);
        be(&mut t, 3, 1);
        [0, 16_384, 0, 1].iter().for_each(|v| be(&mut t, *v, 2));
        // Format 0, one byte for each entry with one inner bit, two entries.
        [0, 0].iter().for_each(|v| be(&mut t, *v, 1));
        be(&mut t, 2, 2);
        [1, 0].iter().for_each(|v| be(&mut t, *v, 1));
        // One axis, one region (0, 1, 1), one subtable of two delta sets of one byte.
        be(&mut t, 1, 2);
        be(&mut t, 12, 4);
        be(&mut t, 1, 2);
        be(&mut t, 22, 4);
        [1, 1, 0, 16_384, 16_384].iter().for_each(|v| be(&mut t, *v, 2));
        [2, 0, 1, 0].iter().for_each(|v| be(&mut t, *v, 2));
        [10, -30].iter().for_each(|v| be(&mut t, *v, 1));
        t
    }

    /// The deltas at the axis' end of `count` values from the `varIndexBase` at `at`.
    fn deltas(t: &[u8], at: usize, count: u32) -> Vec<i32> {
        use read_fonts::tables::colr::Colr;
        use read_fonts::tables::variations::DeltaSetIndex;
        use read_fonts::types::F2Dot14;
        use read_fonts::{FontData, FontRead};
        let colr = Colr::read(FontData::new(t)).unwrap();
        let store = colr.item_variation_store().unwrap().unwrap();
        let map = colr.var_index_map().map(|m| m.unwrap());
        let base = u32::from_be_bytes([t[at], t[at + 1], t[at + 2], t[at + 3]]);
        (0..count)
            .map(|i| {
                let index = match &map {
                    Some(map) => map.get(base + i).unwrap(),
                    None => DeltaSetIndex { outer: 0, inner: (base + i) as u16 },
                };
                store.compute_delta(index, &[F2Dot14::from_f32(1.0)]).unwrap().to_i32()
            })
            .collect()
    }

    #[test]
    fn deltas_of_values_in_font_units_scale_and_shared_ones_stay_for_the_others() {
        let (translate, rotate, solid, clip_box) = (69, 81, 101, 56);
        for (map, set) in [(false, [10, -30, 0]), (true, [-30, 10, 10])] {
            let mut t = variable_table(map);
            let before = t.len();
            assert_eq!(deltas(&t, translate + 8, 2), set[..2]);
            scale_colr(&mut t, Scaler { factor: 2.0 }).unwrap();
            assert_eq!(words(&t, translate + 4, 2), [60, 80]);
            assert_eq!(words(&t, rotate + 4, 3), [8_192, 120, 140]);
            assert_eq!(deltas(&t, translate + 8, 2), [2 * set[0], 2 * set[1]]);
            assert_eq!(deltas(&t, rotate + 10, 3), [set[0], 2 * set[1], 2 * set[2]], "the angle keeps its delta");
            assert_eq!(deltas(&t, solid + 5, 1), [set[1]], "so does the alpha");
            assert_eq!(t[clip_box + 9..clip_box + 13], [0xFF; 4], "a box without deltas gets none");
            assert!(t.len() < before + 60, "the old map and store are replaced: {} bytes", t.len());
            for len in 0..t.len() {
                let _ = scale_colr(&mut t[..len].to_vec(), Scaler { factor: 2.0 });
            }
        }
    }

    #[test]
    fn a_damaged_table_and_a_value_that_does_not_fit_are_refused() {
        let (whole, _) = table();
        for len in 0..whole.len() {
            let _ = scale_colr(&mut whole[..len].to_vec(), Scaler { factor: 2.0 });
        }
        let (mut t, _) = table();
        assert!(scale_colr(&mut t, Scaler { factor: 100.0 }).is_err(), "700 × 100 does not fit");
    }
}
