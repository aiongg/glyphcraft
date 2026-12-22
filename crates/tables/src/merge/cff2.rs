//! The `CFF2` table of a merged font. fontTools' merge (4.66.1) has no rule for `CFF2`, so every
//! rule here is GlyphCraft's own, recorded as a guess in the `merge` row:
//!
//! - Every font's subroutine calls are expanded first, so no charstring depends on another
//!   font's subroutines; the result is subroutinised again at the end (left without
//!   subroutines, with a warning, when the subroutiniser cannot finish).
//! - Each font's Font DICTs are kept, with their Private DICTs, in font order; an FDSelect maps
//!   each glyph to its own font's Font DICT. `CFF2` charstrings have no widths, so nothing in
//!   them changes for another Private DICT, and hints keep their blue zones and stems.
//! - The variation stores are joined as for `HVAR`: each font's item variation data in order,
//!   equal regions shared. Each font's `vsindex` values, in its charstrings and in its Private
//!   DICTs, move up by the number of subtables before its part, so every `blend` still reaches
//!   its own deltas.
//! - The Top DICT is the first font's; `maxstack` is the largest of the fonts'.
//!
//! Static `CFF2` fonts merge the same way, without a variation store.

use glyphcraft_cff::subr::{SubrOptions, desubroutinize_table, subroutinize_table};

use super::cff::Built;
use super::plan::Plan;
use crate::limits::MAX_CFF2_STACK;
use crate::reorder::cff2::{self as cff2, Cff2, MergePart};
use crate::reorder::names::num_glyphs;
use crate::sfnt::SfntFont;
use crate::subset::var::store::{Store, Subset};
use crate::{Result, TablesError};

const TAG: [u8; 4] = *b"CFF2";
const OP_VSINDEX: u8 = 15;
const OP_BLEND: u8 = 16;

/// One font's `CFF2` table with every subroutine call expanded.
pub(super) fn expand(font: &SfntFont, index: usize) -> Result<Vec<u8>> {
    let data = font.get(TAG).ok_or_else(|| TablesError::MissingTable("CFF2".into()))?;
    desubroutinize_table(data, true).map_err(|e| TablesError::invalid(format!("the 'CFF2' table of font {} cannot be expanded: {e}", index + 1)))
}

/// The expanded `CFF2` tables of the fonts with their variation stores joined.
pub(super) struct Inputs<'a> {
    tables: Vec<Cff2<'a>>,
    /// Per font: what its `vsindex` values move up by; `None` for a font without a store.
    bases: Vec<Option<u16>>,
    /// The joined variation store; `None` when no font has one.
    store: Option<Vec<u8>>,
    /// Per font, per glyph: the charstring with its `vsindex` operands moved.
    charstrings: Vec<Vec<Vec<u8>>>,
    /// Per font, per glyph: what tells its deltas apart from another glyph's: nothing for a
    /// charstring that does not vary, else the `vsindex` it starts with in the result.
    start_vsindex: Vec<Vec<Option<usize>>>,
}

impl<'a> Inputs<'a> {
    pub fn read(fonts: &[SfntFont], expanded: &'a [Vec<u8>]) -> Result<Self> {
        let mut tables = Vec::with_capacity(fonts.len());
        let mut present: Vec<Subset> = Vec::new();
        let mut region_counts: Vec<Vec<usize>> = Vec::with_capacity(fonts.len());
        for (font, bytes) in fonts.iter().zip(expanded) {
            let table = cff2::parse(bytes, num_glyphs(font)?)?;
            match table.vstore() {
                Some(v) => {
                    let store = Store::read(TAG, v)?;
                    region_counts.push(store.region_counts());
                    present.push(store.whole()?);
                }
                None => region_counts.push(Vec::new()),
            }
            tables.push(table);
        }
        let (store, mut joined_bases) = if present.is_empty() {
            (None, Vec::new().into_iter())
        } else {
            let (joined, bases) = Subset::concat(present)?;
            (Some(joined.write()?), bases.into_iter())
        };
        let bases: Vec<Option<u16>> = tables.iter().map(|t| if t.vstore().is_some() { joined_bases.next() } else { None }).collect();
        let mut charstrings = Vec::with_capacity(tables.len());
        let mut start_vsindex = Vec::with_capacity(tables.len());
        for (i, (table, counts)) in tables.iter().zip(&region_counts).enumerate() {
            let base = bases.get(i).copied().flatten().unwrap_or(0);
            let mut font_cs = Vec::with_capacity(table.charstrings().len());
            let mut font_start = Vec::with_capacity(table.charstrings().len());
            for (gid, cs) in table.charstrings().iter().enumerate() {
                let vsindex = table.private_vsindex(table.font_dict_of(gid))?;
                let moved =
                    move_vsindex(cs, vsindex, counts, base).map_err(|e| TablesError::invalid(format!("glyph {gid} of font {}: {e}", i + 1)))?;
                font_cs.push(moved);
                // Without regions to count, only a charstring with `blend` or `vsindex` fails.
                let varies = move_vsindex(cs, 0, &[], 0).is_err();
                font_start.push(varies.then(|| vsindex.saturating_add(usize::from(base))));
            }
            charstrings.push(font_cs);
            start_vsindex.push(font_start);
        }
        Ok(Inputs { tables, bases, store, charstrings, start_vsindex })
    }

