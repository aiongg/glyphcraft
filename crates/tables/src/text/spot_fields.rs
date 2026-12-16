//! The `raw` text view of the tables that are plain field lists: what AFDKO `spot -t TAG` prints
//! at its default level 4 for `head`, `hhea`, `vhea`, `maxp`, `post`, `gasp`, `LTSH`, `hdmx`,
//! `trak` and `fvar` (`OS/2` is in [`super::spot_os2`]). Ported from AFDKO `c/spot` (`head.c`,
//! `hhea.c`, `vhea.c`, `maxp.c`, `post.c`, `gasp.c`, `LTSH.c`, `hdmx.c`, `trak.c`, `fvar.c`;
//! Apache-2.0, Copyright 2014 Adobe Systems Incorporated).
//!
//! Where spot reads past the end of a table (a count that promises more data than the table
//! holds), the listing fails with "the table is cut short" instead of printing the bytes that
//! follow in the file. spot's warnings on standard error (a `post` glyph name index above 32767)
//! are not part of the listing.

use super::Out;
use super::spot::{cut, header, u8_at, u16_at, u32_at};
use crate::sfnt::{SfntFont, Tag};
use crate::{Result, TablesError};

/// Writes the `raw` listing of `tag` to `out`; `false` when this module has no raw view of it.
pub(super) fn raw(font: &SfntFont, tag: Tag, offset: u32, out: &mut Out) -> Result<bool> {
    let known = [*b"head", *b"hhea", *b"vhea", *b"maxp", *b"post", *b"OS/2", *b"gasp", *b"LTSH", *b"hdmx", *b"trak", *b"fvar"];
    if !known.contains(&tag) {
        return Ok(false);
    }
    let d = font.get(tag).ok_or_else(|| TablesError::MissingTable(crate::sfnt::tag_str(tag)))?;
    match &tag {
        b"head" => head(d, offset, out)?,
        b"hhea" => hhea(d, offset, out, false)?,
        b"vhea" => hhea(d, offset, out, true)?,
        b"maxp" => maxp(d, offset, out)?,
        b"post" => post(d, font, offset, out)?,
        b"OS/2" => super::spot_os2::os2(d, offset, out)?,
        b"gasp" => gasp(d, offset, out)?,
        b"LTSH" => ltsh(d, offset, out)?,
        b"hdmx" => hdmx(d, font, offset, out)?,
        b"trak" => trak(d, offset, out)?,
        _ => fvar(d, offset, out)?,
    }
    Ok(true)
}

// ── Reading and spot's printf formats ────────────────────────────────────────────────────────────

/// A big-endian reader over a table; every read fails when the table ends.
pub(super) struct Cur<'a> {
    d: &'a [u8],
    at: usize,
    what: &'static str,
}

impl<'a> Cur<'a> {
    pub(super) fn new(d: &'a [u8], at: usize, what: &'static str) -> Self {
        Self { d, at, what }
    }

    pub(super) fn u8(&mut self) -> Result<u8> {
        let v = u8_at(self.d, self.at, self.what)?;
        self.at = self.at.saturating_add(1);
        Ok(v)
    }

    pub(super) fn u16(&mut self) -> Result<u16> {
        let v = u16_at(self.d, self.at, self.what)?;
        self.at = self.at.saturating_add(2);
        Ok(v)
    }

    pub(super) fn i16(&mut self) -> Result<i16> {
        Ok(self.u16()? as i16)
    }

    pub(super) fn u32(&mut self) -> Result<u32> {
        let v = u32_at(self.d, self.at, self.what)?;
        self.at = self.at.saturating_add(4);
        Ok(v)
    }

    pub(super) fn i32(&mut self) -> Result<i32> {
        Ok(self.u32()? as i32)
    }

    pub(super) fn bytes<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut b = [0u8; N];
        for x in &mut b {
            *x = self.u8()?;
        }
        Ok(b)
    }

    fn seek(&mut self, at: usize) {
        self.at = at;
    }
}

