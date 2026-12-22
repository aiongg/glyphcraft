//! `tables.rebuildCmap`: the cmap subtables written again from one mapping.
//!
//! The mapping is the union of the Unicode subtables (platform 0, and platform 3 encodings 1
//! and 10); where they disagree, platform 3 wins, and among those the later encoding record.
//! The new table has format 4 subtables for (0, 3) and (3, 1), format 12 subtables for (0, 4)
//! and (3, 10) when a code point lies beyond the Basic Multilingual Plane, and the format 14
//! variation sequences (0, 5) copied byte for byte. Other subtables (Macintosh, symbol) are
//! left out; a font that has only those is refused, since it would lose every mapping.
//!
//! [`set_code_points`] gives glyphs other code points and writes the Unicode subtables the same
//! way; it copies the other subtables byte for byte. A font without a Unicode subtable (a symbol or Macintosh-only font) is refused: the
//! rebuilt table would map nothing.

use std::collections::{BTreeMap, HashMap, HashSet};

use read_fonts::tables::cmap::Cmap;
use read_fonts::{FontData, FontRead};

use super::{PatchOptions, PatchValue, be_u16, be_u32, missing, patch_table};
use crate::limits::{MAX_CODE_POINTS, MAX_TTX_CMAP_ENTRIES};
use crate::sfnt::{SfntFont, Tag};
use crate::{Result, TablesError};

const CMAP: Tag = *b"cmap";

/// A code point the subtables mapped to different glyphs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CmapConflict {
    pub codepoint: u32,
    pub kept: u16,
    pub dropped: u16,
}

/// The result of [`rebuild_cmap`].
#[derive(Clone, Debug, PartialEq)]
pub struct CmapRebuild {
    pub font: SfntFont,
    pub mappings: usize,
    pub conflicts: Vec<CmapConflict>,
}

fn invalid(what: impl std::fmt::Display) -> TablesError {
    TablesError::invalid(format!("the cmap table cannot be read: {what}"))
}

/// The font with its cmap rebuilt.
pub fn rebuild_cmap(font: &SfntFont) -> Result<CmapRebuild> {
    let data = font.get(CMAP).ok_or_else(|| missing(CMAP))?;
    let unicode = read_unicode(data)?;
    let mut out = font.clone();
    out.insert(CMAP, write_unicode(&unicode, Vec::new())?);
    Ok(CmapRebuild { font: out, mappings: unicode.map.len(), conflicts: unicode.conflicts })
}

/// The font with other code points for some glyphs: each glyph of `changes` loses the ones it
/// had and gets those listed with it. A code point another glyph had moves to the listed one.
/// The first and last character index of `OS/2` follow. A code point listed for two glyphs, and
/// one for glyph 0, is refused.
pub fn set_code_points(font: &SfntFont, changes: &[(u16, Vec<u32>)]) -> Result<SfntFont> {
    let data = font.get(CMAP).ok_or_else(|| missing(CMAP))?;
    let glyphs = crate::reorder::names::num_glyphs(font)?;
    let mut unicode = read_unicode(data)?;
    let mut set: BTreeMap<u32, u16> = BTreeMap::new();
    for (glyph, code_points) in changes {
        if usize::from(*glyph) >= glyphs {
            return Err(TablesError::BadOptions(format!("the font has no glyph {glyph}")));
        }
        for cp in code_points {
            if *glyph == 0 {
                return Err(TablesError::BadOptions(format!("U+{cp:04X} cannot be given to glyph 0 (.notdef)")));
            }
            // U+FFFF ends a format 4 subtable.
            if *cp == 0xFFFF || char::from_u32(*cp).is_none() {
                return Err(TablesError::BadOptions(format!("U+{cp:04X} is not a code point a font can map")));
            }
            if set.insert(*cp, *glyph).is_some_and(|other| other != *glyph) {
                return Err(TablesError::BadOptions(format!("U+{cp:04X} is given to two glyphs")));
            }
        }
    }
    let changed: HashSet<u16> = changes.iter().map(|(g, _)| *g).collect();
    let mut map = unicode.map.clone();
    map.retain(|_, g| !changed.contains(g));
    map.extend(set);
    if map == unicode.map {
        return Ok(font.clone());
    }
    unicode.map = map;

    let mut others: Vec<(u16, u16, &[u8])> = Vec::new();
    for (platform, encoding, offset) in encodings(data)? {
        if is_unicode(platform, encoding) {
            continue;
        }
        let at = usize::try_from(offset).map_err(invalid)?;
        let cut = || invalid("a subtable is cut off");
        let len = match be_u16(data, at).ok_or_else(cut)? {
            0 | 2 | 4 | 6 => be_u16(data, at.saturating_add(2)).map(usize::from),
            8 | 10 | 12 | 13 => be_u32(data, at.saturating_add(4)).and_then(|l| usize::try_from(l).ok()),
            f => return Err(invalid(format!("a subtable has format {f}"))),
        };
        others.push((platform, encoding, data.get(at..at.saturating_add(len.ok_or_else(cut)?)).ok_or_else(cut)?));
    }
    let mut out = font.clone();
    out.insert(CMAP, write_unicode(&unicode, others)?);
    if out.get(*b"OS/2").is_none() {
        return Ok(out);
    }
    let index = |cp: Option<&u32>| PatchValue::Number(f64::from(cp.copied().unwrap_or(0).min(0xFFFF)));
    let fields = vec![
        ("usFirstCharIndex".to_string(), index(unicode.map.keys().next())),
        ("usLastCharIndex".to_string(), index(unicode.map.keys().next_back())),
    ];
    patch_table(&out, &PatchOptions { table: *b"OS/2", fields })
}

