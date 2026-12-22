//! Subsetting the Apple layout tables that hold one value or record per glyph: `ankr`, `bsln`,
//! `lcar`, `opbd` and `prop`. Ported from fontTools' subsetter (MIT, Copyright 2013 Google,
//! Inc.), whose `AATLookup` converters read and write the glyph lookups here too:
//!
//! - `ankr`, `lcar` and `opbd` keep the records of the kept glyphs; a table without any goes.
//! - `bsln` takes the baseline most kept glyphs use as its default and lists the others; when
//!   all agree it is written without a lookup (format 0 for 1, format 2 for 3). The glyph whose
//!   points define the baselines (formats 2 and 3) joins the subset ([`close_glyphs`]).
//! - `prop` takes the most frequent properties as its default in the same way, and goes when
//!   every kept glyph has the value 0.
//!
//! Unlike fontTools, the glyph distance a `prop` value holds from a bracket to its mirrored
//! partner follows the new glyph ids, and a bracket whose partner left the subset loses it.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::Plan;
use super::other::new_id;
use crate::reorder::be::{Data, put_u16, put_u32, to_u16, to_u32};
use crate::sfnt::{SfntFont, Tag};
use crate::ttx::misc::morph::{Budget, aat_lookup};
use crate::ttx::read_misc::morph::lookup_bytes;
use crate::{Result, TablesError};

/// The tables this module subsets.
pub(super) const AAT_TABLES: [Tag; 5] = [*b"ankr", *b"bsln", *b"lcar", *b"opbd", *b"prop"];

/// Most bytes the records of one table may hold together, a record that several glyphs share
/// counted once. The 16-bit offsets of a subset table reach 64 KiB, so only the last record can
/// lie past that.
const MAX_RECORD_BYTES: usize = 1 << 24;

/// `prop`: the glyph is replaced by its mirrored partner in right-to-left text.
const PROP_BRACKET: u16 = 0x1000;
/// `prop`: the signed distance from the glyph's id to its partner's.
const PROP_PARTNER: u16 = 0x0F00;

/// Adds the glyph whose points define the baselines of `bsln` formats 2 and 3.
pub(super) fn close_glyphs(font: &SfntFont, glyphs: &mut BTreeSet<u32>, n: usize) -> Result<()> {
    let Some(bytes) = font.get(*b"bsln") else { return Ok(()) };
    let d = Data::new(*b"bsln", bytes);
    if matches!(d.u16(4)?, 2 | 3) {
        let standard = u32::from(d.u16(8)?);
        if standard as usize >= n {
            return Err(d.bad(format!("takes its baselines from glyph {standard}, which is past the glyph count {n}")));
        }
        glyphs.insert(standard);
    }
    Ok(())
}

/// Writes the subset of the tables this module handles from `input` into `output`.
pub(super) fn apply(plan: &Plan, input: &SfntFont, output: &mut SfntFont) -> Result<()> {
    for tag in AAT_TABLES {
        let Some(bytes) = input.get(tag) else { continue };
        let d = Data::new(tag, bytes);
        let table = match &tag {
            b"ankr" => subset_ankr(plan, d)?,
            b"bsln" => Some(subset_bsln(plan, d)?),
            b"lcar" => subset_records(plan, d, |at| Ok(2 + 2 * usize::from(d.u16(at)?)))?,
            b"opbd" => subset_records(plan, d, |_| Ok(8))?,
            _ => subset_prop(plan, d)?,
        };
        if let Some(table) = table {
            output.insert(tag, table);
        }
    }
    Ok(())
}

fn unknown_format(d: Data<'_>, format: u16) -> TablesError {
    d.bad(format!("has the unknown format {format}"))
}

// ── Lookups and records ──

/// The values the lookup at `at` gives the kept glyphs, by input glyph id; where segments
/// overlap, the later one wins.
fn read_lookup(plan: &Plan, d: Data<'_>, at: usize) -> Result<BTreeMap<u32, u16>> {
    let entries = aat_lookup(d.bytes, at, plan.num_glyphs, &mut Budget::default())
        .map_err(|e| d.bad(format!("has a glyph lookup that cannot be read: {e}")))?;
    Ok(entries.into_iter().filter(|(g, _)| plan.glyphs.contains(g)).collect())
}