/// `DLV`: a 16.16 version as `major.minor (hex)`; the minor is one hex digit, as spot prints it.
pub(super) fn ver(v: u32) -> String {
    format!("{}.{} ({v:08x})", (v >> 16) & 0xffff, (v >> 12) & 0xf)
}

/// `FIX2FLT`: a 16.16 value as a 32-bit float.
fn flt(v: i32) -> f32 {
    v as f32 / 65536.0
}

/// `DLF`: a 16.16 value as `%.3f (%08x)`.
pub(super) fn fixed(v: i32) -> String {
    format!("{:.3} ({:08x})", flt(v), v as u32)
}

/// A byte as the C `%c` or `%s` of a `char` writes it: bytes above 0x7f become Latin-1 characters.
pub(super) fn ch(b: u8) -> char {
    char::from(b)
}

/// C's `%.*s`: the bytes up to the first NUL.
pub(super) fn c_str(b: &[u8]) -> String {
    b.iter().take_while(|&&x| x != 0).map(|&x| ch(x)).collect()
}

fn lines(out: &mut Out, rows: &[String]) -> Result<()> {
    for r in rows {
        out.line(r)?;
    }
    Ok(())
}

// ── head ─────────────────────────────────────────────────────────────────────────────────────────

/// spot's date of a `longDateTime`: only the low 32 bits count, and the calendar arithmetic is
/// spot's own (`%a %b %d %H:%M:%S %Y`, UTC, seconds since 1 January 1904).
fn long_date(b: &[u8; 8]) -> String {
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let [_, _, _, _, b4, b5, b6, b7] = *b;
    let elapsed = i64::from(u32::from_be_bytes([b4, b5, b6, b7]));
    let a = elapsed / 86400;
    let bb = a + 1524;
    let c = ((bb as f64 - 122.1) / 365.25) as i64;
    let dd = (c as f64 * 365.25) as i64;
    let e = ((bb - dd) as f64 / 30.6001) as i64;
    let f = (e as f64 * 30.6001) as i64;
    let mut secs = elapsed - a * 86400;
    let (year, month) = if e > 13 { (c + 1, e - 14) } else { (c, e - 2) };
    let mday = bb - dd - f;
    let hour = secs / 3600;
    secs -= hour * 3600;
    let min = secs / 60;
    let sec = secs - min * 60;
    let wday = (a + 5) % 7;
    let day = DAYS.get(wday as usize).copied().unwrap_or("");
    let mon = usize::try_from(month).ok().and_then(|m| MONTHS.get(m)).copied().unwrap_or("");
    let s = format!("{day} {mon} {mday:02} {hour:02}:{min:02}:{sec:02} {}", year + 1900);
    s.chars().take(24).collect()
}

fn head(d: &[u8], offset: u32, out: &mut Out) -> Result<()> {
    let mut r = Cur::new(d, 0, "head");
    let version = r.u32()?;
    let revision = r.i32()?;
    let checksum = r.u32()?;
    let magic = r.u32()?;
    let flags = r.u16()?;
    let units = r.u16()?;
    let created = r.bytes::<8>()?;
    let modified = r.bytes::<8>()?;
    let hex = |b: &[u8; 8]| b.iter().map(|x| format!("{x:x}")).collect::<String>();
    let rows = [
        header("head", offset),
        format!("version           ={}", ver(version)),
        format!("fontRevision      ={}", fixed(revision)),
        format!("checkSumAdjustment={checksum:08x}"),
        format!("magicNumber       ={magic:08x}"),
        format!("flags             ={flags:04x}"),
        format!("unitsPerEm        ={units}"),
        format!("created           ={} ({})", hex(&created), long_date(&created)),
        format!("modified          ={} ({})", hex(&modified), long_date(&modified)),
        format!("xMin              ={}", r.i16()?),
        format!("yMin              ={}", r.i16()?),
        format!("xMax              ={}", r.i16()?),
        format!("yMax              ={}", r.i16()?),
        format!("macStyle          ={:04x}", r.u16()?),
        format!("lowestRecPPEM     ={}", r.u16()?),
        format!("fontDirectionHint ={}", r.i16()?),
        format!("indexToLocFormat  ={}", r.i16()?),
        format!("glyphDataFormat   ={}", r.i16()?),
    ];
    lines(out, &rows)
}