    /// Per glyph of font `font`, what the merge compares to find identical glyphs: its
    /// charstring and, when that varies, the `vsindex` it starts with. The parts of the joined
    /// store differ in every font, so varying glyphs of two fonts never compare equal.
    pub fn keys(&self, font: usize) -> Vec<Vec<u8>> {
        let (Some(cs), Some(starts)) = (self.charstrings.get(font), self.start_vsindex.get(font)) else { return Vec::new() };
        cs.iter()
            .zip(starts)
            .map(|(c, v)| {
                let mut key = v.map_or(u32::MAX, |v| v as u32).to_be_bytes().to_vec();
                key.extend_from_slice(c);
                key
            })
            .collect()
    }

    /// The merged `CFF2` table of the glyphs of `plan`.
    pub fn build(&self, plan: &Plan, warnings: &mut Vec<String>) -> Result<Built> {
        let glyphs: Vec<(usize, u16)> = plan.slots.iter().map(|s| (s.font, s.gid)).collect();
        let charstrings: Vec<Vec<u8>> = glyphs
            .iter()
            .map(|(f, g)| {
                self.charstrings
                    .get(*f)
                    .and_then(|cs| cs.get(usize::from(*g)))
                    .cloned()
                    .ok_or_else(|| TablesError::invalid("a merged glyph has no charstring"))
            })
            .collect::<Result<_>>()?;
        let parts: Vec<MergePart<'_, '_>> = self
            .tables
            .iter()
            .zip(&self.bases)
            .map(|(table, base)| MergePart { table, vsindex_base: if self.store.is_some() { *base } else { None } })
            .collect();
        let table = cff2::merge_tables(&parts, &glyphs, &charstrings, self.store.as_deref())?;
        let glyph_bounds = crate::ttx::read_cff::glyph_bounds(&table)?;
        let clamp = |v: f64| v.clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16;
        let bounds =
            glyph_bounds.iter().map(|b| b.map(|b| [clamp(b[0].floor()), clamp(b[1].floor()), clamp(b[2].ceil()), clamp(b[3].ceil())])).collect();
        let table = match subroutinize_table(&table, true, &SubrOptions::default()) {
            Ok(t) => t,
            Err(e) => {
                warnings.push(format!("the merged 'CFF2' table is left without subroutines: {e}"));
                table
            }
        };
        Ok(Built { table, bounds })
    }
}

/// A charstring number in its shortest integer form.
fn put_int(v: i32, out: &mut Vec<u8>) {
    match v {
        -107..=107 => out.push((v + 139) as u8),
        108..=1131 => out.extend_from_slice(&[(((v - 108) >> 8) + 247) as u8, ((v - 108) & 0xFF) as u8]),
        -1131..=-108 => out.extend_from_slice(&[(((-v - 108) >> 8) + 251) as u8, ((-v - 108) & 0xFF) as u8]),
        _ => {
            out.push(28);
            out.extend_from_slice(&(v.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16).to_be_bytes());
        }
    }
}

