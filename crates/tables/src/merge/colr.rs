//! `COLR` and `CPAL` in a font merge. fontTools' merge has no rule for them and leaves them
//! out; these rules are GlyphCraft's own (guesses in the `merge` row):
//!
//! - `CPAL`: each font's palette entries follow the entries of the fonts before it. The result
//!   has as many palettes as the font with the most; a font with fewer fills the others with
//!   its first palette. A palette's type comes from the first font that gives one; palette
//!   labels and entry labels come from the first font only, as they name records of its `name`
//!   table, which the result keeps.
//! - `COLR`: the color glyphs of each glyph the result takes from a font, with glyph and
//!   palette indices renumbered. Version 1 paint graphs are rebuilt into one layer list
//!   ([`write_colr`]). A color glyph that draws a glyph the result does not take is left out,
//!   with a warning.
//! - Variation data, in a variable result: the stores are joined as the `GDEF` stores are and
//!   each font's variation indices move to its part. When a font has a variation index map,
//!   the result has one: the fonts' maps one after another, a font without a map giving one
//!   entry for each delta set of its store, and each font's `varIndexBase` values move past the
//!   entries before its part. A static result has no store, and every `varIndexBase` becomes
//!   0xFFFFFFFF, so renderers draw the default values.

use std::cell::Cell;
use std::collections::BTreeMap;

use super::plan::Plan;
use crate::reorder::be::{Data, put_u16, put_u32, to_u16, to_u32};
use crate::sfnt::SfntFont;
use crate::subset::other::colr::{Colr, ColrParts, Expand, MAX_COLR_PAINTS, Node, clip_records, palette_fields, var_index_fields, write_colr};
use crate::subset::var::store::{MAX_STORE_DELTAS, NO_VARIATION, Store, Subset, read_index_map, write_glyph_map};
use crate::{Result, TablesError};

const COLR: crate::sfnt::Tag = *b"COLR";
const CPAL: crate::sfnt::Tag = *b"CPAL";
/// The palette index that means the text color.
const FOREGROUND: u16 = 0xFFFF;

/// Writes the merged `CPAL` and `COLR` of `fonts` into `out`; `variable` keeps their variation
/// data.
pub(super) fn merge(fonts: &[SfntFont], plan: &Plan, variable: bool, out: &mut SfntFont, warnings: &mut Vec<String>) -> Result<()> {
    let palette_bases = match cpal(fonts)? {
        Some((table, bases)) => {
            out.insert(CPAL, table);
            bases
        }
        None => vec![0; fonts.len()],
    };
    let colrs: Vec<Option<Colr<'_>>> = fonts.iter().map(|f| f.get(COLR).map(Colr::read).transpose()).collect::<Result<_>>()?;
    if colrs.iter().all(Option::is_none) {
        return Ok(());
    }
    let vars = if variable { Variations::read(fonts, &colrs)? } else { Variations::none(fonts.len()) };

    let mut parts = ColrParts { v0: BTreeMap::new(), v1: Vec::new(), clips: None, var_index_map: None, store: None };
    let mut version1 = false;
    let mut left_out = Vec::new();
    let mut clip_budget = MAX_COLR_PAINTS;
    let mut paints_left = MAX_COLR_PAINTS;
    for (font, colr) in colrs.iter().enumerate() {
        let Some(colr) = colr else { continue };
        let base = palette_bases.get(font).copied().unwrap_or(0);
        let palette = |p: u16| -> u16 { if p == FOREGROUND { p } else { p.saturating_add(base) } };
        let mut dropped = 0usize;
        for (g, layers) in &colr.v0 {
            let Some(new) = plan.own_id(font, *g) else { continue };
            let list: Option<Vec<(u16, u16)>> = layers.iter().map(|(l, p)| plan.new_id(font, *l).map(|l| (l, palette(*p)))).collect();
            match list {
                Some(list) => {
                    parts.v0.insert(new, list);
                }
                None => dropped += 1,
            }
        }
        if colr.version >= 1 {
            version1 = true;
            let missing = Cell::new(false);
            let glyph = |g: u16| {
                plan.new_id(font, g).ok_or_else(|| {
                    missing.set(true);
                    TablesError::invalid(format!("a color glyph of font {} draws glyph {g}, which the result lacks", font + 1))
                })
            };
            let mut expand = Expand { colr, glyph: &glyph, left: paints_left };
            for (g, at) in &colr.v1 {
                let Some(new) = plan.own_id(font, *g) else { continue };
                missing.set(false);
                let mut node: Node = match expand.node(*at, 0) {
                    Ok(node) => node,
                    Err(_) if missing.get() => {
                        dropped += 1;
                        continue;
                    }
                    Err(e) => return Err(e),
                };
                palette_fields(&mut node, &mut |f| {
                    let old = u16::from_be_bytes([f.first().copied().unwrap_or(0), f.get(1).copied().unwrap_or(0)]);
                    f.copy_from_slice(&palette(old).to_be_bytes());
                });
                var_index_fields(&mut node, &mut |f| vars.move_field(font, f));
                parts.v1.push((new, node));
            }
            paints_left = expand.left;
            let n = plan.maps.get(font).map_or(0, Vec::len);
            let clips = &mut parts.clips;
            let had = clip_records(colr, &mut |start, end, bytes| {
                let end = usize::from(end).min(n.saturating_sub(1));
                for g in usize::from(start)..=end {
                    clip_budget =
                        clip_budget.checked_sub(1).ok_or(TablesError::TooLarge { what: "the COLR clip records", limit: MAX_COLR_PAINTS })?;
                    let Some(new) = u16::try_from(g).ok().and_then(|g| plan.own_id(font, g)) else { continue };
                    let mut bytes = bytes.to_vec();
                    if bytes.first() == Some(&2) {
                        let len = bytes.len();
                        if let Some(field) = bytes.get_mut(len.saturating_sub(4)..) {
                            vars.move_field(font, field);
                        }
                    }
                    clips.get_or_insert_with(BTreeMap::new).insert(new, bytes);
                }
                Ok(())
            })?;
            if had && clips.is_none() {
                *clips = Some(BTreeMap::new());
            }
        }
        if dropped > 0 {
            left_out.push(format!("{dropped} of font {}", font + 1));
        }
    }
    if !left_out.is_empty() {
        warnings.push(format!("color glyphs that draw glyphs the result does not take are left out of 'COLR': {}", left_out.join(", ")));
    }
    let version1 = version1 && !parts.v1.is_empty();
    if !version1 && parts.v0.is_empty() {
        return Ok(());
    }
    if version1 {
        (parts.var_index_map, parts.store) = vars.write()?;
        if parts.clips.as_ref().is_some_and(BTreeMap::is_empty) {
            parts.clips = None;
        }
    }
    out.insert(COLR, write_colr(parts, version1)?);
    Ok(())
}