// ── hhea, vhea ───────────────────────────────────────────────────────────────────────────────────

/// `hhea` (`vertical` false) or `vhea`: the same layout under different field names.
fn hhea(d: &[u8], offset: u32, out: &mut Out, vertical: bool) -> Result<()> {
    let (tag, names): (&str, [&str; 17]) = if vertical {
        (
            "vhea",
            [
                "version               =",
                "vertTypoAscender      =",
                "vertTypoDescender     =",
                "vertTypoLineGap       =",
                "advanceHeightMax      =",
                "minTopSideBearing     =",
                "minBottomSideBearing  =",
                "yMaxExtent            =",
                "caretSlopeRise        =",
                "caretSlopeRun         =",
                "caretOffset           =",
                "reserved[0]           =",
                "reserved[1]           =",
                "reserved[2]           =",
                "reserved[3]           =",
                "metricDataFormat      =",
                "numberOfLongVerMetrics=",
            ],
        )
    } else {
        (
            "hhea",
            [
                "version               =",
                "ascender              =",
                "descender             =",
                "lineGap               =",
                "advanceWidthMax       =",
                "minLeftSideBearing    =",
                "minRightSideBearing   =",
                "xMaxExtent            =",
                "caretSlopeRise        =",
                "caretSlopeRun         =",
                "caretOffset           =",
                "reserved[0]           =",
                "reserved[1]           =",
                "reserved[2]           =",
                "reserved[3]           =",
                "metricDataFormat      =",
                "numberOfLongHorMetrics=",
            ],
        )
    };
    let mut r = Cur::new(d, 0, if vertical { "vhea" } else { "hhea" });
    out.line(&header(tag, offset))?;
    for (i, name) in names.iter().enumerate() {
        // Field 4 and the last one are unsigned; the rest of the metrics are signed.
        let value = match i {
            0 => ver(r.u32()?),
            4 | 16 => r.u16()?.to_string(),
            _ => r.i16()?.to_string(),
        };
        out.line(&format!("{name}{value}"))?;
    }
    Ok(())
}

// ── maxp ─────────────────────────────────────────────────────────────────────────────────────────

fn maxp(d: &[u8], offset: u32, out: &mut Out) -> Result<()> {
    const NAMES: [&str; 13] = [
        "maxPoints            =",
        "maxContours          =",
        "maxCompositePoints   =",
        "maxCompositeContours =",
        "maxZones             =",
        "maxTwilightPoints    =",
        "maxStorage           =",
        "maxFunctionDefs      =",
        "maxInstructionDefs   =",
        "maxStackElements     =",
        "maxSizeOfInstructions=",
        "maxComponentElements =",
        "maxComponentDepth    =",
    ];
    let mut r = Cur::new(d, 0, "maxp");
    let version = r.u32()?;
    let glyphs = r.u16()?;
    out.line(&header("maxp", offset))?;
    out.line(&format!("version              ={}", ver(version)))?;
    out.line(&format!("numGlyphs            ={glyphs}"))?;
    if (version as i32) > 0x0000_5000 {
        for name in NAMES {
            out.line(&format!("{name}{}", r.u16()?))?;
        }
    }
    Ok(())
}

// ── post ─────────────────────────────────────────────────────────────────────────────────────────

const POST_HEADER: usize = 32;

