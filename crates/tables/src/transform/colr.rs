//! Scaling `COLR` version 1 to new units per em. Every paint value in font units (gradient
//! points and radii, translations, centres) and every clip box is scaled where it lies, so the
//! paint graph keeps its shape. fontTools' `scaleUpem` reaches the same drawing by wrapping: a
//! scale around each base glyph and its inverse around each glyph inside.
//!
//! A table with a variation store is left as it is ([`scale_colr`] answers `false`): its deltas for
//! font units would need scaling apart from those for angles, scales and alphas, which may share
//! them. Version 0 holds no font units.

use std::collections::HashSet;

use super::fixed::{scale_i16, scale_u16, u16_at};
use super::layout::Scaler;
use crate::{Result, TablesError};

/// Where the parts of a paint in font units lie, and the paints below it.
struct Paint {
    /// Signed 16-bit fields.
    fields: &'static [usize],
    /// Unsigned 16-bit fields.
    radii: &'static [usize],
    /// 24-bit offsets to paints.
    paints: &'static [usize],
}

/// The layout of each paint format without variations; `None` for an unknown one. The formats a
/// variable font adds carry the same fields before their variation index.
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

/// Scales the table; `false`, with the table unchanged, when it varies.
pub(super) fn scale_colr(t: &mut Vec<u8>, s: Scaler) -> Result<bool> {
    if u16_at(t, 0).ok_or_else(cut)? == 0 {
        return Ok(true);
    }
    if u32_at(t, 30)? != 0 {
        return Ok(false);
    }
    let what = "a COLR paint coordinate";
    let mut stack: Vec<usize> = Vec::new();
    // The records of the base glyph list are a glyph id and an offset, those of the layer list an
    // offset.
    for (header, size, skip) in [(14, 6, 2), (18, 4, 0)] {
        let list = offset_at(t, header)?;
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
    while let Some(at) = stack.pop() {
        if !paints.insert(at) {
            continue;
        }
        let format = *t.get(at).ok_or_else(cut)?;
        let layout = paint(format).ok_or_else(|| TablesError::Unsupported(format!("a COLR paint of format {format}")))?;
        for field in layout.fields {
            scale_i16(t, at + field, s, what)?;
        }
        for field in layout.radii {
            scale_u16(t, at + field, s, "a COLR gradient radius")?;
        }
        if matches!(format, 12 | 13) {
            let matrix = at + u24_at(t, at + 4)?;
            if matrices.insert(matrix) {
                scale_fixed(t, matrix + 16, s)?;
                scale_fixed(t, matrix + 20, s)?;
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
    if clips != 0 {
        let mut boxes: HashSet<usize> = HashSet::new();
        for i in 0..u32_at(t, clips + 1)? {
            let at = clips + u24_at(t, clips + 5 + 7 * i + 4)?;
            if boxes.insert(at) {
                for field in [1, 3, 5, 7] {
                    scale_i16(t, at + field, s, "a COLR clip box")?;
                }
            }
        }
    }
    Ok(true)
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
    fn table(store: i32) -> (Vec<u8>, [usize; 5]) {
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
        be(&mut t, store, 4);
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
        let (mut t, [clip_box, translate, radial, matrix, scale]) = table(0);
        assert!(scale_colr(&mut t, Scaler { factor: 2.0 }).unwrap());
        assert_eq!(words(&t, clip_box + 1, 4), [-20, -40, 1000, 1400]);
        assert_eq!(words(&t, translate + 4, 2), [60, -80], "two glyphs share it");
        assert_eq!(words(&t, radial + 4, 6), [200, 220, 10, 240, 260, 500]);
        assert_eq!(t[matrix..matrix + 4], 65_536i32.to_be_bytes(), "the matrix keeps its scale");
        assert_eq!(t[matrix + 16..matrix + 20], 196_608i32.to_be_bytes());
        assert_eq!(t[matrix + 20..matrix + 24], (-131_072i32).to_be_bytes());
        assert_eq!(words(&t, scale + 4, 4), [8_192, 16_384, 120, 140], "a scale has no units, its centre has");
        assert_eq!(words(&t, scale + 16, 6), [2, 4, 6, 8, 10, 12]);
    }

    #[test]
    fn a_table_that_varies_is_left_alone_and_a_damaged_one_refused() {
        let (mut t, _) = table(34);
        let before = t.clone();
        assert!(!scale_colr(&mut t, Scaler { factor: 2.0 }).unwrap());
        assert_eq!(t, before);
        let (whole, _) = table(0);
        for len in 0..whole.len() {
            let _ = scale_colr(&mut whole[..len].to_vec(), Scaler { factor: 2.0 });
        }
        let (mut t, _) = table(0);
        assert!(scale_colr(&mut t, Scaler { factor: 100.0 }).is_err(), "700 × 100 does not fit");
    }
}