// ── Variation data ──

/// Where one font's `varIndexBase` values go in the result.
enum Move {
    /// No variation data (a static result, or a font without a store).
    Drop,
    /// Delta-set indices used directly: the outer index moves up by this much.
    Outer(u16),
    /// Indices into the result's map: each moves up by this much.
    Shift(u32),
    /// Delta-set indices of a font without a map, in a result with one: delta set (outer,
    /// inner) is entry `start + firsts[outer] + inner`, and `counts[outer]` delta sets exist.
    Table { start: u32, firsts: Vec<u32>, counts: Vec<usize> },
}

/// A font's store item counts and its variation index map.
type StoreInput = (Vec<usize>, Option<Vec<u32>>);
/// The bytes of a variation index map and a store.
type MapAndStore = (Option<Vec<u8>>, Option<Vec<u8>>);

struct Variations {
    moves: Vec<Move>,
    store: Option<Subset>,
    /// The merged variation index map, when a font has one.
    map: Option<Vec<u32>>,
}

impl Variations {
    fn none(fonts: usize) -> Self {
        Variations { moves: (0..fonts).map(|_| Move::Drop).collect(), store: None, map: None }
    }

    fn read(fonts: &[SfntFont], colrs: &[Option<Colr<'_>>]) -> Result<Self> {
        let mut parts = Vec::new();
        // Per font: (its store's item counts, its map) for a font with a store.
        let mut inputs: Vec<Option<StoreInput>> = Vec::with_capacity(fonts.len());
        for (font, colr) in fonts.iter().zip(colrs) {
            let Some(colr) = colr.as_ref().filter(|c| c.version >= 1) else {
                inputs.push(None);
                continue;
            };
            let Some(at) = colr.store else {
                inputs.push(None);
                continue;
            };
            let d = colr.d;
            let tail = font.get(COLR).and_then(|b| b.get(at..)).ok_or_else(|| d.bad("has its variation store past its end"))?;
            let store = Store::read(COLR, tail)?;
            let counts = store.item_counts();
            parts.push(store.whole()?);
            let map = match colr.var_index_map {
                Some(map_at) => Some(read_map(d, map_at)?),
                None => None,
            };
            inputs.push(Some((counts, map)));
        }
        if parts.is_empty() {
            return Ok(Self::none(fonts.len()));
        }
        let (store, bases) = Subset::concat(parts)?;
        let mut bases = bases.into_iter();
        let with_map = inputs.iter().flatten().any(|(_, m)| m.is_some());
        let mut map: Vec<u32> = Vec::new();
        let mut moves = Vec::with_capacity(fonts.len());
        for input in inputs {
            let Some((counts, font_map)) = input else {
                moves.push(Move::Drop);
                continue;
            };
            let base = bases.next().unwrap_or(0);
            let outer = |v: u32| -> Result<u32> {
                if v == NO_VARIATION || (v >> 16) as usize >= counts.len() {
                    return Ok(NO_VARIATION);
                }
                let o = u16::try_from(v >> 16)
                    .ok()
                    .and_then(|o| o.checked_add(base))
                    .ok_or(TablesError::TooLarge { what: "the merged item variation data count", limit: usize::from(u16::MAX) })?;
                Ok(u32::from(o) << 16 | (v & 0xFFFF))
            };
            if !with_map {
                moves.push(Move::Outer(base));
                continue;
            }
            let start = to_u32(map.len(), "the COLR variation index map")?;
            match font_map {
                Some(entries) => {
                    for v in entries {
                        map.push(outer(v)?);
                    }
                    moves.push(Move::Shift(start));
                }
                None => {
                    let mut firsts = Vec::with_capacity(counts.len());
                    for (o, count) in counts.iter().enumerate() {
                        firsts.push(to_u32(map.len(), "the COLR variation index map")? - start);
                        for inner in 0..*count {
                            map.push(outer((o as u32) << 16 | inner as u32)?);
                        }
                    }
                    moves.push(Move::Table { start, firsts, counts });
                }
            }
            if map.len() > MAX_STORE_DELTAS {
                return Err(TablesError::TooLarge { what: "the COLR variation index map", limit: MAX_STORE_DELTAS });
            }
        }
        Ok(Variations { moves, store: Some(store), map: with_map.then_some(map) })
    }

    /// Moves the `varIndexBase` field `f` of font `font` to the result's numbering.
    fn move_field(&self, font: usize, f: &mut [u8]) {
        let Ok(bytes) = <[u8; 4]>::try_from(&*f) else { return };
        let v = u32::from_be_bytes(bytes);
        let new = if v == NO_VARIATION {
            v
        } else {
            match self.moves.get(font) {
                None | Some(Move::Drop) => NO_VARIATION,
                Some(Move::Outer(base)) => {
                    u16::try_from(v >> 16).ok().and_then(|o| o.checked_add(*base)).map_or(NO_VARIATION, |o| u32::from(o) << 16 | (v & 0xFFFF))
                }
                Some(Move::Shift(by)) => v.checked_add(*by).filter(|n| *n != NO_VARIATION).unwrap_or(NO_VARIATION),
                Some(Move::Table { start, firsts, counts }) => {
                    let (outer, inner) = ((v >> 16) as usize, v & 0xFFFF);
                    match (firsts.get(outer), counts.get(outer)) {
                        (Some(first), Some(count)) if (inner as usize) < *count => start.saturating_add(*first).saturating_add(inner),
                        _ => NO_VARIATION,
                    }
                }
            }
        };
        f.copy_from_slice(&new.to_be_bytes());
    }

    /// The bytes of the merged variation index map and store.
    fn write(&self) -> Result<MapAndStore> {
        let Some(store) = &self.store else { return Ok((None, None)) };
        let map = match &self.map {
            Some(entries) if !entries.is_empty() => Some(write_glyph_map(entries)?),
            _ => None,
        };
        Ok((map, Some(store.write()?)))
    }
}

/// The entries of the variation index map at `at`.
fn read_map(d: Data<'_>, at: usize) -> Result<Vec<u32>> {
    let count = match d.u8(at)? {
        0 => usize::from(d.u16(at + 2)?),
        _ => d.u32_usize(at + 2)?,
    };
    if count > MAX_STORE_DELTAS {
        return Err(TablesError::TooLarge { what: "a COLR variation index map", limit: MAX_STORE_DELTAS });
    }
    read_index_map(d, at, count)
}

// ── CPAL ──

/// One font's palettes.
struct Palettes<'a> {
    entries: usize,
    /// Each palette's color records (`entries` × 4 bytes).
    colors: Vec<&'a [u8]>,
    types: Option<Vec<u32>>,
    labels: Option<Vec<u16>>,
    entry_labels: Option<Vec<u16>>,
}

