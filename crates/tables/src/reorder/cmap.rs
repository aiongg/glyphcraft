//! `cmap` in a new glyph order. Every subtable keeps its format and encoding record: formats
//! 0, 6, 10, 13 and 14 have their glyph ids rewritten in place, formats 2, 4, 8 and 12 are encoded
//! again from their mappings (format 8 keeps its `is32` bits, and a format 2 subtable that maps
//! nothing stays as it is). A format 4 subtable that outgrows its 16-bit length is written with
//! fewer segments, and when that is still too long format 12 takes its place, as in a merge
//! ([`format12_encoding`]). [`remap`] does the same with any glyph map; the feature freezer uses
//! it.

use std::collections::{HashMap, HashSet};

use read_fonts::tables::cmap::{Cmap4, Cmap12};
use read_fonts::{FontData, FontRead};

use super::be::{Data, put_u16, put_u32, search_params, set_u16, to_u16, to_u32};
use super::tables::Order;
use crate::limits::MAX_CODE_POINTS;
use crate::ttx::core::cmap::wide_mappings;
use crate::{Result, TablesError};

const TAG: [u8; 4] = *b"cmap";

/// Most mappings read over all subtables. Subtables, and the tables of a format 14 subtable, may
/// share their bytes, so a small `cmap` can hold very many.
const MAX_MAPPINGS: usize = 8 * MAX_CODE_POINTS;

/// What is left of [`MAX_MAPPINGS`].
struct Budget(usize);

impl Budget {
    fn charge(&mut self, mappings: usize) -> Result<()> {
        self.0 = self.0.checked_sub(mappings).ok_or(TablesError::TooLarge { what: "the mappings of the cmap table", limit: MAX_MAPPINGS })?;
        Ok(())
    }
}

pub(crate) fn cmap(table: &[u8], order: &Order) -> Result<Vec<u8>> {
    remap(table, &|g| order.map(g), false)
}

/// `cmap` with every glyph id passed through `map`. With `keep_unfit`, a format 0 entry whose
/// new glyph id does not fit in a byte keeps its old glyph; without it that is an error.
pub(crate) fn remap(table: &[u8], map: &dyn Fn(u16) -> Result<u16>, keep_unfit: bool) -> Result<Vec<u8>> {
    let d = Data::new(TAG, table);
    let count = usize::from(d.u16(2)?);
    let mut records = Vec::with_capacity(count);
    for i in 0..count {
        records.push((d.slice(4 + 8 * i, 4)?, d.u32_usize(8 + 8 * i)?));
    }
    let mut subs: Vec<Sub> = Vec::new();
    let mut placed: HashMap<usize, usize> = HashMap::new();
    let mut entries: Vec<(Ids, usize)> = Vec::with_capacity(count);
    let mut budget = Budget(MAX_MAPPINGS);
    for (ids, at) in &records {
        let index = match placed.get(at) {
            Some(index) => *index,
            None => {
                subs.push(subtable(d, *at, map, keep_unfit, &mut budget)?);
                placed.insert(*at, subs.len() - 1);
                subs.len() - 1
            }
        };
        let &[p0, p1, e0, e1] = *ids else { return Err(d.bad("has a cut encoding record")) };
        entries.push(((u16::from_be_bytes([p0, p1]), u16::from_be_bytes([e0, e1])), index));
    }
    // Format 12 in the place of each format 4 subtable that does not fit.
    let (given, indexes): (Vec<Ids>, Vec<usize>) = entries.iter().copied().unzip();
    let mut kept: Vec<(Ids, usize)> = Vec::with_capacity(entries.len());
    for (ids, index) in entries {
        match subs.get(index) {
            Some(Sub::Full(full)) => {
                let too_large = || TablesError::TooLarge { what: FORMAT_4, limit: usize::from(u16::MAX) };
                let new = format12_encoding(ids).ok_or_else(too_large)?;
                let own = given.iter().zip(&indexes).find(|(ids, _)| **ids == new).and_then(|(_, i)| subs.get(*i));
                match own {
                    Some(Sub::Table(own) | Sub::Full(own)) if !covers(own, full) => return Err(too_large()),
                    Some(_) => {}
                    None if kept.iter().any(|(k, _)| *k == new) => {}
                    None => kept.push((new, index)),
                }
            }
            _ => kept.push((ids, index)),
        }
    }
    if kept.len() != count || kept.iter().map(|(ids, _)| ids).ne(&given) {
        kept.sort_by_key(|(ids, _)| *ids);
    }
    let mut out = d.slice(0, 2)?.to_vec();
    put_u16(&mut out, to_u16(kept.len(), "the cmap subtable count")?);
    let header_len = 4 + 8 * kept.len();
    let mut body: Vec<u8> = Vec::new();
    let mut offsets: HashMap<usize, usize> = HashMap::new();
    for ((platform, encoding), index) in kept {
        let at = *offsets.entry(index).or_insert_with(|| {
            let at = header_len + body.len();
            if let Some(Sub::Table(bytes) | Sub::Full(bytes)) = subs.get(index) {
                body.extend_from_slice(bytes);
            }
            while !body.len().is_multiple_of(4) {
                body.push(0);
            }
            at
        });
        put_u16(&mut out, platform);
        put_u16(&mut out, encoding);
        put_u32(&mut out, to_u32(at, "the cmap table")?);
    }
    out.extend(body);
    Ok(out)
}

