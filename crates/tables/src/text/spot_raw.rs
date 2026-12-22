//! The `raw` text view of `GDEF` and `glyf`, as AFDKO spot prints them: `spot -t GDEF` (its
//! default level 4 prints the stored structure with glyph names) and `spot -t glyf=3`. Ported
//! from AFDKO `c/spot` (`GDEF.c`, `glyf.c`, `tto.c`; Apache-2.0, Copyright 2014 Adobe Systems
//! Incorporated).
//!
//! | Table | spot level | Prints |
//! |---|---|---|
//! | GDEF | 4 | the header offsets, the glyph class definition, the attachment point list, the ligature caret list, the mark attachment classes and the mark glyph sets |
//! | glyf | 3 | for each glyph its header and, for a simple glyph, the contour ends, flags and coordinates, for a composite its components |
//!
//! `glyf` stops at level 3 because spot's level 4 adds a disassembly of the TrueType
//! instructions, which this crate does not write. Where spot reads past the data it was given,
//! the listing fails with the table's cut-short error. Counts are bounded by the data: every
//! item read takes at least one byte of the table, and the text by the cap of [`Out`].

use super::spot::{Names, cut, header, u8_at, u16_at};
use super::spot_tto::Tto;
use super::{Out, ViewOptions};
use crate::sfnt::SfntFont;
use crate::{Result, TablesError};

const GDEF: &str = "GDEF";

/// The raw listing of `tag`; `None` for tags this module does not cover.
pub(super) fn raw(font: &SfntFont, tag: crate::sfnt::Tag, options: &ViewOptions) -> Result<Option<String>> {
    if !matches!(&tag, b"GDEF" | b"glyf") {
        return Ok(None);
    }
    let data = font.get(tag).ok_or_else(|| TablesError::MissingTable(crate::sfnt::tag_str(tag)))?;
    let offset = options.table_offsets.iter().find(|(t, _)| *t == tag).map_or(0, |(_, o)| *o);
    let mut out = Out::new();
    match &tag {
        b"GDEF" => gdef(font, data, offset, &mut out)?,
        _ => glyf(font, data, offset, &options.glyphs, &mut out)?,
    }
    Ok(Some(out.text))
}

// ── GDEF ─────────────────────────────────────────────────────────────────────────────────────────

/// `GDEF`: spot's `GDEFDump` at level 4.
pub(super) fn gdef(font: &SfntFont, d: &[u8], offset: u32, out: &mut Out) -> Result<()> {
    let names = Names::new(font);
    let mut t = Tto { d, what: GDEF, names: Some(&names), out };
    let version = t.u32(0)?;
    let class_def = t.u16(4)?;
    let attach_list = t.u16(6)?;
    let lig_caret_list = t.u16(8)?;
    let mark_attach_raw = t.u16(10)?;
    let mark_sets = if version >= 0x0001_0002 { t.u16(12)? } else { 0 };
    // Some old tables have no MarkAttachClassDef entry; then one of the other offsets is 0x0a.
    let has_mark_attach = class_def != 0x0a && attach_list != 0x0a && lig_caret_list != 0x0a && mark_attach_raw != 0;
    let mark_attach = if has_mark_attach { mark_attach_raw } else { 0 };

    t.line(&header(GDEF, offset))?;
    t.line(&format!("Version    ={}.{} ({version:08x})", version >> 16, (version >> 12) & 0xf))?;
    t.line(&format!("GlyphClassDef ={class_def:04x}"))?;
    t.line(&format!("AttachList={attach_list:04x}"))?;
    t.line(&format!("LigCaretList ={lig_caret_list:04x}"))?;
    t.line(&format!("MarkAttachClassDef ={mark_attach:04x}"))?;
    if version >= 0x0001_0002 {
        t.line(&format!("MarkGlyphSetsDef ={mark_sets:04x}"))?;
    }

    t.line("\n\t# Glyph Class Definitions")?;
    if class_def != 0 {
        t.class_def(0, class_def)?;
    }
    if attach_list != 0 {
        t.line("\n\t# AttachList Definitions")?;
        attach(&mut t, attach_list)?;
    }
    if lig_caret_list != 0 {
        t.line("\n\t# Ligature Caret List Definitions")?;
        lig_carets(&mut t, lig_caret_list)?;
    }
    if mark_attach != 0 {
        t.line("\n\t# Mark Attach Class Definitions")?;
        t.class_def(0, mark_attach)?;
    }
    if mark_sets != 0 {
        t.line("\n\t# Mark Glyph Sets Definitions")?;
        mark_glyph_sets(&mut t, mark_sets)?;
    }
    Ok(())
}