impl<'a> Palettes<'a> {
    fn read(bytes: &'a [u8]) -> Result<Self> {
        let d = Data::new(CPAL, bytes);
        let version = d.u16(0)?;
        let entries = usize::from(d.u16(2)?);
        let palettes = usize::from(d.u16(4)?);
        let records_at = d.u32_usize(8)?;
        let mut colors = Vec::with_capacity(palettes);
        for p in 0..palettes {
            let first = usize::from(d.u16(12 + 2 * p)?);
            colors.push(d.slice(records_at + 4 * first, 4 * entries)?);
        }
        let mut out = Palettes { entries, colors, types: None, labels: None, entry_labels: None };
        if version >= 1 {
            let after = 12 + 2 * palettes;
            let (types_at, labels_at, entry_labels_at) = (d.u32_usize(after)?, d.u32_usize(after + 4)?, d.u32_usize(after + 8)?);
            if types_at != 0 {
                out.types = Some((0..palettes).map(|p| d.u32(types_at + 4 * p)).collect::<Result<_>>()?);
            }
            if labels_at != 0 {
                out.labels = Some((0..palettes).map(|p| d.u16(labels_at + 2 * p)).collect::<Result<_>>()?);
            }
            if entry_labels_at != 0 {
                out.entry_labels = Some((0..entries).map(|e| d.u16(entry_labels_at + 2 * e)).collect::<Result<_>>()?);
            }
        }
        Ok(out)
    }
}