/// An encoding record's platform and encoding.
pub(crate) type Ids = (u16, u16);

const FORMAT_4: &str = "a format 4 cmap subtable";

/// A subtable written again.
enum Sub {
    Table(Vec<u8>),
    /// The mappings of a format 4 subtable that its lengths cannot hold, in format 12.
    Full(Vec<u8>),
}

/// The encoding record under which format 12 holds what a format 4 subtable under `ids` held:
/// Windows Unicode, or the Unicode platform's full repertoire. `None` for an encoding that has no
/// format 12 (symbol fonts, the legacy ones).
pub(crate) fn format12_encoding(ids: Ids) -> Option<Ids> {
    match ids {
        (3, 1) => Some((3, 10)),
        (0, 0..=4) => Some((0, 4)),
        _ => None,
    }
}

fn subtable(d: Data<'_>, at: usize, map: &dyn Fn(u16) -> Result<u16>, keep_unfit: bool, budget: &mut Budget) -> Result<Sub> {
    let format = d.u16(at)?;
    match format {
        0 => {
            budget.charge(256)?;
            let mut sub = d.slice(at, 262)?.to_vec();
            for slot in sub.iter_mut().skip(6) {
                let new = map(u16::from(*slot))?;
                match u8::try_from(new) {
                    Ok(byte) => *slot = byte,
                    Err(_) if keep_unfit => {}
                    Err(_) => return Err(TablesError::Unsupported(format!("glyph id {new} in a format 0 cmap subtable"))),
                }
            }
            Ok(Sub::Table(sub))
        }
        6 => {
            let count = usize::from(d.u16(at + 8)?);
            budget.charge(count)?;
            let mut sub = d.slice(at, 10 + 2 * count)?.to_vec();
            for i in 0..count {
                let old = d.u16(at + 10 + 2 * i)?;
                set_u16(&mut sub, 10 + 2 * i, map(old)?)?;
            }
            Ok(Sub::Table(sub))
        }
        4 => {
            let len = usize::from(d.u16(at + 2)?);
            let language = d.u16(at + 4)?;
            let table =
                Cmap4::read(FontData::new(d.slice(at, len)?)).map_err(|e| d.bad(format!("has a format 4 subtable that cannot be read: {e}")))?;
            let mut mappings = Vec::new();
            // A segment costs its code points even where it maps none of them.
            budget.charge(0x1_0000)?;
            for (cp, gid) in table.iter() {
                let old = u16::try_from(gid.to_u32()).map_err(|_| d.bad("maps to a glyph id past 65535"))?;
                if old != 0 && cp < 0xFFFF {
                    mappings.push((cp, map(old)?));
                }
            }
            match fit_format4(language, &mappings) {
                Ok(table) => Ok(Sub::Table(table)),
                Err(TablesError::TooLarge { .. }) => Ok(Sub::Full(write_format12(u32::from(language), &mappings)?)),
                Err(e) => Err(e),
            }
        }
        12 => {
            let len = d.u32_usize(at + 4)?;
            let language = d.u32(at + 8)?;
            let table =
                Cmap12::read(FontData::new(d.slice(at, len)?)).map_err(|e| d.bad(format!("has a format 12 subtable that cannot be read: {e}")))?;
            let mut mappings = Vec::new();
            for (cp, gid) in table.iter() {
                budget.charge(1)?;
                if mappings.len() >= MAX_CODE_POINTS {
                    return Err(TablesError::TooLarge { what: "the mappings of a cmap subtable", limit: MAX_CODE_POINTS });
                }
                let old = u16::try_from(gid.to_u32()).map_err(|_| d.bad("maps to a glyph id past 65535"))?;
                if old != 0 {
                    mappings.push((cp, map(old)?));
                }
            }
            Ok(Sub::Table(write_format12(language, &mappings)?))
        }
        13 => {
            let len = d.u32_usize(at + 4)?;
            let groups = capped(d.u32_usize(at + 12)?)?;
            if len < 16 + 12 * groups {
                return Err(d.bad("has a format 13 subtable shorter than its groups"));
            }
            budget.charge(groups)?;
            let mut sub = d.slice(at, len)?.to_vec();
            for g in 0..groups {
                let slot = 16 + 12 * g + 8;
                let old = d.u32(at + slot)?;
                let old = u16::try_from(old).map_err(|_| d.bad("maps to a glyph id past 65535"))?;
                let bytes = u32::from(map(old)?).to_be_bytes();
                if let Some(s) = sub.get_mut(slot..slot + 4) {
                    s.copy_from_slice(&bytes);
                }
            }
            Ok(Sub::Table(sub))
        }
        14 => {
            let len = d.u32_usize(at + 2)?;
            let mut sub = d.slice(at, len)?.to_vec();
            let records = capped(d.u32_usize(at + 6)?)?;
            budget.charge(records)?;
            let mut done = HashSet::new();
            for r in 0..records {
                let rec = at + 10 + 11 * r;
                let non_default = d.u32_usize(rec + 7)?;
                // Selectors may share one table of mappings.
                if non_default == 0 || !done.insert(non_default) {
                    continue;
                }
                let count = capped(d.u32_usize(at + non_default)?)?;
                budget.charge(count)?;
                for m in 0..count {
                    let slot = non_default + 4 + 5 * m + 3;
                    let old = d.u16(at + slot)?;
                    set_u16(&mut sub, slot, map(old)?)?;
                }
            }
            Ok(Sub::Table(sub))
        }
        2 => {
            let original = d.slice(at, usize::from(d.u16(at + 2)?))?;
            let language = d.u16(at + 4)?;
            let mappings = remapped(original, map, budget)?;
            if mappings.is_empty() {
                return Ok(Sub::Table(original.to_vec()));
            }
            Ok(Sub::Table(write_format2(language, &mappings)?))
        }
        8 => {
            let original = d.slice(at, d.u32_usize(at + 4)?)?;
            let mappings = remapped(original, map, budget)?;
            // Format, reserved, length, language and `is32`.
            let mut sub = original.get(..12 + 8192).ok_or_else(|| d.bad("has a cut format 8 subtable"))?.to_vec();
            put_groups(&mut sub, &mappings)?;
            let length = to_u32(sub.len(), "a format 8 cmap subtable")?.to_be_bytes();
            if let Some(slot) = sub.get_mut(4..8) {
                slot.copy_from_slice(&length);
            }
            Ok(Sub::Table(sub))
        }
        10 => {
            let mut sub = d.slice(at, d.u32_usize(at + 4)?)?.to_vec();
            let count = capped(d.u32_usize(at + 16)?)?;
            budget.charge(count)?;
            for i in 0..count {
                let old = d.u16(at + 20 + 2 * i)?;
                set_u16(&mut sub, 20 + 2 * i, map(old)?)?;
            }
            Ok(Sub::Table(sub))
        }
        f => Err(TablesError::Unsupported(format!("a cmap subtable of format {f}"))),
    }
}