/// The records a lookup points at, each stored once.
struct Records {
    data: Vec<u8>,
    /// Offset in the input → position in `data`.
    placed: HashMap<u16, usize>,
}

impl Records {
    /// The records `offsets` give, counted from `base`; `len` tells the length of the one at a
    /// position. Equal records share a position.
    fn read<'a>(d: Data<'a>, base: usize, offsets: impl Iterator<Item = u16>, len: impl Fn(usize) -> Result<usize>) -> Result<Self> {
        let mut out = Records { data: Vec::new(), placed: HashMap::new() };
        let mut by_bytes: HashMap<&'a [u8], usize> = HashMap::new();
        let mut left = MAX_RECORD_BYTES;
        for offset in offsets {
            if out.placed.contains_key(&offset) {
                continue;
            }
            let at = base.saturating_add(usize::from(offset));
            let n = len(at)?;
            left =
                left.checked_sub(n).ok_or(TablesError::TooLarge { what: "the glyph records of an Apple layout table", limit: MAX_RECORD_BYTES })?;
            let bytes = d.slice(at, n)?;
            let position = match by_bytes.get(bytes) {
                Some(p) => *p,
                None => {
                    let p = out.data.len();
                    to_u16(p, "the glyph records of an Apple layout table")?;
                    out.data.extend_from_slice(bytes);
                    by_bytes.insert(bytes, p);
                    p
                }
            };
            out.placed.insert(offset, position);
        }
        Ok(out)
    }
}

/// A lookup from the kept glyphs of `values` to their records, `base` bytes before the first
/// record. A value `records` does not hold is written as 0, no record.
fn record_lookup(plan: &Plan, values: &BTreeMap<u32, u16>, records: &Records, base: usize) -> Result<Vec<u8>> {
    let mut entries = Vec::with_capacity(values.len());
    for (old, value) in values {
        let position = records.placed.get(value).copied();
        let offset = position.map_or(Ok(0), |p| to_u16(base + p, "the offset of a glyph record"))?;
        entries.push((u32::from(new_id(plan, *old)?), position, offset));
    }
    lookup_bytes(entries, plan.new_to_old.len())
}

// ── ankr ──

/// `None` when no kept glyph has anchor points.
fn subset_ankr(plan: &Plan, d: Data<'_>) -> Result<Option<Vec<u8>>> {
    let (format, flags) = (d.u16(0)?, d.u16(2)?);
    if format != 0 {
        return Err(unknown_format(d, format));
    }
    let values = read_lookup(plan, d, d.u32_usize(4)?)?;
    if values.is_empty() {
        return Ok(None);
    }
    let records = Records::read(d, d.u32_usize(8)?, values.values().copied(), |at| Ok(d.u32_usize(at)?.saturating_mul(4).saturating_add(4)))?;
    let mut lookup = record_lookup(plan, &values, &records, 0)?;
    lookup.resize(lookup.len().next_multiple_of(4), 0);
    let mut out = Vec::with_capacity(12 + lookup.len() + records.data.len());
    put_u16(&mut out, format);
    put_u16(&mut out, flags);
    put_u32(&mut out, 12);
    put_u32(&mut out, to_u32(12 + lookup.len(), "the ankr table")?);
    out.extend(lookup);
    out.extend(records.data);
    Ok(Some(out))
}

// ── lcar and opbd ──

/// `lcar` or `opbd`, whose lookup holds offsets from the start of the table (0 for no record);
/// both formats of each store records of the same length. `None` when the lookup has no kept
/// glyph.
fn subset_records(plan: &Plan, d: Data<'_>, len: impl Fn(usize) -> Result<usize>) -> Result<Option<Vec<u8>>> {
    const HEADER: usize = 6;
    let format = d.u16(4)?;
    if format > 1 {
        return Err(unknown_format(d, format));
    }
    let values = read_lookup(plan, d, HEADER)?;
    if values.is_empty() {
        return Ok(None);
    }
    let records = Records::read(d, 0, values.values().copied().filter(|v| *v != 0), len)?;
    // The size of the lookup depends on which glyphs share a record, not on the offsets.
    let size = record_lookup(plan, &values, &records, 0)?.len();
    let mut out = d.slice(0, HEADER)?.to_vec();
    out.extend(record_lookup(plan, &values, &records, HEADER + size)?);
    out.extend(records.data);
    Ok(Some(out))
}

// ── bsln and prop ──