/// The merged `CPAL` and each font's first entry in it; `None` when no font has the table.
fn cpal(fonts: &[SfntFont]) -> Result<Option<(Vec<u8>, Vec<u16>)>> {
    if fonts.iter().all(|f| f.get(CPAL).is_none()) {
        return Ok(None);
    }
    let inputs: Vec<Option<Palettes<'_>>> = fonts.iter().map(|f| f.get(CPAL).map(Palettes::read).transpose()).collect::<Result<_>>()?;
    let mut bases = Vec::with_capacity(fonts.len());
    let mut entries = 0usize;
    for p in &inputs {
        bases.push(to_u16(entries, "the merged palette entries")?);
        entries += p.as_ref().map_or(0, |p| p.entries);
    }
    let entries16 = to_u16(entries, "the merged palette entries")?;
    let palettes = inputs.iter().flatten().map(|p| p.colors.len()).max().unwrap_or(0);
    let records = to_u16(palettes.saturating_mul(entries), "the merged color records")?;
    let first = inputs.first().and_then(Option::as_ref);
    let any_types = inputs.iter().flatten().any(|p| p.types.is_some());
    let labels = first.and_then(|p| p.labels.as_ref());
    let entry_labels = first.and_then(|p| p.entry_labels.as_ref());
    let version1 = any_types || labels.is_some() || entry_labels.is_some();

    let mut colors = Vec::with_capacity(4 * usize::from(records));
    for j in 0..palettes {
        for p in inputs.iter().flatten() {
            match p.colors.get(j).or_else(|| p.colors.first()) {
                Some(c) => colors.extend_from_slice(c),
                // Entries without a palette: transparent black, so the other fonts' stay in place.
                None => colors.resize(colors.len() + 4 * p.entries, 0),
            }
        }
    }
    let header = 12 + 2 * palettes + if version1 { 12 } else { 0 };
    let mut out = Vec::new();
    put_u16(&mut out, u16::from(version1));
    put_u16(&mut out, entries16);
    put_u16(&mut out, to_u16(palettes, "the palette count")?);
    put_u16(&mut out, records);
    put_u32(&mut out, to_u32(header, "the CPAL table")?);
    for j in 0..palettes {
        put_u16(&mut out, to_u16(j * entries, "the color record index")?);
    }
    if !version1 {
        out.extend(colors);
        return Ok(Some((out, bases)));
    }
    let mut tail = Vec::new();
    let mut offsets = [0u32; 3];
    let tail_at = header + colors.len();
    if any_types {
        offsets[0] = to_u32(tail_at + tail.len(), "the CPAL table")?;
        for j in 0..palettes {
            let t = inputs.iter().flatten().find_map(|p| p.types.as_ref().and_then(|t| t.get(j)).copied()).unwrap_or(0);
            put_u32(&mut tail, t);
        }
    }
    if let Some(labels) = labels {
        offsets[1] = to_u32(tail_at + tail.len(), "the CPAL table")?;
        for j in 0..palettes {
            put_u16(&mut tail, labels.get(j).copied().unwrap_or(0xFFFF));
        }
    }
    if let Some(entry_labels) = entry_labels {
        offsets[2] = to_u32(tail_at + tail.len(), "the CPAL table")?;
        for e in 0..entries {
            put_u16(&mut tail, entry_labels.get(e).copied().unwrap_or(0xFFFF));
        }
    }
    for o in offsets {
        put_u32(&mut out, o);
    }
    out.extend(colors);
    out.extend(tail);
    Ok(Some((out, bases)))
}
