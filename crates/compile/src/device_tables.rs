//! The device tables of a hinted TrueType export: `hdmx`, `LTSH` and `VDMX`, computed by running
//! the font's programs at each pixel size (rows `hdmx`, `LTSH` and `VDMX` of `40-tables.toml`).
//!
//! All three cache what a rasterizer would otherwise find by hinting every glyph: the hinted
//! advance widths at chosen sizes (`hdmx`), the size from which each glyph's width scales
//! linearly (`LTSH`), and the highest and lowest hinted pixel of the font at each size (`VDMX`).
//! Neither reference compiler writes them, so they are opt-in ([`crate::Options::device_tables`]).
//!
//! The programs run in skrifa's TrueType interpreter (the one `cmd::ttvm` in the engine is a port
//! of) with its monochrome target, which runs every instruction as the classic bi-level
//! rasterizers do, including moves of the advance-width point. The tables were made for those
//! rasterizers.
//!
//! | Table | What is written |
//! |---|---|
//! | `hdmx` | version 0; one record per size, each width the hinted advance rounded to whole pixels (at most 255); the sizes given, else every size at which some glyph does not scale linearly |
//! | `LTSH` | version 0; per glyph the smallest size from which it scales linearly up to 255 pixels per em |
//! | `VDMX` | version 1; one ratio record 0:0:0 (every aspect ratio) over all glyphs; one entry per size from [`VDMX_FIRST_PPEM`] to 255, with the rounded-out highest and lowest pixel of the hinted outlines |
//!
//! A glyph scales linearly at a size when its hinted width equals its advance scaled to that size
//! and rounded, or, from [`TOLERANCE_PPEM`] up, when the two differ by at most
//! [`TOLERANCE_PERCENT`] percent of the scaled advance.
//!
//! A font without TrueType instructions, a CFF font and a variable font get none of the tables.
//! A size at which the font's programs fail, or a glyph whose program fails, is measured unhinted.

use read_fonts::{FontRef, TableProvider};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, Engine, HintingInstance, HintingOptions, OutlinePen, Target};
use skrifa::raw::tables::glyf::Glyph;
use skrifa::{GlyphId, MetadataProvider};
use write_fonts::FontBuilder;
use write_fonts::types::Tag;

use crate::{CompileError, Compiled};

/// Largest pixel size the tables can describe (their sizes are one byte).
pub const MAX_PPEM: u8 = 255;
/// First size of the `VDMX` entries.
pub const VDMX_FIRST_PPEM: u8 = 8;
/// From this size up, a width within [`TOLERANCE_PERCENT`] of the scaled advance counts as linear.
pub const TOLERANCE_PPEM: u8 = 50;
/// See [`TOLERANCE_PPEM`].
pub const TOLERANCE_PERCENT: f64 = 2.0;
/// Most glyph draws (glyphs times sizes) one font may take; a larger font gets no device tables,
/// with a warning.
pub const MAX_DRAWS: usize = 4_000_000;
/// The `head` flag "instructions may alter advance width".
const HEAD_FLAG_NONLINEAR: u16 = 1 << 4;

/// Which device tables to compute ([`crate::Options::device_tables`]).
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceTableOptions {
    pub hdmx: bool,
    pub ltsh: bool,
    pub vdmx: bool,
    /// The sizes of the `hdmx` records; `None` for every size at which some glyph does not scale
    /// linearly. Sizes are 1 to [`MAX_PPEM`].
    pub hdmx_sizes: Option<Vec<u8>>,
}

impl Default for DeviceTableOptions {
    fn default() -> Self {
        Self { hdmx: true, ltsh: true, vdmx: true, hdmx_sizes: None }
    }
}

/// The computed tables; `None` for one not asked for or with nothing to hold.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeviceTables {
    pub hdmx: Option<Vec<u8>>,
    pub ltsh: Option<Vec<u8>>,
    pub vdmx: Option<Vec<u8>>,
    /// Some glyph does not scale linearly at some size (known only when every size was measured).
    pub nonlinear: bool,
}