/// The mappings of a format 2 or 8 subtable with their glyph ids passed through `map`.
fn remapped(sub: &[u8], map: &dyn Fn(u16) -> Result<u16>, budget: &mut Budget) -> Result<Vec<(u32, u16)>> {
    let read = wide_mappings(sub)?;
    budget.charge(read.len())?;
    let past = || TablesError::invalid("a 'cmap' subtable maps to a glyph id past 65535");
    read.into_iter().map(|(cp, old)| Ok((cp, map(u16::try_from(old).map_err(|_| past())?)?))).collect()
}

/// A count read from a subtable, refused past [`MAX_CODE_POINTS`].
fn capped(count: usize) -> Result<usize> {
    if count > MAX_CODE_POINTS {
        return Err(TablesError::TooLarge { what: "the records of a cmap subtable", limit: MAX_CODE_POINTS });
    }
    Ok(count)
}

/// Whether `twelve` is a format 12 subtable that maps every code point of `full`, another one, to
/// the same glyph.
pub(crate) fn covers(twelve: &[u8], full: &[u8]) -> bool {
    if twelve.get(..2) != Some(&[0, 12]) {
        return false;
    }
    let (Ok(twelve), Ok(full)) = (Cmap12::read(FontData::new(twelve)), Cmap12::read(FontData::new(full))) else { return false };
    let own: HashMap<u32, u32> = twelve.iter().map(|(cp, g)| (cp, g.to_u32())).collect();
    full.iter().all(|(cp, g)| own.get(&cp) == Some(&g.to_u32()))
}

/// [`write_format4`], and when that is too long the same mappings in the segments that take the
/// fewest bytes ([`shortest_segments`]).
pub(crate) fn fit_format4(language: u16, map: &[(u32, u16)]) -> Result<Vec<u8>> {
    match write_format4(language, map) {
        Err(TablesError::TooLarge { .. }) => encode_format4(language, &shortest_segments(map)),
        done => done,
    }
}

