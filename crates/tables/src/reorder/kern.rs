//! `kern` in a new glyph order: the OpenType table (version 0, subtable formats 0 and 2) and
//! the Apple one (version 1, formats 0 to 3).
//!
//! The pairs of format 0 are renumbered and sorted. The other formats give each glyph a class,
//! in a table that covers one range of glyph ids. The new class table takes the place of the
//! old one when it fits there and goes to the end of the subtable otherwise; nothing else moves,
//! since other offsets of the subtable count from its start.

use super::be::{Data, put_u16, set_u16, to_u16, to_u32};
use super::tables::Order;
use crate::{Result, TablesError};

pub(crate) fn kern(table: &[u8], order: &Order) -> Result<Vec<u8>> {
    let d = Data::new(*b"kern", table);
    let apple = match d.u16(0)? {
        0 => false,
        1 => true,
        v => return Err(TablesError::Unsupported(format!("a kern table of version {v}"))),
    };
    // The length of a subtable header, and the first subtable.
    let (count, header, mut at) = if apple { (d.u32_usize(4)?, 8, 8) } else { (usize::from(d.u16(2)?), 6, 4) };
    let mut out = d.slice(0, at)?.to_vec();
    for i in 0..count {
        let (format, stored) = if apple { (d.u8(at + 5)?, d.u32_usize(at)?) } else { (d.u8(at + 4)?, usize::from(d.u16(at + 2)?)) };
        if format == 0 {
            // The 16-bit length wraps for large subtables, so the pair count decides the size.
            let used = header + 8 + 6 * usize::from(d.u16(at + header)?);
            let len = if apple { stored.max(used) } else { used };
            pairs(Data::new(d.tag, d.slice(at, len)?), header, order, &mut out)?;
            at += len;
            continue;
        }
        // The last subtable of an OpenType table may be longer than its 16-bit length says.
        let last = !apple && i + 1 == count;
        let len = if last { table.len().saturating_sub(at) } else { stored };
        if len < header {
            return Err(d.bad("has a subtable shorter than its header"));
        }
        let sub = Data::new(d.tag, d.slice(at, len)?);
        let mut new = match (format, apple) {
            (1, true) => contextual(sub, header, order)?,
            (2, _) => classes(sub, header, order)?,
            (3, true) => indexed(sub, header, order)?,
            (f, _) => return Err(TablesError::Unsupported(format!("a kern subtable of format {f}"))),
        };
        if apple {
            let length = to_u32(new.len(), "a kern subtable")?;
            new.get_mut(0..4).ok_or_else(|| d.bad("has a short subtable"))?.copy_from_slice(&length.to_be_bytes());
        } else {
            let length = if last { (new.len() & 0xFFFF) as u16 } else { to_u16(new.len(), "a kern subtable")? };
            set_u16(&mut new, 2, length)?;
        }
        out.extend(new);
        at += len;
    }
    Ok(out)
}

/// Format 0: pairs sorted by their new glyph ids.
fn pairs(sub: Data<'_>, header: usize, order: &Order, out: &mut Vec<u8>) -> Result<()> {
    let first = header + 8;
    let count = usize::from(sub.u16(header)?);
    let mut list = Vec::with_capacity(count);
    for p in 0..count {
        let at = first + 6 * p;
        list.push(((order.map(sub.u16(at)?)?, order.map(sub.u16(at + 2)?)?), sub.u16(at + 4)?));
    }
    list.sort_unstable_by_key(|(pair, _)| *pair);
    out.extend_from_slice(sub.slice(0, first)?);
    for ((left, right), value) in list {
        put_u16(out, left);
        put_u16(out, right);
        put_u16(out, value);
    }
    out.extend_from_slice(sub.bytes.get(first + 6 * count..).unwrap_or_default());
    Ok(())
}

/// How a class table stores its values.
#[derive(Clone, Copy)]
enum Width {
    Byte,
    Word,
}

impl Width {
    fn size(self) -> usize {
        match self {
            Width::Byte => 1,
            Width::Word => 2,
        }
    }
}

/// Format 1, a state table with byte classes: a glyph outside the class table has class 1
/// (out of bounds).
fn contextual(sub: Data<'_>, header: usize, order: &Order) -> Result<Vec<u8>> {
    let mut out = sub.bytes.to_vec();
    class_table(sub, header, header + 2, Width::Byte, 1, order, &mut out)?;
    Ok(out)
}

