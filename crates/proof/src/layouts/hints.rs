//! The PostScript hints the `hints` layout draws: each glyph's stems with the hint-replacement
//! groups that use them, and the alignment zones of BlueValues. They are read from a `CFF ` table
//! through the decompiler's charstring reader; a `CFF2` font is made into the static `CFF ` font of
//! the proof's location first, so its stems and zones are those of that location. A TrueType font
//! has none.
//!
//! As in the reference script, a group is the set of stems one hint mask turns on; a glyph
//! without hint replacement has one group. Counter hints are not drawn.

use glyphcraft_decompile::type1::{PsFont, PsKind, PsOp, StemKind};
use glyphcraft_tables::convert::{ConvertOptions, ConvertTarget, PrepareOptions, convert_prepared};
use skrifa::{FontRef, Tag};

use crate::font::Face;

/// One stem hint: edges `pos` and `pos + width` in charstring order (a ghost hint has width −20
/// or −21).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Stem {
    pub horizontal: bool,
    pub pos: f64,
    pub width: f64,
}

/// A glyph's stems in declaration order and its hint-replacement groups (indices into `stems`).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct GlyphHints {
    pub stems: Vec<Stem>,
    pub groups: Vec<Vec<usize>>,
}

/// The hints of a font, by glyph id.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct FontHints {
    pub glyphs: Vec<GlyphHints>,
    /// BlueValues as `(bottom, top)` pairs, sorted.
    pub zones: Vec<(f64, f64)>,
    /// The font is CID-keyed, which moves the default baseline of a tile to −120.
    pub cid: bool,
}

impl FontHints {
    pub(crate) fn glyph(&self, gid: u32) -> Option<&GlyphHints> {
        self.glyphs.get(gid as usize)
    }
}

/// The hints of `face`; empty when the font has no `CFF ` or `CFF2` table or it cannot be read.
pub(crate) fn read(face: &Face<'_>) -> FontHints {
    if let Some(data) = face.font.table_data(Tag::new(b"CFF ")) {
        return from_table(data.as_bytes()).unwrap_or_default();
    }
    if face.font.table_data(Tag::new(b"CFF2")).is_none() {
        return FontHints::default();
    }
    instanced(face).unwrap_or_default()
}

/// [`read`] for a sheet that shows hints or does not: a CID-keyed font places its baseline and writes its `cidNNN`
/// glyph names by that either way. Only a `CFF ` table says so, so no other font is read for nothing.
pub(crate) fn read_for(face: &Face<'_>, shown: bool) -> FontHints {
    if shown || face.font.table_data(Tag::new(b"CFF ")).is_some() { read(face) } else { FontHints::default() }
}

fn from_table(data: &[u8]) -> Option<FontHints> {
    let mut warnings = Vec::new();
    glyphcraft_decompile::bare_cff::read_cff(data, &mut warnings).ok().map(|font| from_ps(&font))
}

/// The hints of a `CFF2` font at the face's location.
fn instanced(face: &Face<'_>) -> Option<FontHints> {
    let font = glyphcraft_tables::read(face.sfnt, 0).ok()?;
    let location = font.get(*b"fvar").map(|_| face.user_location.clone());
    let mut options = ConvertOptions::new(ConvertTarget::Cff);
    options.subroutinize = Some(false);
    let steps = PrepareOptions { location, ..PrepareOptions::default() };
    let converted = convert_prepared(&font, &options, &steps).ok()?;
    let table = FontRef::new(&converted.bytes).ok()?.table_data(Tag::new(b"CFF "))?;
    let mut hints = from_table(table.as_bytes())?;
    // Several Font DICTs make the converted table CID-keyed; the font itself is not, which the
    // tiles' default baseline goes by.
    hints.cid = false;
    Some(hints)
}

fn from_ps(font: &PsFont) -> FontHints {
    let mut zones: Vec<(f64, f64)> = font.private.blue_values.as_chunks::<2>().0.iter().map(|&[a, b]| (a, b)).collect();
    zones.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let glyphs = font
        .glyphs
        .iter()
        .map(|g| {
            let stems: Vec<Stem> = g.stems.iter().filter_map(stem).collect();
            let mut groups: Vec<Vec<usize>> = Vec::new();
            let mut current: Vec<usize> = Vec::new();
            for op in &g.ops {
                match op {
                    PsOp::NewHints => {
                        if !current.is_empty() {
                            groups.push(std::mem::take(&mut current));
                        }
                    }
                    PsOp::HStem { .. } | PsOp::VStem { .. } => {
                        let Some(s) = stem(op) else { continue };
                        if let Some(i) = stems.iter().position(|d| *d == s)
                            && !current.contains(&i)
                        {
                            current.push(i);
                        }
                    }
                    _ => {}
                }
            }
            if !current.is_empty() {
                groups.push(current);
            }
            GlyphHints { stems, groups }
        })
        .collect();
    FontHints { glyphs, zones, cid: font.kind == PsKind::CffCid }
}

/// A stem or ghost hint; `None` for a counter hint or another operation.
fn stem(op: &PsOp) -> Option<Stem> {
    match *op {
        PsOp::HStem { kind: StemKind::Counter, .. } | PsOp::VStem { kind: StemKind::Counter, .. } => None,
        PsOp::HStem { y, dy, .. } => Some(Stem { horizontal: true, pos: y, width: dy }),
        PsOp::VStem { x, dx, .. } => Some(Stem { horizontal: false, pos: x, width: dx }),
        _ => None,
    }
}
