//! The `raw` text view of `cmap`, `hmtx`, `vmtx`, `loca`, `VORG`, `kern` and `BASE`: the stored
//! structure of the table, as AFDKO spot prints it (`spot -t TAG` for the first four, whose
//! default level 4 is the structure dump; `spot -t TAG=3` for VORG and kern, whose level 4 is a
//! named view of this crate; BASE prints its level 4, the `list` view, because spot prints nothing
//! for it below level 4). Ported from AFDKO `c/spot` (`cmap.c`, `hmtx.c`, `vmtx.c`, `loca.c`,
//! `VORG.c`; Apache-2.0, Copyright 2014 Adobe Systems Incorporated).
//!
//! | Table | spot level | Prints |
//! |---|---|---|
//! | cmap | 4 | the encoding records and every subtable's fields and arrays (formats 0, 2, 4, 6, 12, 14) |
//! | hmtx, vmtx | 4 | the long metrics, then the extra side bearings |
//! | loca | 4 | the offsets, with the byte offset of each short one |
//! | VORG | 3 | the vertical origins by index (no header, no names) |
//! | kern | 3 | the `indices` listing ([`super::spot_kern`]) |
//! | BASE | 4 | the `list` listing ([`super::spot_base`]); `BASE.c` prints nothing below level 4 |
//!
//! Where spot reads past the data it was given, the listing fails with the table's cut-short
//! error. Subtable formats spot cannot read (1, 3, 8, 10, 13 …) are an error, as spot's fatal
//! message is.

use super::spot::{Names, cut, header, u8_at, u16_at, u32_at};
use super::{Out, ViewOptions};
use crate::sfnt::{SfntFont, Tag};
use crate::{Result, TablesError};

/// The raw listing of `tag`; `None` for tags this module does not cover.
pub(super) fn raw(font: &SfntFont, tag: Tag, options: &ViewOptions) -> Result<Option<String>> {
    if !matches!(&tag, b"cmap" | b"hmtx" | b"vmtx" | b"loca" | b"VORG" | b"kern" | b"BASE") {
        return Ok(None);
    }
    let data = font.get(tag).ok_or_else(|| TablesError::MissingTable(crate::sfnt::tag_str(tag)))?;
    let offset = options.table_offsets.iter().find(|(t, _)| *t == tag).map_or(0, |(_, o)| *o);
    let mut out = Out::new();
    match &tag {
        b"cmap" => cmap(data, offset, options.cmap_subtable, &mut out)?,
        b"hmtx" => metrics(font, data, offset, true, &mut out)?,
        b"vmtx" => metrics(font, data, offset, false, &mut out)?,
        b"loca" => loca(font, offset, &mut out)?,
        b"VORG" => vorg(data, &mut out)?,
        b"kern" => super::spot_kern::kern(data, 3, offset, &Names::new(font), &mut out)?,
        _ => super::spot_base::base(data, 4, offset, &mut out)?,
    }
    Ok(Some(out.text))
}

fn table_of(font: &SfntFont, tag: Tag) -> Result<&[u8]> {
    font.get(tag).ok_or_else(|| TablesError::MissingTable(crate::sfnt::tag_str(tag)))
}

// ── cmap ─────────────────────────────────────────────────────────────────────────────────────────

/// `[desc]` after a language id, as spot's `descLang(1, …)` writes it.
fn language_line(out: &mut Out, pad: &str, platform: u16, language: u32) -> Result<()> {
    out.line(&format!("languageId{pad}={language} [{}]", super::spot_desc::language(true, platform, language as u16)))
}

/// Checks that `count` records of `size` bytes fit between `at` and the end of the table.
fn fits(d: &[u8], at: usize, count: usize, size: usize) -> Result<()> {
    let end = count.saturating_mul(size).saturating_add(at);
    if end > d.len() { Err(cut("cmap")) } else { Ok(()) }
}

fn array(out: &mut Out, title: &str, items: impl Iterator<Item = Result<String>>) -> Result<()> {
    out.line(title)?;
    for item in items {
        out.push(&item?)?;
    }
    out.line("")
}