/// The attachment point list: one block per covered glyph.
fn attach(t: &mut Tto, offset: u16) -> Result<()> {
    let base = usize::from(offset);
    let coverage = t.u16(base)?;
    let count = usize::from(t.u16(base + 2)?);
    t.line(&format!("--- AttachList ({offset:04x})"))?;
    t.line(&format!("GlyphCount={count}"))?;
    t.coverage(base, coverage)?;
    let glyphs = t.coverage_glyphs(base + usize::from(coverage))?;
    t.line("--- AttachPoint[index]=offset")?;
    t.offsets(base + 4, count)?;
    for i in 0..count {
        let point_offset = t.u16(base + 4 + 2 * i)?;
        let at = base + usize::from(point_offset);
        let points = usize::from(t.u16(at)?);
        // spot indexes the coverage list without a bound; a glyph past its end has no name.
        let name = glyphs.get(i).map_or_else(|| "undefined".to_string(), |g| t.glyph_name(u32::from(*g)));
        t.line(&format!("--- AttachPoint index [{i}] offset [{point_offset:04x}]"))?;
        t.line(&format!("PointCount={points}"))?;
        t.line(&format!("Glyph name ({name})"))?;
        t.push("Attachment points= ")?;
        for j in 0..points {
            let p = t.u16(at + 2 + 2 * j)?;
            t.push(&format!("{p} "))?;
        }
        t.line("")?;
    }
    t.line("")
}

/// The ligature caret list: the caret values of each covered ligature glyph.
fn lig_carets(t: &mut Tto, offset: u16) -> Result<()> {
    let base = usize::from(offset);
    let coverage = t.u16(base)?;
    let count = usize::from(t.u16(base + 2)?);
    t.line(&format!("--- LigCaretList ({offset:04x})"))?;
    t.line(&format!("LigGlyphCount={count}"))?;
    t.coverage(base, coverage)?;
    let glyphs = t.coverage_glyphs(base + usize::from(coverage))?;
    t.line("--- LigCaretList[index]=offset")?;
    t.offsets(base + 4, count)?;
    for i in 0..count {
        let lig_offset = t.u16(base + 4 + 2 * i)?;
        let lig = base + usize::from(lig_offset);
        let carets = usize::from(t.u16(lig)?);
        let name = glyphs.get(i).map_or_else(|| "undefined".to_string(), |g| t.glyph_name(u32::from(*g)));
        t.line(&format!("--- LigGlyph index [{i}] offset ({lig_offset:04x})"))?;
        t.line(&format!("CaretCount={carets}"))?;
        t.line(&format!("LigGlyph name ({name})"))?;
        for j in 0..carets {
            let value_offset = t.u16(lig + 2 + 2 * j)?;
            let at = lig + usize::from(value_offset);
            let format = t.u16(at)?;
            let coordinate = t.u16(at + 2)?;
            t.line(&format!("--- CaretValue  Table index [{j}] offset [{value_offset:04x}]"))?;
            t.line(&format!("CaretValueFormat   ={format}"))?;
            if format == 1 || format == 3 {
                t.line(&format!("Coordinate   ={coordinate}"))?;
                if format == 3 {
                    let device = t.u16(at + 4)?;
                    device_table(t, at + usize::from(device), device)?;
                }
            } else {
                t.line(&format!("IdCaretValue   ={coordinate}"))?;
            }
        }
        t.line("")?;
    }
    t.line("")
}

/// spot's device table at level 4: the sizes, the format and the packed delta words.
fn device_table(t: &mut Tto, at: usize, offset: u16) -> Result<()> {
    let (start, end, format) = (t.u16(at)?, t.u16(at + 2)?, t.u16(at + 4)?);
    t.line(&format!("--- DeviceTable ({offset:04x})"))?;
    t.line(&format!("StartSize  ={start}"))?;
    t.line(&format!("EndSize    ={end}"))?;
    t.line(&format!("DeltaFormat={format}"))?;
    // A format past 3 (a variation index) has no delta words.
    let sizes = i64::from(end) - i64::from(start) + 1;
    let words = if (1..=3).contains(&format) && sizes > 0 { (sizes * (1 << format) + 15) / 16 } else { 0 };
    t.line("--- DeltaValue[index]=value")?;
    for i in 0..usize::try_from(words).unwrap_or(0) {
        let w = t.u16(at + 6 + 2 * i)?;
        t.push(&format!("[{i}]={w:04x} "))?;
    }
    t.line("")
}