fn post(d: &[u8], font: &SfntFont, offset: u32, out: &mut Out) -> Result<()> {
    let mut r = Cur::new(d, 0, "post");
    let version = r.u32()?;
    let angle = r.i32()?;
    let position = r.i16()?;
    let thickness = r.i16()?;
    let fixed_pitch = r.u32()?;
    let min42 = r.u32()?;
    let max42 = r.u32()?;
    let min1 = r.u32()?;
    let max1 = r.u32()?;
    out.line(&header("post", offset))?;
    if !matches!(version, 0x0001_0000 | 0x0002_0000 | 0x0002_5000 | 0x0003_0000 | 0x0004_0000) {
        return Ok(());
    }
    let rows = [
        format!("version           ={}", ver(version)),
        format!("italicAngle       ={}", fixed(angle)),
        format!("underlinePosition ={position}"),
        format!("underlineThickness={thickness}"),
        format!("isFixedPitch      ={fixed_pitch}"),
        format!("minMemType42      ={min42}"),
        format!("maxMemType42      ={max42}"),
        format!("minMemType1       ={min1}"),
        format!("maxMemType1       ={max1}"),
    ];
    lines(out, &rows)?;
    match version {
        0x0002_0000 => {
            out.line("--- format 2.0")?;
            let n = usize::from(r.u16()?);
            out.line(&format!("numberGlyphs={n}"))?;
            out.line("--- glyphNameIndex[glyphId]=value")?;
            for i in 0..n {
                out.push(&format!("[{i}]={} ", r.u16()?))?;
            }
            out.push("\n")?;
            // The name table fills the rest of the table; names stop at the first empty one.
            let names = d.get(r.at..).ok_or_else(|| cut("post"))?;
            let mut found = Vec::new();
            let mut at = 0usize;
            while let Some(&len) = names.get(at) {
                if len == 0 {
                    break;
                }
                let end = (at + 1 + usize::from(len)).min(names.len());
                found.push((len, names.get(at + 1..end).unwrap_or_default()));
                at += 1 + usize::from(len);
            }
            if !found.is_empty() {
                out.line("--- names[index]={len,<name>}")?;
                for (i, (len, name)) in found.iter().enumerate() {
                    out.push(&format!("[{i}]={{{len},<{}>}} ", c_str(name)))?;
                }
                out.push("\n")?;
            }
        }
        0x0002_5000 => {
            out.line("--- format 2.5")?;
            let n = usize::from(r.u16()?);
            out.line(&format!("numberGlyphs={n}"))?;
            out.line("--- offset[glyphId]=value")?;
            for i in 0..n {
                // spot prints the signed byte through `%u`, so a negative offset shows as a large number.
                out.push(&format!("[{i}]={} ", i32::from(r.u8()? as i8) as u32))?;
            }
            out.push("\n")?;
        }
        0x0004_0000 => {
            out.line("--- format 4.0")?;
            out.line("--- code[glyphId]=code")?;
            // spot takes the glyph count from `maxp`; without one there are no codes to list.
            let glyphs = font.get(*b"maxp").map_or(0, |m| u16_at(m, 4, "maxp").unwrap_or(0));
            r.seek(POST_HEADER);
            for i in 0..usize::from(glyphs) {
                out.push(&format!("[{i}]={} ", r.u16()?))?;
            }
            out.push("\n")?;
        }
        _ => {}
    }
    Ok(())
}

// ── gasp, LTSH, hdmx ─────────────────────────────────────────────────────────────────────────────

fn gasp(d: &[u8], offset: u32, out: &mut Out) -> Result<()> {
    let mut r = Cur::new(d, 0, "gasp");
    let version = r.u16()?;
    let n = r.u16()?;
    out.line(&header("gasp", offset))?;
    out.line(&format!("version={version}"))?;
    out.line(&format!("numRanges={n}"))?;
    out.line("--- gaspRange[index]={rangeMaxPPEM,rangeGaspBehavior}")?;
    for i in 0..n {
        let ppem = r.u16()?;
        let behavior = r.u16()?;
        let name = match behavior {
            1 => "[GRIDFIT]",
            2 => "[DOGRAY]",
            3 => "[DOGRAY|GRIDFIT]",
            _ => "",
        };
        out.push(&format!("[{i}]={{{ppem},{behavior:04x} {name}}} "))?;
    }
    out.push("\n")
}