/// The value most glyphs have; on a tie `default` when it is one of them, else the lowest.
fn most_common(values: &BTreeMap<u32, u16>, default: u16) -> u16 {
    let mut counts: BTreeMap<u16, usize> = BTreeMap::new();
    for v in values.values() {
        *counts.entry(*v).or_default() += 1;
    }
    counts.into_iter().max_by_key(|(v, n)| (*n, *v == default, Reverse(*v))).map_or(default, |(v, _)| v)
}

/// A lookup of the glyphs whose value is not `default`; `None` when there are none.
fn exceptions(plan: &Plan, values: &BTreeMap<u32, u16>, default: u16) -> Result<Option<Vec<u8>>> {
    let mut entries = Vec::new();
    for (old, v) in values.iter().filter(|(_, v)| **v != default) {
        entries.push((u32::from(new_id(plan, *old)?), *v, *v));
    }
    if entries.is_empty() { Ok(None) } else { lookup_bytes(entries, plan.new_to_old.len()).map(Some) }
}

fn subset_bsln(plan: &Plan, d: Data<'_>) -> Result<Vec<u8>> {
    let (format, default) = (d.u16(4)?, d.u16(6)?);
    // The 32 deltas of formats 0 and 1, or the standard glyph and 32 control points.
    let (standard, fixed_at) = match format {
        0 | 1 => (None, 8),
        2 | 3 => (Some(new_id(plan, u32::from(d.u16(8)?))?), 10),
        _ => return Err(unknown_format(d, format)),
    };
    let fixed = d.slice(fixed_at, 64)?;
    let (default, lookup) = if format % 2 == 1 {
        let listed = read_lookup(plan, d, fixed_at + 64)?;
        let values: BTreeMap<u32, u16> = plan.glyphs.iter().map(|g| (*g, listed.get(g).copied().unwrap_or(default))).collect();
        let default = most_common(&values, default);
        (default, exceptions(plan, &values, default)?)
    } else {
        (default, None)
    };
    let mut out = d.slice(0, 4)?.to_vec();
    put_u16(&mut out, (format & 2) | u16::from(lookup.is_some()));
    put_u16(&mut out, default);
    if let Some(g) = standard {
        put_u16(&mut out, g);
    }
    out.extend_from_slice(fixed);
    out.extend(lookup.unwrap_or_default());
    Ok(out)
}

/// `None` when every kept glyph has the value 0.
fn subset_prop(plan: &Plan, d: Data<'_>) -> Result<Option<Vec<u8>>> {
    let (format, default) = (d.u16(4)?, d.u16(6)?);
    let listed = match format {
        0 => BTreeMap::new(),
        1 => read_lookup(plan, d, 8)?,
        _ => return Err(unknown_format(d, format)),
    };
    let values: BTreeMap<u32, u16> = plan.glyphs.iter().map(|g| (*g, with_partner(plan, *g, listed.get(g).copied().unwrap_or(default)))).collect();
    let default = most_common(&values, default);
    let lookup = exceptions(plan, &values, default)?;
    if lookup.is_none() && default == 0 {
        return Ok(None);
    }
    let mut out = d.slice(0, 4)?.to_vec();
    put_u16(&mut out, u16::from(lookup.is_some()));
    put_u16(&mut out, default);
    out.extend(lookup.unwrap_or_default());
    Ok(Some(out))
}

/// The properties `value` of glyph `old` with the distance to its mirrored partner counted in
/// the output's glyph ids; without the partner when that glyph left the subset.
fn with_partner(plan: &Plan, old: u32, value: u16) -> u16 {
    let field = i64::from((value & PROP_PARTNER) >> 8);
    if field == 0 {
        return value;
    }
    let distance = if field > 7 { field - 16 } else { field };
    let partner = u32::try_from(i64::from(old) + distance).ok().filter(|g| plan.glyphs.contains(g));
    let new = |g: u32| plan.glyph_map.get(&g).copied().map(i64::from);
    // The subset keeps the glyph order, so the distance only shrinks and never reaches 0.
    match (new(old), partner.and_then(new)) {
        (Some(from), Some(to)) => (value & !PROP_PARTNER) | ((((to - from) & 0xF) as u16) << 8),
        _ => value & !(PROP_BRACKET | PROP_PARTNER),
    }
}

#[cfg(test)]
#[path = "aat_tests.rs"]
mod tests;