/// The mark glyph sets: the offsets of the coverage tables, then each coverage.
fn mark_glyph_sets(t: &mut Tto, offset: u16) -> Result<()> {
    let base = usize::from(offset);
    let format = t.u16(base)?;
    let count = usize::from(t.u16(base + 2)?);
    t.line(&format!("--- markGlyphSets ({offset:04x})"))?;
    t.line(&format!("MarkSetTableFormat={format}"))?;
    t.line(&format!("MarkSetCount={count}"))?;
    t.line("--- Coverage[index]=offset")?;
    // The offsets are 32 bits wide in the table.
    let mut offsets = Vec::with_capacity(count.min(1024));
    for i in 0..count {
        let o = t.u32(base + 4 + 4 * i)?;
        t.push(&format!("[{i}]={o:04x} "))?;
        offsets.push(o);
    }
    t.line("")?;
    for o in offsets {
        let at = base.checked_add(usize::try_from(o).map_err(|_| cut(GDEF))?).ok_or_else(|| cut(GDEF))?;
        // spot prints the offset in 16 bits.
        t.coverage_at(at, o as u16)?;
    }
    Ok(())
}

// ── glyf ─────────────────────────────────────────────────────────────────────────────────────────

const ON_CURVE_REPEAT: u8 = 0x08;
const X_SHORT: u8 = 0x02;
const Y_SHORT: u8 = 0x04;
const X_SAME_OR_POSITIVE: u8 = 0x10;
const Y_SAME_OR_POSITIVE: u8 = 0x20;

const ARG_1_AND_2_ARE_WORDS: u16 = 0x0001;
const ARGS_ARE_XY_VALUES: u16 = 0x0002;
const WE_HAVE_A_SCALE: u16 = 0x0008;
const MORE_COMPONENTS: u16 = 0x0020;
const WE_HAVE_AN_X_AND_Y_SCALE: u16 = 0x0040;
const WE_HAVE_A_TWO_BY_TWO: u16 = 0x0080;

/// Most components one composite glyph is read with when `maxp` states none.
const MAX_COMPONENTS_FALLBACK: usize = 65_535;
/// Most components read over all glyphs. `loca` may point every glyph at one long composite, and
/// a composite with too many components prints none of them, so the text does not bound the work.
const MAX_COMPONENTS_READ: usize = 1 << 22;