fn cmap(d: &[u8], offset: u32, selected: Option<usize>, out: &mut Out) -> Result<()> {
    out.line(&header("cmap", offset))?;
    out.line(&format!("version   ={:04x}", u16_at(d, 0, "cmap")?))?;
    let n = usize::from(u16_at(d, 2, "cmap")?);
    out.line(&format!("nEncodings={n:04x}"))?;
    let mut records = Vec::with_capacity(n);
    for i in 0..n {
        let at = 4 + 8 * i;
        records.push((u16_at(d, at, "cmap")?, u16_at(d, at + 2, "cmap")?, u32_at(d, at + 4, "cmap")?));
    }
    let chosen = |i: usize| selected.is_none_or(|s| s == i);
    for (i, (platform, script, off)) in records.iter().enumerate().filter(|(i, _)| chosen(*i)) {
        out.line(&format!("--- encoding[{i}]"))?;
        out.line(&format!("platformId={platform} [{}]", super::spot_desc::platform(*platform)))?;
        out.line(&format!("scriptId  ={script} [{}]", super::spot_desc::script(*platform, *script)))?;
        out.line(&format!("offset    ={off:08x}"))?;
    }
    for (_, (platform, _, off)) in records.iter().enumerate().filter(|(i, _)| chosen(*i)) {
        out.line(&format!("--- mapping[{off:08x}]"))?;
        let at = *off as usize;
        match u16_at(d, at, "cmap")? {
            0 => format0(d, at, *platform, out)?,
            2 => format2(d, at, *platform, out)?,
            4 => format4(d, at, *platform, out)?,
            6 => format6(d, at, *platform, out)?,
            12 => format12(d, at, *platform, out)?,
            14 => format14(d, at, out)?,
            other => return Err(TablesError::invalid(format!("the 'cmap' table has a subtable of unsupported format {other}"))),
        }
    }
    Ok(())
}

fn format0(d: &[u8], at: usize, platform: u16, out: &mut Out) -> Result<()> {
    out.line("format    =0")?;
    out.line(&format!("length    ={:04x}", u16_at(d, at + 2, "cmap")?))?;
    language_line(out, "", platform, u32::from(u16_at(d, at + 4, "cmap")?))?;
    array(out, "--- glyphId[code]=glyphId", (0..256).map(|i| Ok(format!("[{i}]={} ", u8_at(d, at + 6 + i, "cmap")?))))
}

fn format2(d: &[u8], at: usize, platform: u16, out: &mut Out) -> Result<()> {
    let length = usize::from(u16_at(d, at + 2, "cmap")?);
    out.line("format       =2")?;
    out.line(&format!("length       ={length:04x}"))?;
    language_line(out, "   ", platform, u32::from(u16_at(d, at + 4, "cmap")?))?;
    let keys = (0..256).map(|i| u16_at(d, at + 6 + 2 * i, "cmap")).collect::<Result<Vec<_>>>()?;
    let segments = keys.iter().map(|k| usize::from(k / 8)).max().unwrap_or(0) + 1;
    array(out, "--- segmentKeys[index]=key", keys.iter().enumerate().map(|(i, k)| Ok(format!("[{i}]={k} "))))?;
    let first = at + 518;
    array(
        out,
        "--- segment[index]={code,count,delta,offset}",
        (0..segments).map(|i| {
            let s = first + 8 * i;
            Ok(format!(
                "[{i}]={{{},{},{},{:04x}}} ",
                u16_at(d, s, "cmap")?,
                u16_at(d, s + 2, "cmap")?,
                u16_at(d, s + 4, "cmap")? as i16,
                u16_at(d, s + 6, "cmap")?
            ))
        }),
    )?;
    // spot sizes the glyph array from the subtable length.
    let glyphs = length.saturating_sub(518 + 8 * segments) / 2;
    let base = first + 8 * segments;
    array(out, "--- glyphId[index]=code", (0..glyphs).map(|i| Ok(format!("[{i}]={} ", u16_at(d, base + 2 * i, "cmap")?))))
}

fn format4(d: &[u8], at: usize, platform: u16, out: &mut Out) -> Result<()> {
    let length = usize::from(u16_at(d, at + 2, "cmap")?);
    out.line("format       =4")?;
    out.line(&format!("length       ={length:04x}"))?;
    language_line(out, "   ", platform, u32::from(u16_at(d, at + 4, "cmap")?))?;
    let count_x2 = u16_at(d, at + 6, "cmap")?;
    out.line(&format!("segCountX2   ={count_x2}"))?;
    out.line(&format!("searchRange  ={}", u16_at(d, at + 8, "cmap")?))?;
    out.line(&format!("entrySelector={}", u16_at(d, at + 10, "cmap")?))?;
    out.line(&format!("rangeShift   ={}", u16_at(d, at + 12, "cmap")?))?;
    let segments = usize::from(count_x2 / 2);
    let ends = at + 14;
    let starts = ends + 2 * segments + 2;
    let deltas = starts + 2 * segments;
    let ranges = deltas + 2 * segments;
    let words = |from: usize, shape: fn(u16) -> String| move |i: usize| u16_at(d, from + 2 * i, "cmap").map(|v| format!("[{i}]={} ", shape(v)));
    array(out, "--- endCode[index]=code", (0..segments).map(words(ends, |v| v.to_string())))?;
    out.line(&format!("password={}", u16_at(d, ends + 2 * segments, "cmap")?))?;
    array(out, "--- startCode[index]=code", (0..segments).map(words(starts, |v| v.to_string())))?;
    array(out, "--- idDelta[index]=code", (0..segments).map(words(deltas, |v| (v as i16).to_string())))?;
    array(out, "--- idRangeOffset[index]=code", (0..segments).map(words(ranges, |v| format!("{v:04x}"))))?;
    let glyphs = length.saturating_sub(16 + 8 * segments) / 2;
    array(out, "--- glyphId[index]=glyphId", (0..glyphs).map(words(ranges + 2 * segments, |v| v.to_string())))
}