fn ltsh(d: &[u8], offset: u32, out: &mut Out) -> Result<()> {
    let mut r = Cur::new(d, 0, "LTSH");
    let version = r.u16()?;
    let n = r.u16()?;
    out.line(&header("LTSH", offset))?;
    out.line(&format!("version  ={version}"))?;
    out.line(&format!("numGlyphs={n}"))?;
    out.line("--- yPels[index]=value")?;
    for i in 0..n {
        out.push(&format!("[{i}]={} ", r.u8()?))?;
    }
    out.push("\n")
}

fn hdmx(d: &[u8], font: &SfntFont, offset: u32, out: &mut Out) -> Result<()> {
    let maxp = font.get(*b"maxp").ok_or_else(|| TablesError::MissingTable("maxp".into()))?;
    let glyphs = u16_at(maxp, 4, "maxp")?;
    let mut r = Cur::new(d, 0, "hdmx");
    let version = r.u16()?;
    let n = r.u16()?;
    let size = r.u32()?;
    // spot's own listing header names the table "hdmx->".
    out.line(&format!("### [hdmx->] ({offset:08x})"))?;
    out.line(&format!("version   ={version}"))?;
    out.line(&format!("nRecords  ={n}"))?;
    out.line(&format!("recordSize={size}"))?;
    let mut at = 8usize;
    for i in 0..n {
        r.seek(at);
        let ppem = r.u8()?;
        let max_width = r.u8()?;
        out.line(&format!("--- device record[{i}]"))?;
        out.line(&format!("pixelsPerEm={ppem}"))?;
        out.line(&format!("maxWidth   ={max_width}"))?;
        out.line("--- widths[index]=value")?;
        for j in 0..glyphs {
            out.push(&format!("[{j}]={} ", r.u8()?))?;
        }
        out.push("\n")?;
        at = at.saturating_add(size as usize);
    }
    Ok(())
}

// ── trak ─────────────────────────────────────────────────────────────────────────────────────────

fn trak(d: &[u8], offset: u32, out: &mut Out) -> Result<()> {
    let mut r = Cur::new(d, 0, "trak");
    let version = r.u32()?;
    let format = r.u16()?;
    let horiz = r.u16()?;
    let vert = r.u16()?;
    let reserved = r.u16()?;
    out.line(&header("trak", offset))?;
    out.line(&format!("version    ={}", ver(version)))?;
    out.line(&format!("format     ={format}"))?;
    out.line(&format!("horizOffset={horiz:04x}"))?;
    out.line(&format!("vertOffset ={vert:04x}"))?;
    out.line(&format!("reserved   ={reserved}"))?;
    if horiz != 0 {
        track_data(d, usize::from(horiz), "--- horiz", out)?;
    }
    if vert != 0 {
        track_data(d, usize::from(vert), "--- vert", out)?;
    }
    Ok(())
}