/// `map` cut into the segments whose format 4 subtable is the smallest. A segment takes 8 bytes,
/// and 2 more a code point unless its glyph ids rise with its code points. So a run of code points
/// is cut where a stretch of rising glyph ids is long enough, and segments are joined over small
/// gaps, whose code points map to glyph 0 as those outside every segment do.
fn shortest_segments(map: &[(u32, u16)]) -> Vec<Vec<(u32, u16)>> {
    // Stretches whose glyph ids rise with the code points: (first index, length).
    let mut stretches: Vec<(usize, usize)> = Vec::new();
    for (i, &(cp, gid)) in map.iter().enumerate() {
        let before = i.checked_sub(1).and_then(|k| map.get(k));
        let goes_on = before.is_some_and(|&(c, g)| c.checked_add(1) == Some(cp) && g.checked_add(1) == Some(gid));
        match stretches.last_mut() {
            Some((_, len)) if goes_on => *len += 1,
            _ => stretches.push((i, 1)),
        }
    }
    // Per stretch: whether the best way to end in a glyph id array joins the array before it,
    // and whether the best way to end at all is in an array.
    let mut choices: Vec<(bool, bool)> = Vec::with_capacity(stretches.len());
    let (mut in_array, mut best) = (usize::MAX, 0usize);
    for &(first, len) in &stretches {
        let gap = match (first.checked_sub(1).and_then(|k| map.get(k)), map.get(first)) {
            (Some((last, _)), Some((cp, _))) => cp.checked_sub(*last).and_then(|d| usize::try_from(d).ok()).and_then(|d| d.checked_sub(1)),
            _ => None,
        };
        let joined = gap.map_or(usize::MAX, |g| in_array.saturating_add(2 * g).saturating_add(2 * len));
        let opened = best.saturating_add(8).saturating_add(2 * len);
        let rising = best.saturating_add(8);
        in_array = joined.min(opened);
        best = in_array.min(rising);
        choices.push((joined < opened, in_array < rising));
    }
    let mut segments: Vec<Vec<(u32, u16)>> = Vec::new();
    let mut end = stretches.len();
    while let Some(last) = end.checked_sub(1) {
        // Back to the stretch this segment starts with.
        let mut start = last;
        if choices.get(last).is_some_and(|c| c.1) {
            while choices.get(start).is_some_and(|c| c.0) && start > 0 {
                start -= 1;
            }
        }
        let from = stretches.get(start).map_or(0, |s| s.0);
        let to = stretches.get(last).map_or(0, |s| s.0 + s.1);
        let mut segment: Vec<(u32, u16)> = Vec::new();
        for &(cp, gid) in map.get(from..to).unwrap_or_default() {
            if let Some(&(before, _)) = segment.last() {
                segment.extend((before + 1..cp).map(|gap| (gap, 0)));
            }
            segment.push((cp, gid));
        }
        segments.push(segment);
        end = start;
    }
    segments.reverse();
    segments
}

/// A format 4 subtable: one segment per run of consecutive code points, with `idDelta` when
/// the glyph ids rise with the code points and a glyph id array otherwise.
pub(crate) fn write_format4(language: u16, map: &[(u32, u16)]) -> Result<Vec<u8>> {
    let mut segments: Vec<Vec<(u32, u16)>> = Vec::new();
    for (cp, gid) in map {
        match segments.last_mut() {
            Some(seg) if seg.last().is_some_and(|(last, _)| last + 1 == *cp) => seg.push((*cp, *gid)),
            _ => segments.push(vec![(*cp, *gid)]),
        }
    }
    encode_format4(language, &segments)
}

