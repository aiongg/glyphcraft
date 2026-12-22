//! `MATH`, `BASE` and `JSTF` in a new glyph order.
//!
//! `MATH` and `BASE` are read into write-fonts' owned types, renumbered with the merge code and
//! written again. `JSTF` keeps its layout: the extender glyphs are renumbered and sorted in
//! place, and each list of maximum-justification lookups, which has the layout of a `GPOS`
//! lookup list, goes through the `GPOS` code. A rewritten list takes the place of the old one
//! when it fits there and goes to the end of the table otherwise.

use std::collections::{BTreeMap, BTreeSet};

use read_fonts::{FontData, FontRead};
use write_fonts::from_obj::ToOwnedTable;

use super::be::{Data, put_u16, put_u32, set_u16, to_u16};
use super::tables::Order;
use crate::limits::MAX_LAYOUT_ITEMS;
use crate::merge::base_math::{MathParts, remap_axis};
use crate::sfnt::{Tag, tag_str};
use crate::{Result, TablesError};

const MATH: Tag = *b"MATH";
const BASE: Tag = *b"BASE";
const JSTF: Tag = *b"JSTF";

/// Longest `JSTF` table rewritten.
const MAX_JSTF: usize = 1 << 20;
/// Most different lists of justification lookups one `JSTF` table may have.
const MAX_JSTF_LISTS: usize = 64;
/// Most offsets followed in one `JSTF` table: its subtables may overlap.
const MAX_JSTF_OFFSETS: usize = 1 << 20;

fn read_err(tag: Tag, e: impl std::fmt::Display) -> TablesError {
    TablesError::invalid(format!("the '{}' table cannot be read: {e}", tag_str(tag)))
}

fn write_err(tag: Tag, e: impl std::fmt::Display) -> TablesError {
    TablesError::invalid(format!("the '{}' table cannot be written: {e}", tag_str(tag)))
}

pub(crate) fn math(bytes: &[u8], order: &Order) -> Result<Vec<u8>> {
    crate::layout_budget::check_math(bytes)?;
    let table: write_fonts::tables::math::Math =
        read_fonts::tables::math::Math::read(FontData::new(bytes)).map_err(|e| read_err(MATH, e))?.to_owned_table();
    let mut parts = MathParts::default();
    parts.add(&table, &|g| order.map(g))?;
    write_fonts::dump_table(&parts.finish()?).map_err(|e| write_err(MATH, e))
}

/// `BASE`: the reference glyphs of its format 2 coordinates.
pub(crate) fn base(bytes: &[u8], order: &Order) -> Result<Vec<u8>> {
    crate::layout_budget::check_base(bytes)?;
    let mut table: write_fonts::tables::base::Base =
        read_fonts::tables::base::Base::read(FontData::new(bytes)).map_err(|e| read_err(BASE, e))?.to_owned_table();
    for axis in [table.horiz_axis.as_mut(), table.vert_axis.as_mut()].into_iter().flatten() {
        remap_axis(axis, &|g| order.map(g))?;
    }
    write_fonts::dump_table(&table).map_err(|e| write_err(BASE, e))
}

/// The places in a `JSTF` table where its subtables start, and those that hold glyphs.
#[derive(Default)]
struct Jstf {
    /// The start of every subtable but the lookups themselves.
    starts: BTreeSet<usize>,
    extenders: BTreeSet<usize>,
    priorities: BTreeSet<usize>,
    followed: usize,
}

impl Jstf {
    /// The subtable `field` points at, its offset counted from `base`.
    fn follow(&mut self, d: Data<'_>, base: usize, field: usize) -> Result<Option<usize>> {
        self.followed += 1;
        if self.followed > MAX_JSTF_OFFSETS {
            return Err(TablesError::TooLarge { what: "the offsets of the JSTF table", limit: MAX_JSTF_OFFSETS });
        }
        let offset = usize::from(d.u16(field)?);
        if offset == 0 {
            return Ok(None);
        }
        self.starts.insert(base + offset);
        Ok(Some(base + offset))
    }

    fn read(d: Data<'_>) -> Result<Self> {
        let mut out = Jstf::default();
        let mut scripts = BTreeSet::new();
        for i in 0..usize::from(d.u16(4)?) {
            scripts.extend(out.follow(d, 0, 6 + 6 * i + 4)?);
        }
        let mut languages = BTreeSet::new();
        for script in scripts {
            let extenders = out.follow(d, script, script)?;
            out.extenders.extend(extenders);
            languages.extend(out.follow(d, script, script + 2)?);
            for i in 0..usize::from(d.u16(script + 4)?) {
                languages.extend(out.follow(d, script, script + 6 + 6 * i + 4)?);
            }
        }
        for language in languages {
            for i in 0..usize::from(d.u16(language)?) {
                let priority = out.follow(d, language, language + 2 + 2 * i)?;
                out.priorities.extend(priority);
            }
        }
        for priority in out.priorities.clone() {
            for i in 0..10 {
                out.follow(d, priority, priority + 2 * i)?;
            }
        }
        Ok(out)
    }
}

