//! `SVG ` in a new glyph order. A document that covered one range of glyphs gets a record per
//! run of their new ids, all pointing at the same document, in which the `glyph<N>` ids and the
//! references to them are renumbered. Everything else in the documents keeps its bytes. A
//! document compressed with gzip is compressed again when that makes it smaller.

use std::borrow::Cow;
use std::collections::BTreeMap;

use super::be::{Data, put_u16, put_u32, to_u16, to_u32};
use super::tables::Order;
use crate::subset::other::svg::{
    GZIP_MAGIC, MAX_SVG_INFLATE_RATIO, MAX_SVG_OUTPUT, MAX_SVG_PARSE_RATIO, MIN_SVG_INFLATE, gunzip, gzip, renumber_glyphs,
};
use crate::{Result, TablesError};

pub(crate) fn svg(table: &[u8], order: &Order) -> Result<Vec<u8>> {
    let d = Data::new(*b"SVG ", table);
    let list = d.u32_usize(2)?;
    let count = usize::from(d.u16(list)?);
    // Old glyph → the place and length of its document. When two records list a glyph, the
    // first one counts.
    let mut owner: Vec<Option<(usize, usize)>> = vec![None; order.len()];
    let mut docs: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    let mut listed = 0usize;
    for i in 0..count {
        let r = list + 2 + 12 * i;
        let (start, end) = (d.u16(r)?, d.u16(r + 2)?);
        let place = (list + d.u32_usize(r + 4)?, d.u32_usize(r + 8)?);
        for g in start..=end {
            listed += 1;
            if listed > 2 * owner.len() {
                return Err(d.bad("has document records that overlap"));
            }
            let slot = owner.get_mut(usize::from(g)).ok_or_else(|| d.bad(format!("has a document for glyph {g}, past the glyph count")))?;
            if slot.is_none() {
                *slot = Some(place);
                docs.insert(place, 0);
            }
        }
    }

    let mut records: Vec<(u16, u16, (usize, usize))> = Vec::new();
    for (new, old) in order.new_to_old.iter().enumerate() {
        let Some(place) = owner.get(usize::from(*old)).copied().flatten() else { continue };
        let new = to_u16(new, "a glyph id")?;
        match records.last_mut() {
            Some((_, end, same)) if *same == place && *end + 1 == new => *end = new,
            _ => records.push((new, new, place)),
        }
    }

    let map = |g: u32| usize::try_from(g).ok().and_then(|g| order.old_to_new.get(g)).map(|new| u32::from(*new));
    let parse_limit = table.len().saturating_mul(MAX_SVG_PARSE_RATIO);
    let mut parse_left = parse_limit;
    let inflate_limit = table.len().saturating_mul(MAX_SVG_INFLATE_RATIO).clamp(MIN_SVG_INFLATE, crate::limits::MAX_UNPACKED);
    let mut inflate_left = inflate_limit;
    let mut written: Vec<Cow<'_, [u8]>> = Vec::with_capacity(docs.len());
    let mut total = 0usize;
    for ((at, len), index) in &mut docs {
        let stored = d.slice(*at, *len)?;
        // Documents may overlap, so the limits cover all of them.
        parse_left = parse_left.checked_sub(*len).ok_or(TablesError::TooLarge { what: "the bytes of the SVG documents read", limit: parse_limit })?;
        let new = if stored.starts_with(&GZIP_MAGIC) {
            let plain = gunzip(stored, inflate_left, inflate_limit)?;
            inflate_left = inflate_left.saturating_sub(plain.len());
            renumber_glyphs(&plain, &map)?.map(|text| Some(gzip(&text)).filter(|packed| packed.len() < text.len()).unwrap_or(text))
        } else {
            renumber_glyphs(stored, &map)?
        };
        let new = new.map_or(Cow::Borrowed(stored), Cow::Owned);
        total = total.saturating_add(new.len());
        if total > MAX_SVG_OUTPUT {
            return Err(TablesError::TooLarge { what: "the SVG documents", limit: MAX_SVG_OUTPUT });
        }
        *index = written.len();
        written.push(new);
    }

    let mut offsets = Vec::with_capacity(written.len());
    let mut at = 2 + 12 * records.len();
    for doc in &written {
        offsets.push(at);
        at += doc.len();
    }
    let mut out = d.slice(0, 2)?.to_vec();
    put_u32(&mut out, 10);
    out.extend_from_slice(d.slice(6, 4)?);
    put_u16(&mut out, to_u16(records.len(), "the SVG document records")?);
    for (start, end, place) in records {
        let index = docs.get(&place).copied().unwrap_or_default();
        put_u16(&mut out, start);
        put_u16(&mut out, end);
        put_u32(&mut out, to_u32(offsets.get(index).copied().unwrap_or_default(), "the SVG table")?);
        put_u32(&mut out, to_u32(written.get(index).map_or(0, |doc| doc.len()), "an SVG document")?);
    }
    for doc in written {
        out.extend_from_slice(&doc);
    }
    Ok(out)
}

#[cfg(test)]
#[path = "svg_tests.rs"]
mod tests;