/// `glyf` at level 3: the glyphs named by `selection`, or all of them.
pub(super) fn glyf(font: &SfntFont, d: &[u8], offset: u32, selection: &[String], out: &mut Out) -> Result<()> {
    let names = Names::new(font);
    let count = crate::ttx::num_glyphs(font)?;
    let maxp = font.get(*b"maxp").ok_or_else(|| TablesError::MissingTable("maxp".into()))?;
    // maxComponentElements: spot refuses a composite with more components.
    let max_components = match u16_at(maxp, 28, "maxp") {
        Ok(n) if n > 0 => usize::from(n),
        _ => MAX_COMPONENTS_FALLBACK,
    };
    let head = font.get(*b"head").ok_or_else(|| TablesError::MissingTable("head".into()))?;
    let long_loca = u16_at(head, 50, "head")? != 0;
    let loca = font.get(*b"loca").ok_or_else(|| TablesError::MissingTable("loca".into()))?;
    let loca_at = |i: usize| -> Result<usize> {
        if long_loca {
            let hi = u16_at(loca, 4 * i, "loca")?;
            let lo = u16_at(loca, 4 * i + 2, "loca")?;
            Ok((usize::from(hi) << 16) | usize::from(lo))
        } else {
            Ok(usize::from(u16_at(loca, 2 * i, "loca")?) * 2)
        }
    };

    let ids: Vec<usize> = if selection.is_empty() {
        (0..count).collect()
    } else {
        selection
            .iter()
            .map(|s| names.0.iter().position(|n| n == s).ok_or_else(|| TablesError::BadOptions(format!("the font has no glyph '{s}'"))))
            .collect::<Result<_>>()?
    };
    out.line(&header("glyf", offset))?;
    let mut budget = MAX_COMPONENTS_READ;
    for gid in ids {
        if gid >= count {
            continue;
        }
        let start = loca_at(gid)?;
        let end = loca_at(gid + 1)?;
        let length = end.saturating_sub(start);
        // An empty glyph, or one whose loca entry points past the table, has no outline.
        let readable = length > 0 && length <= d.len() && start <= d.len() - length;
        let header_values = if readable {
            [
                u16_at(d, start, "glyf")? as i16,
                u16_at(d, start + 2, "glyf")? as i16,
                u16_at(d, start + 4, "glyf")? as i16,
                u16_at(d, start + 6, "glyf")? as i16,
                u16_at(d, start + 8, "glyf")? as i16,
            ]
        } else {
            [0; 5]
        };
        let [contours, x_min, y_min, x_max, y_max] = header_values;
        // spot reads a composite first and drops it, with a warning, when it has too many
        // components; the header then shows no contours.
        let composite = if readable && contours == -1 { read_composite(d, start + 10, max_components, &mut budget)? } else { None };
        let shown_contours = if readable && contours == -1 && composite.is_none() { 0 } else { contours };
        out.line(&format!("--- glyph[{gid}]"))?;
        out.line(&format!("numberOfContours={shown_contours}"))?;
        out.line(&format!("xMin            ={x_min}"))?;
        out.line(&format!("yMin            ={y_min}"))?;
        out.line(&format!("xMax            ={x_max}"))?;
        out.line(&format!("yMax            ={y_max}"))?;
        if readable && contours > 0 {
            simple(d, start + 10, usize::from(contours.unsigned_abs()), out)?;
        } else if let Some(components) = composite {
            for (i, c) in components.iter().enumerate() {
                component(i, c, out)?;
            }
        }
    }
    Ok(())
}

/// A simple glyph's contour ends, flags and coordinates.
fn simple(d: &[u8], at: usize, contours: usize, out: &mut Out) -> Result<()> {
    let mut ends = Vec::with_capacity(contours.min(1024));
    for i in 0..contours {
        ends.push(u16_at(d, at + 2 * i, "glyf")?);
    }
    out.line("--- endPtsOfContours[index]=value")?;
    for (i, e) in ends.iter().enumerate() {
        out.push(&format!("[{i}]={e} "))?;
    }
    out.line("")?;
    let mut p = at + 2 * contours;
    let instructions = usize::from(u16_at(d, p, "glyf")?);
    p += 2 + instructions;
    let points = usize::from(ends.last().copied().unwrap_or(0)) + 1;

    let mut flags: Vec<u8> = Vec::with_capacity(points.min(4096));
    while flags.len() < points {
        let flag = u8_at(d, p, "glyf")?;
        p += 1;
        flags.push(flag);
        if flag & ON_CURVE_REPEAT != 0 {
            let repeat = u8_at(d, p, "glyf")?;
            p += 1;
            // spot stores the repeats without checking them against the point count.
            for _ in 0..repeat {
                if flags.len() >= points {
                    break;
                }
                flags.push(flag);
            }
        }
    }
    out.line("--- flags[index]=value")?;
    for (i, f) in flags.iter().enumerate() {
        out.push(&format!("[{i}]={f:02x} "))?;
    }
    out.line("")?;

    for (label, short, same) in [("xCoordinates", X_SHORT, X_SAME_OR_POSITIVE), ("yCoordinates", Y_SHORT, Y_SAME_OR_POSITIVE)] {
        let mut coord: i16 = 0;
        let mut values = Vec::with_capacity(points.min(4096));
        for flag in &flags {
            if flag & short != 0 {
                let v = i16::from(u8_at(d, p, "glyf")?);
                p += 1;
                coord = if flag & same != 0 { coord.wrapping_add(v) } else { coord.wrapping_sub(v) };
            } else if flag & same == 0 {
                let v = u16_at(d, p, "glyf")? as i16;
                p += 2;
                coord = coord.wrapping_add(v);
            }
            values.push(coord);
        }
        out.line(&format!("--- {label}[index]=value"))?;
        for (i, v) in values.iter().enumerate() {
            out.push(&format!("[{i}]={v} "))?;
        }
        out.line("")?;
    }
    Ok(())
}