pub(crate) fn jstf(bytes: &[u8], order: &Order) -> Result<Vec<u8>> {
    if bytes.len() > MAX_JSTF {
        return Err(TablesError::TooLarge { what: "the JSTF table", limit: MAX_JSTF });
    }
    let d = Data::new(JSTF, bytes);
    let parts = Jstf::read(d)?;
    let mut out = bytes.to_vec();
    for at in &parts.extenders {
        let count = usize::from(d.u16(*at)?);
        let mut glyphs = Vec::with_capacity(count);
        for i in 0..count {
            glyphs.push(order.map(d.u16(at + 2 + 2 * i)?)?);
        }
        glyphs.sort_unstable();
        for (i, g) in glyphs.into_iter().enumerate() {
            set_u16(&mut out, at + 2 + 2 * i, g)?;
        }
    }

    // The lookup lists: (priority table, its offset field, the list's place).
    let mut uses: Vec<(usize, usize, usize)> = Vec::new();
    let mut lists: BTreeMap<usize, Vec<u8>> = BTreeMap::new();
    for priority in &parts.priorities {
        // The fifth and the last field: the maximum when shrinking and when extending.
        for field in [priority + 8, priority + 18] {
            let offset = usize::from(d.u16(field)?);
            if offset == 0 {
                continue;
            }
            let at = priority + offset;
            d.u16(at)?;
            uses.push((*priority, field, at));
            lists.entry(at).or_insert_with(|| as_gpos(bytes.get(at..).unwrap_or_default()));
            if lists.len() > MAX_JSTF_LISTS {
                return Err(TablesError::TooLarge { what: "the JSTF lookup lists", limit: MAX_JSTF_LISTS });
            }
        }
    }
    crate::layout_budget::check_gpos_together(lists.values().map(Vec::as_slice), MAX_LAYOUT_ITEMS)?;
    let mut placed: BTreeMap<usize, usize> = BTreeMap::new();
    for (old, gpos) in lists {
        let gpos = super::layout::gpos(&gpos, order)?;
        // Offsets only point forward, so everything the list uses follows it.
        let start = usize::from(Data::new(*b"GPOS", &gpos).u16(8)?);
        let list = gpos.get(start..).ok_or_else(|| d.bad("has a lookup list that cannot be written"))?;
        let room = parts.starts.range(old + 1..).next().copied().unwrap_or(bytes.len()).saturating_sub(old);
        if list.len() <= room {
            out.get_mut(old..old + list.len()).ok_or_else(|| d.bad("has a lookup list past its end"))?.copy_from_slice(list);
            placed.insert(old, old);
        } else {
            if !out.len().is_multiple_of(2) {
                out.push(0);
            }
            placed.insert(old, out.len());
            out.extend_from_slice(list);
        }
    }
    for (priority, field, old) in uses {
        let new = placed.get(&old).copied().unwrap_or(old);
        set_u16(&mut out, field, to_u16(new.saturating_sub(priority), "an offset of the JSTF table")?)?;
    }
    Ok(out)
}

/// The offset fields of a priority table that point at lists of `GSUB` lookup indices, and those of `GPOS` ones.
const JSTF_GSUB_LISTS: [usize; 4] = [0, 2, 10, 12];
const JSTF_GPOS_LISTS: [usize; 4] = [4, 6, 14, 16];

/// `JSTF` after `by` lookups went in before every `GSUB` lookup: the indices of the `GSUB` lookups it turns on and off
/// are raised. A list `GPOS` fields share stays theirs, and the raised one goes to the end of the table.
pub(crate) fn shift_jstf_gsub(bytes: &[u8], by: u16) -> Result<Vec<u8>> {
    if bytes.len() > MAX_JSTF {
        return Err(TablesError::TooLarge { what: "the JSTF table", limit: MAX_JSTF });
    }
    let d = Data::new(JSTF, bytes);
    let parts = Jstf::read(d)?;
    // Where the lists are: the fields that point at each `GSUB` one, as (priority table, field), and the `GPOS` ones.
    let mut lists: BTreeMap<usize, Vec<(usize, usize)>> = BTreeMap::new();
    let mut gpos: BTreeSet<usize> = BTreeSet::new();
    for priority in &parts.priorities {
        for field in JSTF_GSUB_LISTS {
            let offset = usize::from(d.u16(priority + field)?);
            if offset != 0 {
                lists.entry(priority + offset).or_default().push((*priority, priority + field));
            }
        }
        for field in JSTF_GPOS_LISTS {
            let offset = usize::from(d.u16(priority + field)?);
            if offset != 0 {
                gpos.insert(priority + offset);
            }
        }
    }
    let mut out = bytes.to_vec();
    let mut left = MAX_JSTF_OFFSETS;
    for (at, fields) in lists {
        let count = d.u16(at)?;
        left = left
            .checked_sub(usize::from(count))
            .ok_or(TablesError::TooLarge { what: "the lookup indices of the JSTF table", limit: MAX_JSTF_OFFSETS })?;
        let mut place = at;
        if gpos.contains(&at) {
            if !out.len().is_multiple_of(2) {
                out.push(0);
            }
            place = out.len();
            out.extend_from_slice(d.slice(at, 2 + 2 * usize::from(count))?);
            for (priority, field) in fields {
                set_u16(&mut out, field, to_u16(place.saturating_sub(priority), "an offset of the JSTF table")?)?;
            }
        }
        for i in 0..usize::from(count) {
            let index = d.u16(at + 2 + 2 * i)?;
            let raised = index.checked_add(by).ok_or(TablesError::TooLarge { what: "the lookup count", limit: usize::from(u16::MAX) })?;
            set_u16(&mut out, place + 2 + 2 * i, raised)?;
        }
    }
    Ok(out)
}

/// A `GPOS` table without scripts and features whose lookup list is `list`.
fn as_gpos(list: &[u8]) -> Vec<u8> {
    let mut gpos = Vec::with_capacity(14 + list.len());
    put_u32(&mut gpos, 0x0001_0000);
    for offset in [10, 12, 14] {
        put_u16(&mut gpos, offset);
    }
    // An empty script list and an empty feature list.
    put_u32(&mut gpos, 0);
    gpos.extend_from_slice(list);
    gpos
}

#[cfg(test)]
#[path = "math_tests.rs"]
mod tests;