fn format6(d: &[u8], at: usize, platform: u16, out: &mut Out) -> Result<()> {
    out.line("format    =6")?;
    out.line(&format!("length    ={:04x}", u16_at(d, at + 2, "cmap")?))?;
    language_line(out, "", platform, u32::from(u16_at(d, at + 4, "cmap")?))?;
    out.line(&format!("firstCode ={}", u16_at(d, at + 6, "cmap")?))?;
    let count = usize::from(u16_at(d, at + 8, "cmap")?);
    out.line(&format!("entryCount={count}"))?;
    array(out, "--- glyphId[code]=glyphId", (0..count).map(|i| Ok(format!("[{i}]={} ", u16_at(d, at + 10 + 2 * i, "cmap")?))))
}

fn format12(d: &[u8], at: usize, platform: u16, out: &mut Out) -> Result<()> {
    out.line("format    =12")?;
    out.line(&format!("length    ={:04x}", u32_at(d, at + 4, "cmap")?))?;
    language_line(out, "", platform, u32_at(d, at + 8, "cmap")?)?;
    let groups = u32_at(d, at + 12, "cmap")? as usize;
    out.line(&format!("nGroups={groups}"))?;
    fits(d, at + 16, groups, 12)?;
    array(
        out,
        "--- Group[index]={startCharCode,endCharCode,startGlyphID}  ",
        (0..groups).map(|i| {
            let g = at + 16 + 12 * i;
            Ok(format!("[{i}]={{{},{},{}}} ", u32_at(d, g, "cmap")?, u32_at(d, g + 4, "cmap")?, u32_at(d, g + 8, "cmap")?))
        }),
    )
}

fn u24_at(d: &[u8], at: usize) -> Result<u32> {
    Ok((u32::from(u8_at(d, at, "cmap")?) << 16) | u32::from(u16_at(d, at + 1, "cmap")?))
}

fn format14(d: &[u8], at: usize, out: &mut Out) -> Result<()> {
    out.line("format    =14")?;
    out.line(&format!("length    ={:04x}", u32_at(d, at + 2, "cmap")?))?;
    let n = u32_at(d, at + 6, "cmap")? as usize;
    out.line(&format!("number Variation Sequence Records   ={n} "))?;
    fits(d, at + 10, n, 11)?;
    out.line("---UVS Record [ndex]={uvs, default UVS Table Offset  non-default UVS Table Offset}  ")?;
    let mut records = Vec::with_capacity(n);
    for i in 0..n {
        let r = at + 10 + 11 * i;
        let record = (u24_at(d, r)?, u32_at(d, r + 3, "cmap")?, u32_at(d, r + 7, "cmap")?);
        out.line(&format!("[{i}]={{{:04x},{:04x},{:04x}}} ", record.0, record.1, record.2))?;
        records.push(record);
    }
    out.line("")?;
    for (i, (_, default, extended)) in records.iter().enumerate() {
        out.line(&format!("---UVS Record [{i}]"))?;
        // Offsets count from the start of the subtable; 0 means the list is absent.
        let list = |offset: u32, size: usize| -> Result<(usize, usize)> {
            if offset == 0 {
                return Ok((0, 0));
            }
            let start = at.saturating_add(offset as usize);
            let count = u32_at(d, start, "cmap")? as usize;
            fits(d, start + 4, count, size)?;
            Ok((start + 4, count))
        };
        let (first, count) = list(*default, 4)?;
        out.line(&format!("   Default entry offset [{default:04x}] numEntries {count}.  Default UVS Entry[index] = {{uv, additonal UV count}}"))?;
        for j in 0..count {
            let e = first + 4 * j;
            out.push(&format!("   [{j}]={{{:04x},{}}} ", u24_at(d, e)?, u8_at(d, e + 3, "cmap")?))?;
        }
        if count != 0 {
            out.line("")?;
            out.line("")?;
        }
        let (first, count) = list(*extended, 5)?;
        out.line(&format!("   Extended entry offset [{extended:04x}] numEntries {count}.  Extended UVS Entry[index] = {{uv, glyphID}}"))?;
        for j in 0..count {
            let e = first + 5 * j;
            out.push(&format!("   [{j}]={{{:04x},{}}} ", u24_at(d, e)?, u16_at(d, e + 3, "cmap")?))?;
        }
        if count != 0 {
            out.line("")?;
        }
        out.line("")?;
    }
    out.line("")
}

