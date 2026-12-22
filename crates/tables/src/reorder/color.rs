//! `COLR` and `VARC` in a new glyph order.
//!
//! `COLR` keeps its layout: the records sorted by glyph are sorted again, and the glyph ids of
//! layers, `PaintGlyph` and `PaintColrGlyph` change in place, so palette indices, gradients,
//! shared paints and variation data keep their bytes. Only a clip list whose ranges split or
//! join is written anew, at the end of the table; one that is already there is replaced.
//!
//! `VARC` is written again by the subsetter's writer, which keeps every glyph record and the
//! conditions, axis lists and delta sets the records use.

use std::collections::{BTreeMap, HashSet};

use super::be::{Data, put_u16, put_u32, set_u16, to_u32};
use super::tables::Order;
use crate::Result;
use crate::limits::MAX_GLYPHS;
use crate::subset::other::colr::Colr;
use crate::subset::varc::{Varc, VarcWriter};

const COLR: [u8; 4] = *b"COLR";

pub(crate) fn colr(table: &[u8], order: &Order) -> Result<Vec<u8>> {
    let d = Data::new(COLR, table);
    let colr = Colr::read(table)?;
    let mut out = table.to_vec();
    let (bases_at, layers_at) = (d.u32_usize(4)?, d.u32_usize(8)?);
    if bases_at != 0 {
        sort_records(d, bases_at, usize::from(d.u16(2)?), order, &mut out)?;
    }
    if layers_at != 0 {
        for i in 0..usize::from(d.u16(12)?) {
            let at = layers_at.saturating_add(4 * i);
            set_u16(&mut out, at, order.map(d.u16(at)?)?)?;
        }
    }
    if colr.version == 0 {
        return Ok(out);
    }

    let mut todo: Vec<usize> = colr.v1.iter().map(|(_, at)| *at).collect();
    let bases = d.u32_usize(14)?;
    if bases != 0 {
        sort_records(d, bases.saturating_add(4), d.u32_usize(bases)?, order, &mut out)?;
    }
    let layers = d.u32_usize(18)?;
    if layers != 0 {
        let count = d.u32_usize(layers)?;
        d.slice(layers.saturating_add(4), count.saturating_mul(4))?;
        for i in 0..count {
            todo.push(layers.saturating_add(d.u32_usize(layers + 4 + 4 * i)?));
        }
    }
    let mut seen: HashSet<usize> = HashSet::new();
    while let Some(at) = todo.pop() {
        if !seen.insert(at) {
            continue;
        }
        let format = d.u8(at)?;
        if let Some(old) = colr.paint_glyph(at)? {
            set_u16(&mut out, at + if format == 10 { 4 } else { 1 }, order.map(old)?)?;
        }
        // The children of a PaintColrLayers are in the layer list, which is visited whole.
        if format != 1 {
            colr.children(at, &mut todo)?;
        }
    }
    clip_list(d, order, &mut out)?;
    Ok(out)
}

/// Sorts the `count` six-byte records at `at`, each starting with a glyph id, by their new ids.
fn sort_records(d: Data<'_>, at: usize, count: usize, order: &Order, out: &mut [u8]) -> Result<()> {
    let bytes = d.slice(at, count.saturating_mul(6))?;
    let mut records: Vec<(u16, &[u8])> = Vec::with_capacity(count);
    for (i, record) in bytes.as_chunks::<6>().0.iter().enumerate() {
        records.push((order.map(d.u16(at + 6 * i)?)?, record.get(2..).unwrap_or_default()));
    }
    records.sort_by_key(|r| r.0);
    let slot = out.get_mut(at..at + bytes.len()).ok_or_else(|| d.bad("has records past its end"))?;
    for (to, (glyph, rest)) in slot.as_chunks_mut::<6>().0.iter_mut().zip(records) {
        let (id, tail) = to.split_at_mut(2);
        id.copy_from_slice(&glyph.to_be_bytes());
        tail.copy_from_slice(rest);
    }
    Ok(())
}