/// What hinting one glyph at one size gives.
#[derive(Clone, Copy, Default)]
struct Measure {
    /// Hinted advance in whole pixels.
    advance: u16,
    /// Highest and lowest y of the hinted outline in pixels, when it has any point.
    y: Option<(f64, f64)>,
}

/// Collects the vertical extent of an outline, curve extremes included.
#[derive(Default)]
struct YBounds {
    current: (f32, f32),
    y: Option<(f64, f64)>,
}

impl YBounds {
    fn add(&mut self, y: f64) {
        if !y.is_finite() {
            return;
        }
        self.y = Some(match self.y {
            Some((hi, lo)) => (hi.max(y), lo.min(y)),
            None => (y, y),
        });
    }
}

impl OutlinePen for YBounds {
    fn move_to(&mut self, x: f32, y: f32) {
        self.add(f64::from(y));
        self.current = (x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.add(f64::from(y));
        self.current = (x, y);
    }

    fn quad_to(&mut self, _cx0: f32, cy0: f32, x: f32, y: f32) {
        let (p0, p1, p2) = (f64::from(self.current.1), f64::from(cy0), f64::from(y));
        self.add(p2);
        let denom = p0 - 2.0 * p1 + p2;
        if denom != 0.0 {
            let t = (p0 - p1) / denom;
            if t > 0.0 && t < 1.0 {
                let u = 1.0 - t;
                self.add(u * u * p0 + 2.0 * u * t * p1 + t * t * p2);
            }
        }
        self.current = (x, y);
    }

    fn curve_to(&mut self, _cx0: f32, cy0: f32, _cx1: f32, cy1: f32, x: f32, y: f32) {
        let (p0, p1, p2, p3) = (f64::from(self.current.1), f64::from(cy0), f64::from(cy1), f64::from(y));
        self.add(p3);
        // The derivative 3(a t² + b t + c) of the cubic's y.
        let a = -p0 + 3.0 * p1 - 3.0 * p2 + p3;
        let b = 2.0 * (p0 - 2.0 * p1 + p2);
        let c = p1 - p0;
        let mut roots = [None, None];
        if a.abs() < 1e-12 {
            if b != 0.0 {
                roots[0] = Some(-c / b);
            }
        } else {
            let disc = b * b - 4.0 * a * c;
            if disc >= 0.0 {
                let s = disc.sqrt();
                roots = [Some((-b + s) / (2.0 * a)), Some((-b - s) / (2.0 * a))];
            }
        }
        for t in roots.into_iter().flatten().filter(|t| *t > 0.0 && *t < 1.0) {
            let u = 1.0 - t;
            self.add(u * u * u * p0 + 3.0 * u * u * t * p1 + 3.0 * u * t * t * p2 + t * t * t * p3);
        }
        self.current = (x, y);
    }

    fn close(&mut self) {}
}

/// Whether a glyph of `advance` units with hinted width `hinted` pixels scales linearly at `ppem`.
fn is_linear(advance: f64, upem: f64, ppem: u8, hinted: u16) -> bool {
    let exact = advance * f64::from(ppem) / upem;
    let hinted = f64::from(hinted);
    if hinted == exact.round() {
        return true;
    }
    ppem >= TOLERANCE_PPEM && (hinted - exact).abs() <= exact.abs() * TOLERANCE_PERCENT / 100.0
}

/// Whether the font holds any TrueType instructions: `fpgm`, `prep` or a glyph program.
fn has_instructions(font: &FontRef) -> bool {
    if font.table_data(Tag::new(b"fpgm")).is_some_and(|d| !d.as_bytes().is_empty())
        || font.table_data(Tag::new(b"prep")).is_some_and(|d| !d.as_bytes().is_empty())
    {
        return true;
    }
    let (Ok(loca), Ok(glyf)) = (font.loca(None), font.glyf()) else { return false };
    let count = font.maxp().map(|m| m.num_glyphs()).unwrap_or(0);
    (0..count).any(|g| match loca.get_glyf(GlyphId::new(u32::from(g)), &glyf) {
        Ok(Some(Glyph::Simple(s))) => !s.instructions().is_empty(),
        Ok(Some(Glyph::Composite(c))) => c.instructions().is_some_and(|i| !i.is_empty()),
        _ => false,
    })
}

/// The device tables of the TrueType font `bytes`, as `options` asks. `Ok(None)`, with a warning
/// where the font could have expected them, when the font gets none.
pub fn compute(bytes: &[u8], options: &DeviceTableOptions, warnings: &mut Vec<String>) -> Result<Option<DeviceTables>, CompileError> {
    let table_error = |e: String| CompileError::Table { table: "the font directory", message: e };
    let font = FontRef::new(bytes).map_err(|e| table_error(e.to_string()))?;
    if !(options.hdmx || options.ltsh || options.vdmx) || font.glyf().is_err() {
        // A CFF font: the tables describe TrueType hinting only.
        return Ok(None);
    }
    if font.table_data(Tag::new(b"fvar")).is_some() {
        warnings.push("no hdmx, LTSH or VDMX table was written: a variable font does not use them".into());
        return Ok(None);
    }
    if !has_instructions(&font) {
        warnings.push("no hdmx, LTSH or VDMX table was written: the font has no TrueType instructions".into());
        return Ok(None);
    }
    let upem = f64::from(font.head().map_err(|e| table_error(e.to_string()))?.units_per_em());
    if upem <= 0.0 {
        return Err(CompileError::Table { table: "head", message: "unitsPerEm is 0".into() });
    }
    let glyphs = usize::from(font.maxp().map_err(|e| table_error(e.to_string()))?.num_glyphs());

    // The sizes to measure, and the hdmx sizes when given.
    let full_scan = options.ltsh || (options.hdmx && options.hdmx_sizes.is_none());
    let mut wanted = [false; 256];
    let mut hdmx_sizes = Vec::new();
    if let Some(sizes) = options.hdmx_sizes.as_ref().filter(|_| options.hdmx) {
        hdmx_sizes = sizes.iter().copied().filter(|s| *s >= 1).collect();
        hdmx_sizes.sort_unstable();
        hdmx_sizes.dedup();
        for s in &hdmx_sizes {
            if let Some(w) = wanted.get_mut(usize::from(*s)) {
                *w = true;
            }
        }
    }
    let first = if full_scan {
        1
    } else if options.vdmx {
        VDMX_FIRST_PPEM
    } else {
        MAX_PPEM
    };
    if full_scan || options.vdmx {
        for w in wanted.iter_mut().take(usize::from(MAX_PPEM) + 1).skip(usize::from(first)) {
            *w = true;
        }
    }
    let sizes: Vec<u8> = (1..=MAX_PPEM).filter(|p| wanted.get(usize::from(*p)).copied().unwrap_or(false)).collect();
    if sizes.len().saturating_mul(glyphs) > MAX_DRAWS {
        warnings.push(format!(
            "no hdmx, LTSH or VDMX table was written: {glyphs} glyphs at {} sizes is more than the {MAX_DRAWS} glyph draws allowed",
            sizes.len()
        ));
        return Ok(None);
    }

    let outlines = font.outline_glyphs();
    let unscaled = font.glyph_metrics(Size::unscaled(), LocationRef::default());
    let advances: Vec<f64> = (0..glyphs)
        .map(|g| {
            let gid = GlyphId::new(u32::try_from(g).unwrap_or(u32::MAX));
            unscaled.advance_width(gid).map(f64::from).filter(|a| a.is_finite()).unwrap_or(0.0)
        })
        .collect();
    let hinting = HintingOptions { engine: Engine::Interpreter, target: Target::Mono };
    // measures[size index][glyph]
    let mut measures: Vec<Vec<Measure>> = Vec::with_capacity(sizes.len());
    let mut failed_sizes = Vec::new();
    let mut failed_glyphs = 0usize;
    for &ppem in &sizes {
        let size = Size::new(f32::from(ppem));
        let instance = match HintingInstance::new(&outlines, size, LocationRef::default(), hinting.clone()) {
            Ok(i) => Some(i),
            Err(_) => {
                failed_sizes.push(ppem);
                None
            }
        };
        let mut row = Vec::with_capacity(glyphs);
        for (g, advance) in advances.iter().enumerate() {
            let linear = (advance * f64::from(ppem) / upem).round();
            let gid = GlyphId::new(u32::try_from(g).unwrap_or(u32::MAX));
            let Some(glyph) = outlines.get(gid) else {
                row.push(Measure { advance: to_pixels(linear), y: None });
                continue;
            };
            let mut pen = YBounds::default();
            let hinted = instance.as_ref().and_then(|i| glyph.draw(DrawSettings::hinted(i, false), &mut pen).ok());
            if instance.is_some() && hinted.is_none() {
                failed_glyphs = failed_glyphs.saturating_add(1);
            }
            let metrics = match hinted {
                Some(m) => Some(m),
                None => {
                    pen = YBounds::default();
                    glyph.draw(DrawSettings::unhinted(size, LocationRef::default()), &mut pen).ok()
                }
            };
            let width = metrics.and_then(|m| m.advance_width).map(f64::from).filter(|a| a.is_finite()).map_or(linear, f64::round);
            row.push(Measure { advance: to_pixels(width), y: pen.y });
        }
        measures.push(row);
    }
    if !failed_sizes.is_empty() {
        warnings.push(format!(
            "the font's programs failed at {} pixel sizes (first {}), so the device tables measure the glyphs unhinted there",
            failed_sizes.len(),
            failed_sizes.first().copied().unwrap_or(0)
        ));
    }
    if failed_glyphs > 0 {
        warnings.push(format!("{failed_glyphs} glyph programs failed at some size, so the device tables measure those glyphs unhinted there"));
    }
    let at = |ppem: u8| sizes.binary_search(&ppem).ok().and_then(|i| measures.get(i));

    // LTSH, and the sizes at which some glyph is not linear.
    let mut tables = DeviceTables::default();
    let mut ltsh_values = vec![1u8; glyphs];
    let mut nonlinear_sizes = [false; 256];
    if full_scan {
        for (g, value) in ltsh_values.iter_mut().enumerate() {
            let advance = advances.get(g).copied().unwrap_or(0.0);
            for ppem in (1..=MAX_PPEM).rev() {
                let Some(m) = at(ppem).and_then(|row| row.get(g)) else { continue };
                if !is_linear(advance, upem, ppem, m.advance) {
                    if let Some(n) = nonlinear_sizes.get_mut(usize::from(ppem)) {
                        *n = true;
                    }
                    if *value == 1 {
                        *value = ppem.saturating_add(1);
                    }
                }
            }
        }
        tables.nonlinear = ltsh_values.iter().any(|v| *v > 1);
    }
    if options.ltsh {
        let mut out = Vec::with_capacity(4 + glyphs);
        put_u16(&mut out, 0);
        put_u16(&mut out, u16::try_from(glyphs).unwrap_or(u16::MAX));
        out.extend_from_slice(&ltsh_values);
        tables.ltsh = Some(out);
    }

    if options.hdmx {
        if options.hdmx_sizes.is_none() {
            hdmx_sizes = (1..=MAX_PPEM).filter(|p| nonlinear_sizes.get(usize::from(*p)).copied().unwrap_or(false)).collect();
        }
        if hdmx_sizes.is_empty() {
            warnings.push("no hdmx table was written: every glyph's hinted width scales linearly at every size".into());
        } else {
            let mut clamped = false;
            let record = (2 + glyphs).div_ceil(4) * 4;
            let mut out = Vec::with_capacity(8 + record * hdmx_sizes.len());
            put_u16(&mut out, 0);
            put_u16(&mut out, u16::try_from(hdmx_sizes.len()).unwrap_or(u16::MAX));
            out.extend_from_slice(&u32::try_from(record).unwrap_or(u32::MAX).to_be_bytes());
            for &ppem in &hdmx_sizes {
                let row = at(ppem);
                let widths: Vec<u8> = (0..glyphs)
                    .map(|g| {
                        let w = row.and_then(|r| r.get(g)).map_or(0, |m| m.advance);
                        clamped |= w > 255;
                        u8::try_from(w).unwrap_or(u8::MAX)
                    })
                    .collect();
                out.push(ppem);
                out.push(widths.iter().copied().max().unwrap_or(0));
                out.extend_from_slice(&widths);
                out.resize(out.len() + record - 2 - glyphs, 0);
            }
            if clamped {
                warnings.push("some hdmx widths are wider than 255 pixels and were written as 255".into());
            }
            tables.hdmx = Some(out);
        }
    }

    if options.vdmx {
        let entries: Vec<(u8, i16, i16)> = (VDMX_FIRST_PPEM..=MAX_PPEM)
            .map(|ppem| {
                let (hi, lo) = at(ppem).into_iter().flatten().filter_map(|m| m.y).fold((0.0f64, 0.0f64), |(h, l), (mh, ml)| (h.max(mh), l.min(ml)));
                (ppem, to_i16(hi.ceil()), to_i16(lo.floor()))
            })
            .collect();
        let mut out = Vec::with_capacity(16 + 6 * entries.len());
        put_u16(&mut out, 1); // version
        put_u16(&mut out, 1); // groups
        put_u16(&mut out, 1); // ratios
        out.extend_from_slice(&[0, 0, 0, 0]); // charset 0 (all glyphs), ratio 0:0:0 (any)
        put_u16(&mut out, 12); // offset of the group
        put_u16(&mut out, u16::try_from(entries.len()).unwrap_or(u16::MAX));
        out.push(VDMX_FIRST_PPEM);
        out.push(MAX_PPEM);
        for (ppem, hi, lo) in entries {
            put_u16(&mut out, u16::from(ppem));
            out.extend_from_slice(&hi.to_be_bytes());
            out.extend_from_slice(&lo.to_be_bytes());
        }
        tables.vdmx = Some(out);
    }
    Ok(Some(tables))
}

fn to_pixels(w: f64) -> u16 {
    if w.is_finite() { w.clamp(0.0, f64::from(u16::MAX)) as u16 } else { 0 }
}

fn to_i16(v: f64) -> i16 {
    if v.is_finite() { v.clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16 } else { 0 }
}

fn put_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_be_bytes());
}

