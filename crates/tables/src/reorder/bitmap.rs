//! `sbix`, `CBLC` with `CBDT`, and `EBLC` with `EBDT` in a new glyph order.

use std::collections::BTreeMap;

use super::be::{Data, put_u32, set_u16, to_u32};
use super::tables::Order;
use crate::sfnt::Tag;
use crate::subset::other::{BitmapIds, MAX_BITMAP_BYTES, MAX_BITMAP_STRIKES, rewrite_bitmaps};
use crate::{Result, TablesError};

/// `sbix`: the bitmaps of each strike in the new order. A `dupe` or `flip` record keeps naming
/// the same glyph. Strikes stay in their order, and a strike listed twice stays shared.
pub(crate) fn sbix(table: &[u8], order: &Order) -> Result<Vec<u8>> {
    let d = Data::new(*b"sbix", table);
    let count = d.u32_usize(4)?;
    d.slice(8, count.saturating_mul(4))?;
    let mut listed = Vec::with_capacity(count);
    for s in 0..count {
        listed.push(d.u32_usize(8 + 4 * s)?);
    }
    // Old place of a strike → its new place.
    let mut places: BTreeMap<usize, usize> = listed.iter().map(|at| (*at, 0)).collect();
    if places.len() > MAX_BITMAP_STRIKES {
        return Err(TablesError::TooLarge { what: "the sbix strikes", limit: MAX_BITMAP_STRIKES });
    }
    let first = 8 + 4 * count;
    let mut strikes: Vec<u8> = Vec::new();
    for (at, place) in &mut places {
        *place = first + strikes.len();
        strike(d, *at, order, &mut strikes)?;
    }
    let mut out = d.slice(0, 8)?.to_vec();
    for at in &listed {
        put_u32(&mut out, to_u32(places.get(at).copied().unwrap_or_default(), "the sbix table")?);
    }
    out.extend(strikes);
    Ok(out)
}

/// Appends the strike at `at` to `out`.
fn strike(d: Data<'_>, at: usize, order: &Order, out: &mut Vec<u8>) -> Result<()> {
    let n = order.len();
    out.extend_from_slice(d.slice(at, 4)?);
    let mut offset = 4 + 4 * (n + 1);
    let mut data: Vec<u8> = Vec::new();
    for old in &order.new_to_old {
        put_u32(out, to_u32(offset, "an sbix strike")?);
        let g = usize::from(*old);
        let (start, end) = (d.u32_usize(at + 4 + 4 * g)?, d.u32_usize(at + 8 + 4 * g)?);
        let len = end.checked_sub(start).ok_or_else(|| d.bad("has decreasing glyph data offsets"))?;
        // Strikes may overlap, so the limit covers all of them.
        if out.len().saturating_add(data.len()).saturating_add(len) > MAX_BITMAP_BYTES {
            return Err(TablesError::TooLarge { what: "the sbix bitmaps", limit: MAX_BITMAP_BYTES });
        }
        let placed = data.len();
        data.extend_from_slice(d.slice(at.saturating_add(start), len)?);
        if matches!(data.get(placed + 4..placed + 8), Some(b"dupe" | b"flip")) {
            let named = Data::new(d.tag, data.get(placed..).unwrap_or_default()).u16(8)?;
            set_u16(&mut data, placed + 8, order.map(named)?)?;
        }
        offset += len;
    }
    put_u32(out, to_u32(offset, "an sbix strike")?);
    out.extend(data);
    Ok(())
}

/// The location table `loc` and data table `data`, their index subtables rebuilt for the new
/// order. Bitmaps of glyph ids past the glyph count go.
pub(crate) fn located(loc_tag: Tag, loc: &[u8], data_tag: Tag, data: &[u8], order: &Order) -> Result<(Vec<u8>, Vec<u8>)> {
    let new = |g: u32| -> Result<Option<u16>> { Ok(usize::try_from(g).ok().and_then(|g| order.old_to_new.get(g).copied())) };
    rewrite_bitmaps(&BitmapIds { kept: &new, component: &new }, loc_tag, loc, data_tag, data)
}

#[cfg(test)]
#[path = "bitmap_tests.rs"]
mod tests;