// ── hmtx and vmtx ────────────────────────────────────────────────────────────────────────────────

/// The metrics tables: `hmtx` with `hhea`, or `vmtx` with `vhea`. spot reads the glyph count
/// from `maxp` and refuses the table without a `head`.
fn metrics(font: &SfntFont, d: &[u8], offset: u32, horizontal: bool, out: &mut Out) -> Result<()> {
    let (tag, head, what) = if horizontal {
        (*b"hhea", "hmtx", "hMetrics[index]={advanceWidth,lsb}")
    } else {
        (*b"vhea", "vmtx", "vMetrics[index]={advanceHeight,topSideBearing}")
    };
    let long = usize::from(u16_at(table_of(font, tag)?, 34, &crate::sfnt::tag_str(tag))?);
    u16_at(table_of(font, *b"head")?, 18, "head")?;
    let mut glyphs = crate::ttx::num_glyphs(font)?;
    if horizontal && glyphs < long {
        // spot's own repair for a subsetted font whose hmtx kept all its entries, and its
        // warning, which it writes while reading the table.
        out.line("spot [Warning]: ifont data is inconsistent - there are more nLongHorMetrics in hmtx table than there are glyphs.")?;
        let spare = (d.len() as u64).wrapping_sub(4 * long as u64) as u16;
        glyphs = if spare > 0 { long + usize::from(spare) / 2 } else { long } & 0xFFFF;
    }
    out.line(&header(head, offset))?;
    let side = if horizontal { "leftSideBearing" } else { "topSideBearing" };
    out.line(&format!("--- {what}"))?;
    // With one long metric or none spot reads a single pair and the side bearings follow it.
    let bearings_at = 4 * long.max(1);
    for i in 0..long {
        let at = 4 * i;
        out.push(&format!("[{i}]={{{},{}}} ", u16_at(d, at, head)?, u16_at(d, at + 2, head)? as i16))?;
    }
    out.line("")?;
    let extra = glyphs.saturating_sub(long);
    if extra > 0 {
        out.line(&format!("--- {side}[index]=value"))?;
        for i in 0..extra {
            out.push(&format!("[{i}]={} ", u16_at(d, bearings_at + 2 * i, head)? as i16))?;
        }
        out.line("")?;
    }
    Ok(())
}

// ── loca ─────────────────────────────────────────────────────────────────────────────────────────

fn loca(font: &SfntFont, offset: u32, out: &mut Out) -> Result<()> {
    let d = table_of(font, *b"loca")?;
    let format = u16_at(table_of(font, *b"head")?, 50, "head")? as i16;
    let count = crate::ttx::num_glyphs(font)? + 1;
    out.line(&header("loca", offset))?;
    match format {
        0 => {
            out.line("--- offsets[index]=short (byte offset)")?;
            for i in 0..count {
                let v = u16_at(d, 2 * i, "loca")?;
                out.push(&format!("[{i}]={v:04x} ({:08x}) ", u32::from(v) * 2))?;
            }
            out.line("")
        }
        1 => {
            out.line("--- offsets[index]=long")?;
            for i in 0..count {
                out.push(&format!("[{i}]={:08x} ", u32_at(d, 4 * i, "loca")?))?;
            }
            out.line("")
        }
        // spot warns about the format and prints the header alone.
        _ => Ok(()),
    }
}

// ── VORG ─────────────────────────────────────────────────────────────────────────────────────────

fn vorg(d: &[u8], out: &mut Out) -> Result<()> {
    let n = usize::from(u16_at(d, 6, "VORG")?);
    out.line("--- vertOriginYMetrics[index]=(glyphIndex,vertOriginY)")?;
    for i in 0..n {
        let gid = u16_at(d, 8 + 4 * i, "VORG")?;
        let y = u16_at(d, 10 + 4 * i, "VORG")? as i16;
        out.line(&format!("[{i}]=({gid},{y}) "))?;
    }
    out.line("")
}