/// `compiled` with the device tables `options` asks for, replacing tables of the same tags passed
/// through from an opened font, and the `head` flag "instructions may alter advance width" set
/// when some glyph does not scale linearly.
pub(crate) fn add(compiled: &mut Compiled, options: &DeviceTableOptions) -> Result<(), CompileError> {
    let Some(tables) = compute(&compiled.bytes, options, &mut compiled.warnings)? else { return Ok(()) };
    let new: Vec<(Tag, Vec<u8>)> = [(b"hdmx", tables.hdmx), (b"LTSH", tables.ltsh), (b"VDMX", tables.vdmx)]
        .into_iter()
        .filter_map(|(tag, data)| data.map(|d| (Tag::new(tag), d)))
        .collect();
    if new.is_empty() && !tables.nonlinear {
        return Ok(());
    }
    let table_error = |e: String| CompileError::Table { table: "the font directory", message: e };
    let built = FontRef::new(&compiled.bytes).map_err(|e| table_error(e.to_string()))?;
    let mut builder = FontBuilder::new();
    for record in built.table_directory().table_records() {
        let tag = record.tag();
        let Some(data) = built.table_data(tag) else { continue };
        if new.iter().any(|(t, _)| *t == tag) {
            compiled.warnings.push(format!("the kept `{tag}` table was replaced by the one computed from the font's programs"));
            continue;
        }
        let mut bytes = data.as_bytes().to_vec();
        if tag == Tag::new(b"head")
            && tables.nonlinear
            && let Some(flags) = bytes.get_mut(16..18)
        {
            let v = u16::from_be_bytes([flags.first().copied().unwrap_or(0), flags.get(1).copied().unwrap_or(0)]) | HEAD_FLAG_NONLINEAR;
            flags.copy_from_slice(&v.to_be_bytes());
        }
        builder.add_raw(tag, bytes);
    }
    for (tag, data) in new {
        builder.add_raw(tag, data);
    }
    compiled.bytes = builder.build();
    Ok(())
}

#[cfg(test)]
mod tests;