/// What the Unicode subtables hold: the mapping, the code points they disagree on, and the
/// format 14 subtable.
struct Unicode {
    map: BTreeMap<u32, u16>,
    conflicts: Vec<CmapConflict>,
    variations: Option<Vec<u8>>,
}

/// The encoding records: platform, encoding and subtable offset.
fn encodings(data: &[u8]) -> Result<Vec<(u16, u16, u32)>> {
    let cmap = Cmap::read(FontData::new(data)).map_err(invalid)?;
    Ok(cmap.encoding_records().iter().map(|r| (r.platform_id() as u16, r.encoding_id(), r.subtable_offset().to_u32())).collect())
}

fn is_unicode(platform: u16, encoding: u16) -> bool {
    platform == 0 || (platform == 3 && matches!(encoding, 1 | 10))
}

fn read_unicode(data: &[u8]) -> Result<Unicode> {
    let mut records = encodings(data)?;
    // Platform 0 first, so platform 3 overrides it.
    records.sort_by_key(|(p, e, _)| (u16::from(*p == 3), *e));
    let mut map: BTreeMap<u32, u16> = BTreeMap::new();
    // A code point that conflicts again moves to the end with its latest pair; `slot` finds the
    // earlier entry so the report stays linear in the mappings read.
    let mut conflicts: Vec<Option<CmapConflict>> = Vec::new();
    let mut slot: HashMap<u32, usize> = HashMap::new();
    let mut variations: Option<Vec<u8>> = None;
    let mut has_mapping = false;
    let mut read = 0usize;
    let mut any_unicode = false;
    for (platform, encoding, offset) in records {
        if !is_unicode(platform, encoding) {
            continue;
        }
        let at = usize::try_from(offset).map_err(invalid)?;
        if platform == 0 && encoding == 5 {
            let len =
                be_u32(data, at.saturating_add(2)).and_then(|l| usize::try_from(l).ok()).ok_or_else(|| invalid("a format 14 subtable is cut off"))?;
            let bytes = data.get(at..at.saturating_add(len)).ok_or_else(|| invalid("a format 14 subtable is cut off"))?;
            variations.get_or_insert_with(|| bytes.to_vec());
            continue;
        }
        has_mapping = true;
        any_unicode = true;
        let sub = read_fonts::tables::cmap::CmapSubtable::read(FontData::new(data.get(at..).ok_or_else(|| invalid("an offset is past the end"))?))
            .map_err(invalid)?;
        for (cp, gid) in sub.iter().take(MAX_CODE_POINTS) {
            read = read.saturating_add(1);
            if read > MAX_TTX_CMAP_ENTRIES {
                return Err(TablesError::TooLarge { what: "the cmap mappings", limit: MAX_TTX_CMAP_ENTRIES });
            }
            // A mapping to glyph 0 is no mapping: format 4 ends with 0xFFFF → 0.
            let Ok(gid @ 1..) = u16::try_from(gid.to_u32()) else { continue };
            if let Some(old) = map.insert(cp, gid)
                && old != gid
            {
                if let Some(earlier) = slot.insert(cp, conflicts.len())
                    && let Some(c) = conflicts.get_mut(earlier)
                {
                    *c = None;
                }
                conflicts.push(Some(CmapConflict { codepoint: cp, kept: gid, dropped: old }));
            }
        }
    }
    if !any_unicode {
        return Err(TablesError::Unsupported(
            "rebuilding the cmap of a font without a Unicode subtable: there is no mapping to rebuild it from".into(),
        ));
    }
    if !has_mapping {
        return Err(TablesError::Unsupported("the cmap has no Unicode subtable to rebuild it from (a symbol or Macintosh font)".into()));
    }
    Ok(Unicode { map, conflicts: conflicts.into_iter().flatten().collect(), variations })
}