/// The format 4 subtable of `segments`, each of consecutive code points.
fn encode_format4(language: u16, segments: &[Vec<(u32, u16)>]) -> Result<Vec<u8>> {
    let mut ends = Vec::new();
    let mut starts = Vec::new();
    let mut deltas = Vec::new();
    let mut ranges: Vec<Option<Vec<u16>>> = Vec::new();
    for seg in segments {
        let (first_cp, first_gid) = seg.first().copied().unwrap_or((0, 0));
        let delta = i32::from(first_gid) - first_cp as i32;
        let rising = seg.iter().all(|(cp, gid)| i32::from(*gid) - *cp as i32 == delta);
        starts.push(first_cp as u16);
        ends.push(seg.last().map_or(0, |s| s.0) as u16);
        if rising {
            deltas.push(delta as u16);
            ranges.push(None);
        } else {
            deltas.push(0);
            ranges.push(Some(seg.iter().map(|s| s.1).collect()));
        }
    }
    starts.push(0xFFFF);
    ends.push(0xFFFF);
    deltas.push(1);
    ranges.push(None);
    let seg_count = starts.len();
    let mut glyph_array: Vec<u16> = Vec::new();
    let mut range_offsets = Vec::with_capacity(seg_count);
    for (i, r) in ranges.iter().enumerate() {
        match r {
            Some(ids) => {
                // Bytes from this idRangeOffset slot to the segment's first glyph id.
                let offset = 2 * (seg_count - i) + 2 * glyph_array.len();
                range_offsets.push(to_u16(offset, "a format 4 cmap subtable")?);
                glyph_array.extend(ids);
            }
            None => range_offsets.push(0),
        }
    }
    let len = 16 + 8 * seg_count + 2 * glyph_array.len();
    let mut out = Vec::with_capacity(len);
    put_u16(&mut out, 4);
    put_u16(&mut out, to_u16(len, "a format 4 cmap subtable")?);
    put_u16(&mut out, language);
    let (range, selector, shift) = search_params(seg_count, 2);
    put_u16(&mut out, to_u16(2 * seg_count, "a format 4 cmap subtable")?);
    put_u16(&mut out, range);
    put_u16(&mut out, selector);
    put_u16(&mut out, shift);
    ends.iter().for_each(|v| put_u16(&mut out, *v));
    put_u16(&mut out, 0);
    starts.iter().for_each(|v| put_u16(&mut out, *v));
    deltas.iter().for_each(|v| put_u16(&mut out, *v));
    range_offsets.iter().for_each(|v| put_u16(&mut out, *v));
    glyph_array.iter().for_each(|v| put_u16(&mut out, *v));
    Ok(out)
}

/// A format 12 subtable: one group per run of consecutive code points and glyph ids.
pub(crate) fn write_format12(language: u32, map: &[(u32, u16)]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    put_u16(&mut out, 12);
    put_u16(&mut out, 0);
    put_u32(&mut out, 0);
    put_u32(&mut out, language);
    put_groups(&mut out, map)?;
    let length = to_u32(out.len(), "a format 12 cmap subtable")?.to_be_bytes();
    if let Some(slot) = out.get_mut(4..8) {
        slot.copy_from_slice(&length);
    }
    Ok(out)
}

/// The group count and the groups of a format 8 or 12 subtable holding `map`.
fn put_groups(out: &mut Vec<u8>, map: &[(u32, u16)]) -> Result<()> {
    let mut groups: Vec<(u32, u32, u32)> = Vec::new();
    for (cp, gid) in map {
        let gid = u32::from(*gid);
        match groups.last_mut() {
            Some((start, end, first)) if *end + 1 == *cp && *first + (*cp - *start) == gid => *end = *cp,
            _ => groups.push((*cp, *cp, gid)),
        }
    }
    put_u32(out, to_u32(groups.len(), "the groups of a cmap subtable")?);
    for (start, end, gid) in groups {
        put_u32(out, start);
        put_u32(out, end);
        put_u32(out, gid);
    }
    Ok(())
}

/// A format 2 sub-header: first code, entry count, delta, range offset and its glyph indices.
struct SubHeader {
    first: i64,
    count: i64,
    delta: i64,
    range_offset: i64,
    glyphs: Vec<i64>,
}

impl SubHeader {
    fn empty(range_offset: i64) -> Self {
        Self { first: 0, count: 0, delta: 0, range_offset, glyphs: Vec::new() }
    }

    /// `cmap_format_2.setIDDelta`: glyph indices stored less a delta when all exceed one.
    fn set_delta(&mut self) {
        self.delta = 0;
        let Some(&first) = self.glyphs.first() else { return };
        let min = self.glyphs.iter().copied().filter(|g| *g != 0).fold(first, i64::min);
        if min > 1 {
            self.delta = if min > 0x8000 { -(0x10000 - min) - 1 } else { min - 1 };
            let delta = self.delta;
            for g in self.glyphs.iter_mut().take(usize::try_from(self.count).unwrap_or(0)) {
                if *g > 0 {
                    *g = (*g - delta) & 0xFFFF;
                }
            }
        }
    }
}