/// The expanded charstring `cs` with the operand of each `vsindex` moved up by `base`.
/// `vsindex` is the one its Private DICT gives; `regions` holds the region count of each item
/// variation data of its font's store, which a `blend` needs to count its operands (and the
/// hint mask lengths depend on the stem count).
pub(super) fn move_vsindex(cs: &[u8], vsindex: usize, regions: &[usize], base: u16) -> std::result::Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(cs.len() + 2);
    let mut depth = 0usize;
    let mut stems = 0usize;
    let mut regions_now = regions.get(vsindex).copied();
    // The output position and value of the last operand, when it is an integer.
    let mut last: Option<(usize, i32)> = None;
    let mut at = 0usize;
    let byte = |i: usize| cs.get(i).copied().ok_or_else(|| "the charstring is cut short".to_string());
    while let Some(&b0) = cs.get(at) {
        let (len, value): (usize, Option<i32>) = match b0 {
            28 => (3, Some(i32::from(i16::from_be_bytes([byte(at + 1)?, byte(at + 2)?])))),
            32..=246 => (1, Some(i32::from(b0) - 139)),
            247..=250 => (2, Some((i32::from(b0) - 247) * 256 + i32::from(byte(at + 1)?) + 108)),
            251..=254 => (2, Some(-(i32::from(b0) - 251) * 256 - i32::from(byte(at + 1)?) - 108)),
            255 => {
                byte(at + 4)?;
                (5, None)
            }
            _ => (0, None),
        };
        if len > 0 {
            if depth >= MAX_CFF2_STACK {
                return Err(format!("it holds more than {MAX_CFF2_STACK} operands"));
            }
            last = value.map(|v| (out.len(), v));
            out.extend_from_slice(cs.get(at..at + len).ok_or_else(|| "the charstring is cut short".to_string())?);
            depth += 1;
            at += len;
            continue;
        }
        at += 1;
        match b0 {
            OP_VSINDEX => {
                let (pos, v) = last.filter(|_| depth >= 1).ok_or_else(|| "vsindex has no integer operand".to_string())?;
                let old = usize::try_from(v).map_err(|_| format!("vsindex {v} is negative"))?;
                regions_now = Some(*regions.get(old).ok_or_else(|| format!("vsindex {old} names no item variation data"))?);
                let new =
                    old.checked_add(usize::from(base)).and_then(|n| i32::try_from(n).ok()).ok_or_else(|| "a vsindex is too large".to_string())?;
                out.truncate(pos);
                put_int(new, &mut out);
                out.push(OP_VSINDEX);
                depth = 0;
            }
            OP_BLEND => {
                let (_, n) = last.filter(|_| depth >= 1).ok_or_else(|| "blend has no integer count".to_string())?;
                let n = usize::try_from(n).map_err(|_| "blend has a negative count".to_string())?;
                let k = regions_now.ok_or_else(|| "blend without item variation data".to_string())?;
                let taken = n
                    .checked_mul(k + 1)
                    .and_then(|t| t.checked_add(1))
                    .filter(|t| *t <= depth)
                    .ok_or_else(|| "blend has too few operands".to_string())?;
                depth = depth - taken + n;
                out.push(b0);
            }
            // hstem, vstem, hstemhm, vstemhm.
            1 | 3 | 18 | 23 => {
                stems += depth / 2;
                depth = 0;
                out.push(b0);
            }
            // hintmask, cntrmask: operands before them are an implicit vstem.
            19 | 20 => {
                stems += depth / 2;
                depth = 0;
                out.push(b0);
                let mask = stems.div_ceil(8);
                out.extend_from_slice(cs.get(at..at + mask).ok_or_else(|| "a hint mask is cut short".to_string())?);
                at += mask;
            }
            // callsubr, callgsubr: the charstrings were expanded.
            10 | 29 => return Err("it still calls a subroutine".into()),
            12 => {
                out.push(b0);
                out.push(byte(at)?);
                at += 1;
                depth = 0;
            }
            _ => {
                out.push(b0);
                depth = 0;
            }
        }
        last = None;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn vsindex_operands_move_and_masks_are_skipped() {
        // 1 vsindex; 10 20 30 40 2 blend (two values, one region) hstem; hintmask 0x8F (a mask
        // byte that looks like an operand); 5 hmoveto.
        let cs = [139 + 1, 15, 139 + 10, 139 + 20, 139 + 30, 139 + 40, 139 + 2, 16, 1, 19, 0x8F, 139 + 5, 22];
        let moved = move_vsindex(&cs, 0, &[2, 1], 3).unwrap();
        assert_eq!(moved, [139 + 4, 15, 139 + 10, 139 + 20, 139 + 30, 139 + 40, 139 + 2, 16, 1, 19, 0x8F, 139 + 5, 22]);
        // Nothing to move without a vsindex operator.
        let plain = [139 + 5, 22];
        assert_eq!(move_vsindex(&plain, 0, &[1], 7).unwrap(), plain);
        // A vsindex the store lacks, and a blend short of operands, are refused.
        assert!(move_vsindex(&[139 + 5, 15], 0, &[1], 0).is_err());
        assert!(move_vsindex(&[139 + 1, 139 + 1, 16], 0, &[1], 0).is_err());
    }
}