/// The cmap table with the Unicode subtables of `unicode` and the subtables `others`.
fn write_unicode(unicode: &Unicode, others: Vec<(u16, u16, &[u8])>) -> Result<Vec<u8>> {
    let Unicode { map, variations, .. } = unicode;
    let format4 = match format_4(map) {
        // Fewer or shorter segments may still fit.
        Err(e) => {
            let bmp: Vec<(u32, u16)> = map.range(..0xFFFF).map(|(cp, gid)| (*cp, *gid)).collect();
            crate::reorder::cmap::fit_format4(0, &bmp).map_err(|_| e)?
        }
        done => done?,
    };
    let beyond = map.keys().any(|cp| *cp > 0xFFFF);
    let format12 = if beyond { Some(format_12(map)?) } else { None };
    let mut subtables = others;
    subtables.push((0, 3, &format4));
    if let Some(f12) = &format12 {
        subtables.push((0, 4, f12));
    }
    if let Some(f14) = variations {
        subtables.push((0, 5, f14));
    }
    subtables.push((3, 1, &format4));
    if let Some(f12) = &format12 {
        subtables.push((3, 10, f12));
    }
    subtables.sort_by_key(|(platform, encoding, _)| (*platform, *encoding));
    assemble(&subtables)
}

/// The cmap table holding these subtables; identical subtables are stored once.
fn assemble(subtables: &[(u16, u16, &[u8])]) -> Result<Vec<u8>> {
    let mut header: Vec<u8> = Vec::new();
    header.extend(0u16.to_be_bytes());
    header.extend((subtables.len() as u16).to_be_bytes());
    let mut body: Vec<u8> = Vec::new();
    let mut placed: Vec<(&[u8], u32)> = Vec::new();
    let start = 4usize.saturating_add(subtables.len().saturating_mul(8));
    for (platform, encoding, bytes) in subtables {
        let offset = match placed.iter().find(|(b, _)| b == bytes) {
            Some((_, off)) => *off,
            None => {
                let off = u32::try_from(start.saturating_add(body.len()))
                    .map_err(|_| TablesError::TooLarge { what: "the cmap table", limit: u32::MAX as usize })?;
                body.extend_from_slice(bytes);
                placed.push((bytes, off));
                off
            }
        };
        header.extend(platform.to_be_bytes());
        header.extend(encoding.to_be_bytes());
        header.extend(offset.to_be_bytes());
    }
    header.extend(body);
    Ok(header)
}

/// Fewest consecutive glyphs that get a segment of their own inside a run whose other glyphs
/// are not consecutive: a segment takes 8 bytes and cutting the run in two another 8, a glyph
/// array entry 2. At either end of the run nothing more is cut, so half as many do.
const OWN_SEGMENT: usize = 8;

/// A run of consecutive code points as segments (start and end index): the longer stretches of
/// consecutive glyphs apart from the rest, which share a glyph array.
fn split_run(glyphs: &[u16]) -> Vec<(usize, usize)> {
    let mut stretches: Vec<(usize, usize)> = Vec::new();
    for (i, g) in glyphs.iter().enumerate() {
        let follows = i.checked_sub(1).and_then(|p| glyphs.get(p)).is_some_and(|p| p.checked_add(1) == Some(*g));
        match stretches.last_mut() {
            Some((_, end)) if follows => *end = i,
            _ => stretches.push((i, i)),
        }
    }
    let count = stretches.len();
    let mut out: Vec<(usize, usize, bool)> = Vec::new();
    for (k, (start, end)) in stretches.into_iter().enumerate() {
        let least = if k == 0 || k + 1 == count { OWN_SEGMENT / 2 } else { OWN_SEGMENT };
        let own = end - start >= least;
        match out.last_mut() {
            Some((_, last, false)) if !own => *last = end,
            _ => out.push((start, end, own)),
        }
    }
    out.into_iter().map(|(start, end, _)| (start, end)).collect()
}