/// A format 2 subtable of `map` (codes to 65,535, sorted, one mapping each), as fontTools'
/// `cmap_format_2.compile` writes it: one sub-header per high byte, the single-byte codes in
/// sub-header 0, equal glyph arrays shared. When every code is a single byte, fontTools leaves
/// their sub-header keys pointing past them; here they point at sub-header 0.
pub(crate) fn write_format2(language: u16, map: &[(u32, u16)]) -> Result<Vec<u8>> {
    const EMPTY: i64 = -1;
    const WHAT: &str = "a format 2 cmap subtable";
    let mut keys = [EMPTY; 256];
    let mut headers: Vec<SubHeader> = Vec::new();
    if map.first().is_none_or(|m| m.0 > 255) {
        headers.push(SubHeader::empty(0));
    }
    let mut last_high = -1i64;
    let mut current: Option<usize> = headers.len().checked_sub(1);
    for &(code, gid) in map {
        if gid == 0 {
            continue;
        }
        let code =
            i64::from(u16::try_from(code).map_err(|_| TablesError::invalid(format!("the code {code} does not fit a cmap format 2 subtable")))?);
        let gid = i64::from(gid);
        let (high, low) = (code >> 8, code & 0xFF);
        if high != last_high {
            if last_high > -1
                && let Some(h) = current.and_then(|i| headers.get_mut(i))
            {
                h.set_delta();
                if last_high == 0 {
                    single_byte_keys(&mut keys, h);
                }
            }
            headers.push(SubHeader { first: low, count: 1, delta: 0, range_offset: 0, glyphs: vec![gid] });
            current = Some(headers.len() - 1);
            if let Some(k) = usize::try_from(high).ok().and_then(|h| keys.get_mut(h)) {
                *k = i64::try_from(headers.len() - 1).unwrap_or(EMPTY);
            }
            last_high = high;
        } else if let Some(h) = current.and_then(|i| headers.get_mut(i)) {
            let gap = low - (h.first + h.count);
            for _ in 0..gap.max(0) {
                h.glyphs.push(0);
            }
            h.glyphs.push(gid);
            h.count += gap + 1;
        }
    }
    match current.and_then(|i| headers.get_mut(i)) {
        Some(h) => {
            h.set_delta();
            if last_high == 0 {
                single_byte_keys(&mut keys, h);
            }
        }
        // fontTools stops here too: every code maps to glyph 0 and no sub-header was made.
        None => return Err(TablesError::invalid("a cmap format 2 subtable maps no code to a glyph")),
    }
    headers.push(SubHeader::empty(2));
    let empty = i64::try_from(headers.len() - 1).unwrap_or(0);
    for k in keys.iter_mut().filter(|k| **k == EMPTY) {
        *k = empty;
    }
    let shared = headers.len() - 1;
    let mut range_offset = i64::try_from(shared).unwrap_or(0) * 8 + 2;
    for index in 0..shared {
        let earlier = headers.get(..index).unwrap_or_default();
        let Some(this) = headers.get(index) else { break };
        let found = earlier.iter().enumerate().find(|(_, p)| p.glyphs == this.glyphs).map(|(j, p)| p.range_offset - (index - j) as i64 * 8);
        let Some(h) = headers.get_mut(index) else { break };
        h.range_offset = 0;
        if let Some(offset) = found {
            h.range_offset = offset;
            h.glyphs.clear();
        }
        if h.range_offset == 0 {
            h.range_offset = range_offset;
            range_offset = range_offset - 8 + h.count * 2;
        } else {
            range_offset -= 8;
        }
    }
    let arrays: usize = headers.iter().take(shared).map(|h| h.glyphs.len() * 2).sum();
    let length = 6 + 512 + 8 * headers.len() + arrays;
    let mut out = Vec::new();
    put_u16(&mut out, 2);
    put_u16(&mut out, to_u16(length, WHAT)?);
    put_u16(&mut out, language);
    for k in keys {
        put_u16(&mut out, to_u16(usize::try_from(k * 8).map_err(|_| TablesError::invalid("a cmap format 2 sub-header key is negative"))?, WHAT)?);
    }
    let word = |v: i64| u16::try_from(v).map_err(|_| TablesError::TooLarge { what: WHAT, limit: usize::from(u16::MAX) });
    for h in &headers {
        put_u16(&mut out, word(h.first)?);
        put_u16(&mut out, word(h.count)?);
        let delta = i16::try_from(h.delta).map_err(|_| TablesError::TooLarge { what: WHAT, limit: usize::from(u16::MAX) })?;
        put_u16(&mut out, u16::from_be_bytes(delta.to_be_bytes()));
        put_u16(&mut out, word(h.range_offset)?);
    }
    for h in headers.iter().take(shared) {
        for g in &h.glyphs {
            put_u16(&mut out, word(*g)?);
        }
    }
    Ok(out)
}