/// The clip list in the new order: one record per run of consecutive glyphs with the same box.
/// When two records list a glyph, the first one counts.
fn clip_list(d: Data<'_>, order: &Order, out: &mut Vec<u8>) -> Result<()> {
    let list = d.u32_usize(22)?;
    if list == 0 {
        return Ok(());
    }
    let count = d.u32_usize(list.saturating_add(1))?;
    let records_at = list.saturating_add(5);
    d.slice(records_at, count.saturating_mul(7))?;
    // (new glyph, offset of its box from the list)
    let mut boxes: Vec<(u16, usize)> = Vec::new();
    for i in 0..count {
        let r = records_at + 7 * i;
        let (start, end, clip) = (d.u16(r)?, d.u16(r + 2)?, d.u24(r + 4)?);
        for g in start..=end {
            if boxes.len() >= 2 * MAX_GLYPHS {
                return Err(d.bad("has clip records that overlap"));
            }
            boxes.push((order.map(g)?, clip));
        }
    }
    boxes.sort_by_key(|b| b.0);
    boxes.dedup_by_key(|b| b.0);
    let mut runs: Vec<(u16, u16, usize)> = Vec::new();
    for (g, clip) in boxes {
        match runs.last_mut() {
            Some((_, end, same)) if *same == clip && u32::from(*end) + 1 == u32::from(g) => *end = g,
            _ => runs.push((g, g, clip)),
        }
    }

    if runs.len() == count {
        let mut records = Vec::with_capacity(7 * count);
        for (start, end, clip) in runs {
            put_u16(&mut records, start);
            put_u16(&mut records, end);
            put_u24(&mut records, clip)?;
        }
        out.get_mut(records_at..records_at + records.len()).ok_or_else(|| d.bad("has clip records past its end"))?.copy_from_slice(&records);
        return Ok(());
    }

    // Another number of records: a new list, its boxes copied behind the records.
    let first_box = 5 + 7 * runs.len();
    let mut places: BTreeMap<usize, usize> = BTreeMap::new();
    for (_, _, clip) in &runs {
        places.entry(*clip).or_insert(0);
    }
    let mut copies: Vec<u8> = Vec::new();
    for (clip, place) in &mut places {
        *place = first_box + copies.len();
        let at = list.saturating_add(*clip);
        let len = match d.u8(at)? {
            1 => 9,
            2 => 13,
            f => return Err(d.bad(format!("has a clip box of format {f}"))),
        };
        copies.extend_from_slice(d.slice(at, len)?);
    }
    // An old list that ends the table, with nothing in it but its records and these boxes,
    // makes room for the new one.
    let old_boxes = records_at + 7 * count;
    if places.keys().next().is_some_and(|clip| list + *clip == old_boxes) && old_boxes + copies.len() == d.bytes.len() {
        out.truncate(list);
    }
    let new_at = to_u32(out.len(), "the COLR table")?;
    out.push(d.u8(list)?);
    put_u32(out, to_u32(runs.len(), "the COLR clip records")?);
    for (start, end, clip) in runs {
        put_u16(out, start);
        put_u16(out, end);
        put_u24(out, places.get(&clip).copied().unwrap_or_default())?;
    }
    out.extend(copies);
    out.get_mut(22..26).ok_or_else(|| d.bad("has a short header"))?.copy_from_slice(&new_at.to_be_bytes());
    Ok(())
}

fn put_u24(out: &mut Vec<u8>, v: usize) -> Result<()> {
    if v >= 1 << 24 {
        return Err(crate::TablesError::TooLarge { what: "the COLR clip list", limit: (1 << 24) - 1 });
    }
    out.extend_from_slice(to_u32(v, "the COLR clip list")?.to_be_bytes().get(1..).unwrap_or_default());
    Ok(())
}

/// `VARC` with its coverage and components renumbered; a table without glyph records is kept.
pub(crate) fn varc(table: &[u8], order: &Order) -> Result<Vec<u8>> {
    let mut varc = Varc::parse(table)?;
    let new = |g: u32| u16::try_from(g).ok().and_then(|g| order.map(g).ok());
    let mut kept: Vec<(u16, usize)> = Vec::with_capacity(varc.records.len());
    for (g, i) in &varc.records {
        let g = new(*g).ok_or_else(|| Data::new(*b"VARC", table).bad(format!("has a record for glyph {g}, past the glyph count")))?;
        kept.push((g, *i));
    }
    let mut writer = VarcWriter::new(varc.version);
    writer.add(&mut varc, &kept, &|g| new(g).map(u32::from))?;
    Ok(writer.write()?.unwrap_or_else(|| table.to_vec()))
}

#[cfg(test)]
#[path = "color_tests.rs"]
mod tests;