/// One component of a composite glyph; a 2 × 2 transform in F2Dot14.
struct Component {
    flags: u16,
    glyph: u16,
    arg1: i16,
    arg2: i16,
    transform: [[u16; 2]; 2],
}

/// The components starting at `at`; `None` when there are more than `max`. `budget` is what is left
/// of [`MAX_COMPONENTS_READ`].
fn read_composite(d: &[u8], mut at: usize, max: usize, budget: &mut usize) -> Result<Option<Vec<Component>>> {
    let mut components = Vec::new();
    loop {
        if components.len() >= max {
            return Ok(None);
        }
        *budget = budget.checked_sub(1).ok_or(TablesError::TooLarge { what: "the components of the 'glyf' listing", limit: MAX_COMPONENTS_READ })?;
        let flags = u16_at(d, at, "glyf")?;
        let glyph = u16_at(d, at + 2, "glyf")?;
        at += 4;
        let (arg1, arg2) = if flags & ARG_1_AND_2_ARE_WORDS != 0 {
            let a = (u16_at(d, at, "glyf")? as i16, u16_at(d, at + 2, "glyf")? as i16);
            at += 4;
            a
        } else {
            let (b1, b2) = (u8_at(d, at, "glyf")?, u8_at(d, at + 1, "glyf")?);
            at += 2;
            if flags & ARGS_ARE_XY_VALUES != 0 { (i16::from(b1 as i8), i16::from(b2 as i8)) } else { (i16::from(b1), i16::from(b2)) }
        };
        let one = 0x4000;
        let mut transform = [[one, 0], [0, one]];
        if flags & WE_HAVE_A_SCALE != 0 {
            let s = u16_at(d, at, "glyf")?;
            at += 2;
            transform = [[s, 0], [0, s]];
        } else if flags & WE_HAVE_AN_X_AND_Y_SCALE != 0 {
            let (x, y) = (u16_at(d, at, "glyf")?, u16_at(d, at + 2, "glyf")?);
            at += 4;
            transform = [[x, 0], [0, y]];
        } else if flags & WE_HAVE_A_TWO_BY_TWO != 0 {
            transform = [[u16_at(d, at, "glyf")?, u16_at(d, at + 2, "glyf")?], [u16_at(d, at + 4, "glyf")?, u16_at(d, at + 6, "glyf")?]];
            at += 8;
        }
        components.push(Component { flags, glyph, arg1, arg2, transform });
        if flags & MORE_COMPONENTS == 0 {
            return Ok(Some(components));
        }
    }
}

/// An F2Dot14 value as spot prints it: `%1.3f (%04hx)`.
fn f2dot14(v: u16) -> String {
    format!("{:.3} ({v:04x})", f64::from(v as i16) / 16384.0)
}

fn component(i: usize, c: &Component, out: &mut Out) -> Result<()> {
    out.line(&format!("--- component[{i}]"))?;
    out.line(&format!("flags     ={:04x}", c.flags))?;
    out.line(&format!("glyphIndex={}", c.glyph))?;
    out.line(&format!("arg1      ={}", c.arg1))?;
    out.line(&format!("arg2      ={}", c.arg2))?;
    let [[a, b], [c2, d2]] = c.transform;
    if c.flags & WE_HAVE_A_SCALE != 0 {
        out.line("--- WE_HAVE_A_SCALE")?;
        out.line(&format!("scale={}", f2dot14(a)))?;
    } else if c.flags & WE_HAVE_AN_X_AND_Y_SCALE != 0 {
        out.line("--- WE_HAVE_AN_X_AND_Y_SCALE")?;
        out.line(&format!("xscale={}", f2dot14(a)))?;
        out.line(&format!("yscale={}", f2dot14(d2)))?;
    } else if c.flags & WE_HAVE_A_TWO_BY_TWO != 0 {
        out.line("--- WE_HAVE_A_TWO_BY_TWO")?;
        out.line(&format!("transform[0][0]={}", f2dot14(a)))?;
        out.line(&format!("transform[0][1]={}", f2dot14(b)))?;
        out.line(&format!("transform[1][0]={}", f2dot14(c2)))?;
        out.line(&format!("transform[1][1]={}", f2dot14(d2)))?;
    }
    Ok(())
}