/// One track data table (horizontal or vertical): the track entries, the sizes, then each
/// track's values read at the track's own offset.
fn track_data(d: &[u8], at: usize, title: &str, out: &mut Out) -> Result<()> {
    let mut r = Cur::new(d, at, "trak");
    let n_tracks = r.u16()?;
    let n_sizes = r.u16()?;
    let size_offset = r.u32()?;
    let mut tracks = Vec::new();
    for _ in 0..n_tracks {
        tracks.push((r.i32()?, r.u16()?, r.u16()?));
    }
    let mut sizes = Vec::new();
    for _ in 0..n_sizes {
        sizes.push(r.i32()?);
    }
    out.line(title)?;
    out.line(&format!("nTracks   ={n_tracks}"))?;
    out.line(&format!("nSizes    ={n_sizes}"))?;
    out.line(&format!("sizeOffset={size_offset:08x}"))?;
    out.line("--- track[index]={level,nameId,offset}")?;
    for (i, (level, name_id, track_offset)) in tracks.iter().enumerate() {
        out.push(&format!("[{i}]={{{},{name_id},{track_offset:04x}}} ", fixed(*level)))?;
    }
    out.push("\n")?;
    out.line("--- size[index]=value")?;
    for (i, s) in sizes.iter().enumerate() {
        out.push(&format!("[{i}]={} ", fixed(*s)))?;
    }
    out.push("\n")?;
    out.line("--- value[index]=value")?;
    let mut j = 0usize;
    for (_, _, track_offset) in &tracks {
        r.seek(usize::from(*track_offset));
        for _ in 0..n_sizes {
            out.push(&format!("[{j}]={} ", r.i16()?))?;
            j += 1;
        }
    }
    out.push("\n")
}

// ── fvar ─────────────────────────────────────────────────────────────────────────────────────────

fn fvar(d: &[u8], offset: u32, out: &mut Out) -> Result<()> {
    let mut r = Cur::new(d, 0, "fvar");
    let version = r.u32()?;
    let data_offset = r.u16()?;
    let pairs = r.u16()?;
    let axis_count = r.u16()?;
    let axis_size = r.u16()?;
    let instance_count = r.u16()?;
    let instance_size = r.u16()?;
    // spot reads the axes and instances one after the other from the end of the header and
    // ignores `offsetToData`, `axisSize` and the rest of an oversized instance record.
    let has_ps_names = u32::from(instance_size) == u32::from(axis_count) * 4 + 6;
    out.line(&header("fvar", offset))?;
    out.line(&format!("version       ={}", ver(version)))?;
    out.line(&format!("offsetToData  ={data_offset:04x}"))?;
    out.line(&format!("countSizePairs={pairs}"))?;
    out.line(&format!("axisCount     ={axis_count}"))?;
    out.line(&format!("axisSize      ={axis_size}"))?;
    out.line(&format!("instanceCount ={instance_count}"))?;
    out.line(&format!("instanceSize  ={instance_size}"))?;
    let mut axes = Vec::new();
    for _ in 0..axis_count {
        axes.push((r.bytes::<4>()?, r.i32()?, r.i32()?, r.i32()?, r.u16()?, r.u16()?));
    }
    for (i, (tag, min, default, max, flags, name_id)) in axes.iter().enumerate() {
        out.line(&format!("--- axis[{i}]"))?;
        out.line(&format!("axisTag     ={}", tag.iter().map(|&b| ch(b)).collect::<String>()))?;
        out.line(&format!("minValue    ={}", fixed(*min)))?;
        out.line(&format!("defaultValue={}", fixed(*default)))?;
        out.line(&format!("maxValue    ={}", fixed(*max)))?;
        out.line(&format!("flags       ={flags:04x}"))?;
        out.line(&format!("nameId      ={name_id}"))?;
    }
    for i in 0..instance_count {
        let name_id = r.u16()?;
        let flags = r.u16()?;
        let mut coords = Vec::new();
        for _ in 0..axis_count {
            coords.push(r.i32()?);
        }
        let ps_name = if has_ps_names { Some(r.u16()?) } else { None };
        out.line(&format!("--- instance[{i}]"))?;
        out.line(&format!("nameId={name_id}"))?;
        out.line(&format!("flags= {flags:04x}"))?;
        for (j, c) in coords.iter().enumerate() {
            out.line(&format!("coord[{j}]={:08x} ({:.3})", *c as u32, flt(*c)))?;
        }
        if let Some(p) = ps_name.filter(|&p| p != 0xFFFF) {
            out.line(&format!("psNameId={p}"))?;
        }
    }
    Ok(())
}