/// Format 2, a two-dimensional array: the left classes are stored as the offset of their row
/// and the right ones as the offset within a row, so class 0 is the offset of the array on the
/// left and 0 on the right.
fn classes(sub: Data<'_>, header: usize, order: &Order) -> Result<Vec<u8>> {
    let mut out = sub.bytes.to_vec();
    let array = sub.u16(header + 6)?;
    class_table(sub, 0, header + 2, Width::Word, array, order, &mut out)?;
    class_table(sub, 0, header + 4, Width::Word, 0, order, &mut out)?;
    Ok(out)
}

/// Format 3: a class per glyph on each side.
fn indexed(sub: Data<'_>, header: usize, order: &Order) -> Result<Vec<u8>> {
    let mut out = sub.bytes.to_vec();
    let covered = usize::from(sub.u16(header)?);
    let left = header + 6 + 2 * usize::from(sub.u8(header + 2)?);
    for at in [left, left + covered] {
        let old = sub.slice(at, covered)?;
        let new = out.get_mut(at..at + covered).ok_or_else(|| sub.bad("has a short subtable"))?;
        // Entries past the glyph count stay.
        for (slot, g) in new.iter_mut().zip(&order.new_to_old) {
            *slot = *old.get(usize::from(*g)).ok_or_else(|| {
                TablesError::Unsupported(format!(
                    "a kern subtable of format 3 for the first {covered} glyphs only, when the order moves others there"
                ))
            })?;
        }
    }
    Ok(out)
}

/// Rewrites the class table whose 16-bit offset from `base` is at `field`: first glyph, glyph
/// count and a class per glyph. The new range spans the listed glyphs, and the glyphs between
/// them that the old range did not hold get `unlisted`, the class of a glyph outside the range.
fn class_table(sub: Data<'_>, base: usize, field: usize, width: Width, unlisted: u16, order: &Order, out: &mut Vec<u8>) -> Result<()> {
    let at = base + usize::from(sub.u16(field)?);
    let (first, count) = (usize::from(sub.u16(at)?), usize::from(sub.u16(at + 2)?));
    let mut listed: Vec<(usize, u16)> = Vec::with_capacity(count);
    for i in 0..count {
        let class = match width {
            Width::Byte => u16::from(sub.u8(at + 4 + i)?),
            Width::Word => sub.u16(at + 4 + 2 * i)?,
        };
        // A range may run past the last glyph.
        if let Some(new) = order.old_to_new.get(first + i) {
            listed.push((usize::from(*new), class));
        }
    }
    let (Some(start), Some(end)) = (listed.iter().map(|l| l.0).min(), listed.iter().map(|l| l.0).max()) else { return Ok(()) };
    let mut values = vec![unlisted; end - start + 1];
    for (g, class) in listed {
        if let Some(slot) = g.checked_sub(start).and_then(|i| values.get_mut(i)) {
            *slot = class;
        }
    }
    let mut new = Vec::with_capacity(4 + width.size() * values.len());
    put_u16(&mut new, to_u16(start, "a glyph id")?);
    put_u16(&mut new, to_u16(values.len(), "a kern class table")?);
    for v in values {
        match width {
            Width::Byte => new.push(v as u8),
            Width::Word => put_u16(&mut new, v),
        }
    }

    let old_end = at + 4 + width.size() * count;
    if at + new.len() <= old_end {
        out.get_mut(at..at + new.len()).ok_or_else(|| sub.bad("has a class table past its end"))?.copy_from_slice(&new);
        return Ok(());
    }
    // A class table that ends the subtable makes room for the longer one.
    if old_end == out.len() {
        out.truncate(at);
    }
    while !out.len().is_multiple_of(2) {
        out.push(0);
    }
    let place = to_u16(out.len().saturating_sub(base), "the offset of a kern class table")?;
    set_u16(out, field, place)?;
    out.extend(new);
    // Subtables start at even offsets.
    if !out.len().is_multiple_of(2) {
        out.push(0);
    }
    Ok(())
}

#[cfg(test)]
#[path = "kern_tests.rs"]
mod tests;