/// A format 4 subtable of the Basic Multilingual Plane part of `map`: each run of consecutive
/// code points as the segments [`split_run`] gives, with a glyph array where the glyphs are not
/// consecutive.
fn format_4(map: &BTreeMap<u32, u16>) -> Result<Vec<u8>> {
    // (start, end, glyphs)
    let mut runs: Vec<(u16, u16, Vec<u16>)> = Vec::new();
    for (&cp, &gid) in map.range(..0xFFFF) {
        let Ok(cp) = u16::try_from(cp) else { continue };
        match runs.last_mut() {
            Some((_, end, glyphs)) if end.checked_add(1) == Some(cp) => {
                *end = cp;
                glyphs.push(gid);
            }
            _ => runs.push((cp, cp, vec![gid])),
        }
    }
    let runs: Vec<(u16, u16, &[u16])> = runs
        .iter()
        .flat_map(|(first, _, glyphs)| {
            split_run(glyphs).into_iter().filter_map(move |(from, to)| {
                let at = |i: usize| u16::try_from(i).ok().and_then(|i| first.checked_add(i));
                Some((at(from)?, at(to)?, glyphs.get(from..=to)?))
            })
        })
        .collect();
    let seg_count = runs.len().saturating_add(1);
    let too_big = || TablesError::Unsupported("the Basic Multilingual Plane mapping does not fit a format 4 cmap subtable".into());
    let seg_u16 = u16::try_from(seg_count).ok().filter(|n| *n <= 0x7FFF).ok_or_else(too_big)?;
    let consecutive = |glyphs: &[u16]| glyphs.windows(2).all(|w| matches!(w, [a, b] if a.checked_add(1) == Some(*b)));
    let (mut ends, mut starts, mut deltas, mut range_offsets, mut array) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::<u16>::new());
    for (i, (start, end, glyphs)) in runs.iter().enumerate() {
        ends.push(*end);
        starts.push(*start);
        if consecutive(glyphs) {
            let first = glyphs.first().copied().unwrap_or(0);
            deltas.push(first.wrapping_sub(*start));
            range_offsets.push(0u16);
        } else {
            deltas.push(0);
            // From this idRangeOffset entry to the run's first entry of the glyph array.
            let offset = seg_count.saturating_sub(i).saturating_add(array.len()).saturating_mul(2);
            range_offsets.push(u16::try_from(offset).map_err(|_| too_big())?);
            array.extend_from_slice(glyphs);
        }
    }
    ends.push(0xFFFF);
    starts.push(0xFFFF);
    deltas.push(1);
    range_offsets.push(0);
    let length = 16usize.saturating_add(seg_count.saturating_mul(8)).saturating_add(array.len().saturating_mul(2));
    let length = u16::try_from(length).map_err(|_| too_big())?;
    let selector = (usize::BITS - 1).saturating_sub(seg_count.leading_zeros());
    let search = 2u16.checked_shl(selector).unwrap_or(0);
    let mut out = Vec::with_capacity(usize::from(length));
    for v in [4u16, length, 0, seg_u16.saturating_mul(2), search, selector as u16, seg_u16.saturating_mul(2).saturating_sub(search)] {
        out.extend(v.to_be_bytes());
    }
    let mut words = |vs: &[u16]| vs.iter().for_each(|v| out.extend(v.to_be_bytes()));
    words(&ends);
    words(&[0]);
    words(&starts);
    words(&deltas);
    words(&range_offsets);
    words(&array);
    Ok(out)
}

/// A format 12 subtable of all of `map`: one group per run of consecutive code points with
/// consecutive glyphs.
fn format_12(map: &BTreeMap<u32, u16>) -> Result<Vec<u8>> {
    let mut groups: Vec<(u32, u32, u32)> = Vec::new();
    for (&cp, &gid) in map {
        let gid = u32::from(gid);
        match groups.last_mut() {
            Some((start, end, first)) if end.checked_add(1) == Some(cp) && first.checked_add(cp.saturating_sub(*start)) == Some(gid) => *end = cp,
            _ => groups.push((cp, cp, gid)),
        }
    }
    let n = u32::try_from(groups.len()).map_err(|_| TablesError::TooLarge { what: "the cmap groups", limit: u32::MAX as usize })?;
    let length =
        n.checked_mul(12).and_then(|v| v.checked_add(16)).ok_or(TablesError::TooLarge { what: "the cmap table", limit: u32::MAX as usize })?;
    let mut out = Vec::new();
    out.extend(12u16.to_be_bytes());
    out.extend(0u16.to_be_bytes());
    out.extend(length.to_be_bytes());
    out.extend(0u32.to_be_bytes());
    out.extend(n.to_be_bytes());
    for (start, end, gid) in groups {
        out.extend(start.to_be_bytes());
        out.extend(end.to_be_bytes());
        out.extend(gid.to_be_bytes());
    }
    Ok(out)
}