/// The keys of the codes sub-header 0 spans.
fn single_byte_keys(keys: &mut [i64; 256], h: &SubHeader) {
    for i in 0..h.count {
        if let Some(k) = usize::try_from(h.first + i).ok().and_then(|c| keys.get_mut(c)) {
            *k = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;

    /// The mappings of a format 2 subtable written from `map` and read again.
    fn format2_back(map: &[(u32, u16)]) -> Vec<(u32, u16)> {
        let bytes = write_format2(0, map).unwrap();
        wide_mappings(&bytes).unwrap().into_iter().map(|(c, g)| (c, g as u16)).collect()
    }

    /// Single bytes only, two bytes only, both, and two rows that share their glyph array.
    #[test]
    fn format2_mappings_survive_encoding() {
        for map in [
            vec![(0x20, 3), (0x41, 1)],
            vec![(0x8432, 20), (0x8434, 7)],
            vec![(0x34, 17), (0x35, 56), (0x8432, 20), (0x9232, 23), (0x9233, 2)],
            vec![(0x8141, 9), (0x8142, 4), (0x8241, 9), (0x8242, 4)],
        ] {
            assert_eq!(format2_back(&map), map);
        }
    }

    /// Formats 2, 8 and 10 with their glyphs in reverse order.
    #[test]
    fn formats_2_8_and_10_follow_the_new_order() {
        let map = vec![(0x34, 1), (0x8432, 2), (0x8433, 3)];
        let two = write_format2(0, &map).unwrap();
        let mut eight = vec![0, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        eight.resize(12 + 8192, 0);
        put_groups(&mut eight, &[(0x34, 1), (0x10_0001, 2), (0x10_0002, 3)]).unwrap();
        let length = (eight.len() as u32).to_be_bytes();
        eight[4..8].copy_from_slice(&length);
        let mut ten = Vec::new();
        for v in [10u16, 0] {
            put_u16(&mut ten, v);
        }
        for v in [26u32, 0, 0x10_0000, 3] {
            put_u32(&mut ten, v);
        }
        for g in [1u16, 0, 3] {
            put_u16(&mut ten, g);
        }
        let order = Order::new(vec![0, 3, 2, 1]);
        for (sub, expected) in [(two, vec![(0x34u32, 3u32), (0x8432, 2), (0x8433, 1)]), (eight, vec![(0x34, 3), (0x10_0001, 2), (0x10_0002, 1)])] {
            let out = cmap(&table_of(&[((3, 1), sub)]), &order).unwrap();
            assert_eq!(wide_mappings(&out[12..]).unwrap(), expected);
        }
        let out = cmap(&table_of(&[((3, 10), ten)]), &order).unwrap();
        assert_eq!(&out[12 + 20..12 + 26], &[0, 3, 0, 0, 0, 1]);
    }

    #[test]
    fn format4_mappings_survive_encoding() {
        let map = vec![(0x20, 3), (0x41, 1), (0x42, 2), (0x43, 9), (0x44, 4), (0xE9, 7)];
        let bytes = write_format4(0, &map).unwrap();
        let table = Cmap4::read(FontData::new(&bytes)).unwrap();
        let back: Vec<(u32, u16)> = table.iter().filter(|(cp, _)| *cp != 0xFFFF).map(|(cp, g)| (cp, g.to_u32() as u16)).collect();
        assert_eq!(back, map);
        let bytes = write_format12(0, &map).unwrap();
        let table = Cmap12::read(FontData::new(&bytes)).unwrap();
        let back: Vec<(u32, u16)> = table.iter().map(|(cp, g)| (cp, g.to_u32() as u16)).collect();
        assert_eq!(back, map);
    }

    fn table_of(subtables: &[(Ids, Vec<u8>)]) -> Vec<u8> {
        let mut table = Vec::new();
        put_u16(&mut table, 0);
        put_u16(&mut table, subtables.len() as u16);
        let mut at = 4 + 8 * subtables.len();
        for ((platform, encoding), bytes) in subtables {
            put_u16(&mut table, *platform);
            put_u16(&mut table, *encoding);
            put_u32(&mut table, at as u32);
            at += bytes.len();
        }
        subtables.iter().for_each(|(_, bytes)| table.extend_from_slice(bytes));
        table
    }

    type Mappings = Vec<(u32, u16)>;

    /// Each record's ids and format, and the mappings of the last one.
    fn read_back(table: &[u8]) -> (Vec<(Ids, u16)>, Mappings) {
        let cmap = read_fonts::tables::cmap::Cmap::read(FontData::new(table)).unwrap();
        let sub = |r: &read_fonts::tables::cmap::EncodingRecord| r.subtable(cmap.offset_data()).unwrap();
        let records = cmap.encoding_records();
        let ids = records.iter().map(|r| ((r.platform_id() as u16, r.encoding_id()), sub(r).format())).collect();
        let last = sub(records.last().unwrap()).iter().map(|(c, g)| (c, g.to_u32() as u16)).filter(|(_, g)| *g != 0).collect();
        (ids, last)
    }

    /// Every other code point of a block: 10,000 segments of 8 bytes, or one of 40,000 bytes.
    #[test]
    fn scattered_code_points_fit_format_4_in_fewer_segments() {
        let map: Vec<(u32, u16)> = (0..10_000).map(|i| (0x4E00 + 2 * i, i as u16 + 1)).collect();
        assert!(matches!(write_format4(0, &map), Err(TablesError::TooLarge { .. })));
        let bytes = fit_format4(0, &map).unwrap();
        let table = Cmap4::read(FontData::new(&bytes)).unwrap();
        let back: Vec<(u32, u16)> = table.iter().map(|(cp, g)| (cp, g.to_u32() as u16)).filter(|(cp, g)| *cp != 0xFFFF && *g != 0).collect();
        assert_eq!(back, map);
        assert_eq!(table.map_codepoint(0x4E01u32).map_or(0, |g| g.to_u32()), 0, "a gap maps to nothing");
    }

    /// 40,000 consecutive code points whose glyph ids jump every 1,000, with a few swapped pairs: one
    /// segment would take 80,000 bytes, the stretches between the jumps 8 each.
    #[test]
    fn a_long_run_is_cut_where_its_glyphs_jump() {
        let map: Vec<(u32, u16)> = (0..40_000u32)
            .map(|i| {
                let swapped = if i % 1_000 == 500 {
                    i + 1
                } else if i % 1_000 == 501 {
                    i - 1
                } else {
                    i
                };
                (0x3400 + i, (swapped + i / 1_000 * 3) as u16 + 1)
            })
            .collect();
        assert!(matches!(write_format4(0, &map), Err(TablesError::TooLarge { .. })));
        let bytes = fit_format4(0, &map).unwrap();
        assert!(bytes.len() < 2_000, "{}", bytes.len());
        let table = Cmap4::read(FontData::new(&bytes)).unwrap();
        let back: Vec<(u32, u16)> = table.iter().filter(|(cp, _)| *cp != 0xFFFF).map(|(cp, g)| (cp, g.to_u32() as u16)).collect();
        assert_eq!(back, map);
        assert!(shortest_segments(&[]).is_empty());
    }

    /// 40,000 consecutive code points take 24 bytes while the glyphs rise with them; in reverse
    /// order they need 80,000 bytes of glyph ids.
    #[test]
    fn format_12_takes_the_place_of_a_format_4_that_no_longer_fits() {
        let glyphs = 40_001u16;
        let map: Vec<(u32, u16)> = (1..glyphs).map(|g| (0x3400 + u32::from(g), g)).collect();
        let reversed: Vec<(u32, u16)> = map.iter().map(|&(c, g)| (c, glyphs - g)).collect();
        let order = Order::new(std::iter::once(0).chain((1..glyphs).rev()).collect());
        let four = || write_format4(0, &map).unwrap();
        let (ids, back) = read_back(&cmap(&table_of(&[((0, 3), four()), ((3, 1), four())]), &order).unwrap());
        assert_eq!(ids, [((0, 4), 12), ((3, 10), 12)]);
        assert_eq!(back, reversed);
        // The font's own format 12 subtable stays, and the format 4 one goes.
        let twelve = write_format12(0, &map).unwrap();
        let (ids, back) = read_back(&cmap(&table_of(&[((3, 1), four()), ((3, 10), twelve)]), &order).unwrap());
        assert_eq!(ids, [((3, 10), 12)]);
        assert_eq!(back, reversed);
        // One that lacks some of the code points does not take its place.
        let partial = write_format12(0, &map[1..]).unwrap();
        assert!(matches!(cmap(&table_of(&[((3, 1), four()), ((3, 10), partial)]), &order), Err(TablesError::TooLarge { .. })));
        // A symbol encoding has no format 12.
        assert!(matches!(cmap(&table_of(&[((3, 0), four())]), &order), Err(TablesError::TooLarge { .. })));
    }

    /// A thousand format 12 subtables of one group each, every one mapping 64,999 glyphs: 36
    /// kilobytes that would give 65 million mappings.
    #[test]
    fn many_small_subtables_cannot_multiply_the_mappings() {
        let glyphs = 65_000u32;
        let records = 1_000usize;
        let mut table = Vec::new();
        put_u16(&mut table, 0);
        put_u16(&mut table, records as u16);
        for i in 0..records {
            put_u16(&mut table, 3);
            put_u16(&mut table, 10);
            put_u32(&mut table, (4 + 8 * records + 28 * i) as u32);
        }
        for _ in 0..records {
            put_u16(&mut table, 12);
            put_u16(&mut table, 0);
            for v in [28, 0, 1, 0x1_0000, 0x1_0000 + glyphs - 2, 1] {
                put_u32(&mut table, v);
            }
        }
        let order = Order::new((0..glyphs as u16).collect());
        assert!(matches!(cmap(&table, &order), Err(TablesError::TooLarge { .. })));
    }
}
