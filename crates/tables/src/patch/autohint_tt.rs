//! Writing TrueType hinting into a compiled font (row `autohint.tt.runFont`): the glyph programs,
//! `cvt `, `fpgm`, `prep`, `gasp` and `maxp` limits the autohinter made for the font's own `glyf`
//! points (`glyphcraft_compile::tt_hints::autohint_outlines`).
//!
//! | Part of the font | What happens |
//! |---|---|
//! | a selected simple glyph | its program is replaced, or removed when the autohinter has none for it; points, flags and bounds keep their bytes |
//! | a selected composite | its program is removed; the components stay |
//! | a glyph not selected | keeps its bytes, except a program that needs font programs the run replaces, which is removed |
//! | `cvt `, `fpgm`, `prep`, `gasp`, `TTFA` | replaced; a `TTFA` of an earlier run is removed when none is asked for |
//! | `maxp` | the seven hinting limits: those of the new programs, or the larger of the old and the new when a glyph keeps its program |
//! | `head` | flags bits 2 and 3 set, bit 4 (programs change advances) cleared unless a glyph keeps its program; `indexToLocFormat` when `loca` needs long offsets |
//! | `hdmx`, `LTSH`, `VDMX` | removed: they describe the old hinting |
//! | `name` | only for the options that ask: the version note in ID 5, the family suffix |
//! | every other table | its bytes |
//!
//! [`remove_tt_hinting`] is the same without new programs, for the autohinter's Dehint option.
//! Writing the result again with the same programs gives the same bytes.

use std::borrow::Cow;
use std::collections::BTreeMap;

use glyphcraft_compile::info::NameRecord;
use glyphcraft_compile::outline::Prepared;
use glyphcraft_compile::tt_hints::{TtHinting, add_family_suffix, uses_font_programs, without_version_note};
use read_fonts::tables::glyf::{CurvePoint, Glyph as RawGlyph};
use read_fonts::{FontData, FontRead};
use write_fonts::tables::glyf::{Contour, SimpleGlyph};

use super::{be_u16, be_u32, gasp_table, glyph_ranges, missing, names, put, short};
use crate::dehint::{join_glyphs, simple_data_end, strip_glyph};
use crate::outlines::MAX_GLYPH_POINTS;
use crate::sfnt::{SfntFont, Tag};
use crate::{Result, TablesError};

const GLYF: Tag = *b"glyf";
const MAXP: Tag = *b"maxp";
const HEAD: Tag = *b"head";
const NAME: Tag = *b"name";
/// Tables that hold values measured with the font's old programs.
const MEASURED_TABLES: [Tag; 3] = [*b"hdmx", *b"LTSH", *b"VDMX"];
/// The font programs and their values.
const PROGRAM_TABLES: [Tag; 3] = [*b"cvt ", *b"fpgm", *b"prep"];
/// Where `maxp` keeps `maxZones`, the first of its seven hinting limits, and the last of them,
/// `maxSizeOfInstructions`.
const MAX_ZONES_AT: usize = 14;
const MAX_INSTRUCTIONS_AT: usize = 26;
/// `head.flags`: programs may depend on the size; sizes are whole pixels; programs may change
/// advance widths.
const DEPENDS_ON_SIZE: u16 = 0x0004;
const INTEGER_PPEM: u16 = 0x0008;
const ALTERS_ADVANCES: u16 = 0x0010;

/// A glyph of the font as the autohinter takes it.
#[derive(Clone, Debug, PartialEq)]
pub enum TtOutline {
    /// No contour.
    Empty,
    /// Its points, in the font's order.
    Simple(Prepared),
    Composite,
}

/// The font with new hinting.
#[derive(Clone, Debug, PartialEq)]
pub struct TtHinted {
    pub font: SfntFont,
    /// Glyphs not selected that lost a program written for the font programs the run replaced.
    pub dropped: Vec<usize>,
    /// Glyphs not selected that keep their own program.
    pub kept: Vec<usize>,
}

/// Every glyph's outline, by glyph id. A font without `glyf` outlines and a variable font are
/// refused, as is a font with a glyph that cannot be read.
pub fn tt_outlines(font: &SfntFont) -> Result<Vec<TtOutline>> {
    let glyf = checked_glyf(font)?;
    let bad = |gid: usize| TablesError::invalid(format!("glyph {gid} cannot be read"));
    glyph_ranges(font)?
        .into_iter()
        .enumerate()
        .map(|(gid, (start, end))| {
            let data = glyf.get(start..end).ok_or_else(|| outside(gid))?;
            if contours(data) == 0 {
                return Ok(TtOutline::Empty);
            }
            let simple = match RawGlyph::read(FontData::new(data)).map_err(|_| bad(gid))? {
                RawGlyph::Composite(_) => return Ok(TtOutline::Composite),
                RawGlyph::Simple(simple) => simple,
            };
            let points: Vec<CurvePoint> = simple.points().collect();
            if points.len() > MAX_GLYPH_POINTS {
                return Err(bad(gid));
            }
            let mut list = Vec::new();
            let mut from = 0usize;
            for last in simple.end_pts_of_contours() {
                let to = usize::from(last.get()).saturating_add(1);
                list.push(Contour::from(points.get(from..to).ok_or_else(|| bad(gid))?.to_vec()));
                from = to;
            }
            Ok(TtOutline::Simple(Prepared::Points(SimpleGlyph { contours: list, ..SimpleGlyph::default() })))
        })
        .collect()
}

fn outside(gid: usize) -> TablesError {
    TablesError::invalid(format!("glyph {gid} lies outside the glyf table"))
}

/// The `glyf` table of a font whose programs can be replaced.
fn checked_glyf(font: &SfntFont) -> Result<&[u8]> {
    if [*b"fvar", *b"gvar", *b"cvar"].iter().any(|t| font.get(*t).is_some()) {
        return Err(TablesError::Unsupported(
            "hinting a variable TrueType font file: autohint its source, or make a static instance and hint that".into(),
        ));
    }
    font.get(GLYF).ok_or_else(|| missing(GLYF))
}

/// The font with `hinting` in place of its own. `selected` says which glyphs were hinted;
/// `hinting.glyphs` holds the program of each of those that has one, by glyph id.
pub fn set_tt_hinting(font: &SfntFont, hinting: &TtHinting, selected: &dyn Fn(usize) -> bool) -> Result<TtHinted> {
    let cvt: Vec<u8> = hinting.cvt.iter().flat_map(|v| v.to_be_bytes()).collect();
    let tables = [cvt.as_slice(), hinting.fpgm.as_slice(), hinting.prep.as_slice()];
    let same_programs = PROGRAM_TABLES.iter().zip(tables).all(|(tag, new)| font.get(*tag).unwrap_or_default() == new);
    let programs: BTreeMap<usize, &[u8]> = hinting.glyphs.iter().map(|(gid, g)| (*gid, g.instructions.as_slice())).collect();
    let Rewritten { mut font, dropped, kept, longest } = rewrite(font, &programs, selected, same_programs)?;
    for (tag, data) in PROGRAM_TABLES.iter().zip(tables) {
        set_or_remove(&mut font, *tag, data);
    }
    font.insert(*b"gasp", gasp_table(&glyphcraft_compile::gasp::hinted_ranges())?);
    set_or_remove(&mut font, *b"TTFA", hinting.ttfa.as_deref().unwrap_or_default());
    for tag in MEASURED_TABLES {
        font.remove(tag);
    }
    let l = &hinting.limits;
    let limits =
        [l.max_zones.max(1), l.max_twilight_points, l.max_storage, l.max_function_defs, l.max_instruction_defs, l.max_stack_elements, longest];
    set_limits(&mut font, limits, !kept.is_empty())?;
    set_head_flags(&mut font, |flags| {
        let cleared = if kept.is_empty() { flags & !ALTERS_ADVANCES } else { flags };
        cleared | DEPENDS_ON_SIZE | INTEGER_PPEM
    })?;
    rename(&mut font, hinting.version_suffix.as_deref(), hinting.family_suffix.as_deref())?;
    Ok(TtHinted { font, dropped, kept })
}

/// The font without the programs of the selected glyphs. When no other glyph has one, the font
/// programs, the tables measured with them and `TTFA` go too, the `maxp` hinting limits are
/// reset and `head.flags` bits 2 and 4 cleared; `gasp` stays.
pub fn remove_tt_hinting(font: &SfntFont, selected: &dyn Fn(usize) -> bool) -> Result<TtHinted> {
    let Rewritten { mut font, dropped, kept, .. } = rewrite(font, &BTreeMap::new(), selected, true)?;
    if kept.is_empty() {
        for tag in PROGRAM_TABLES.iter().chain(&MEASURED_TABLES).chain([b"TTFA"]) {
            font.remove(*tag);
        }
        set_limits(&mut font, [1, 0, 0, 0, 0, 0, 0], false)?;
        set_head_flags(&mut font, |flags| flags & !(DEPENDS_ON_SIZE | ALTERS_ADVANCES))?;
        rename(&mut font, None, None)?;
    }
    Ok(TtHinted { font, dropped, kept })
}

fn set_or_remove(font: &mut SfntFont, tag: Tag, data: &[u8]) {
    if data.is_empty() {
        font.remove(tag);
    } else {
        font.insert(tag, data.to_vec());
    }
}

struct Rewritten {
    font: SfntFont,
    dropped: Vec<usize>,
    kept: Vec<usize>,
    /// The length of the longest glyph program written.
    longest: u16,
}

/// The font with `programs` (by glyph id, none for a glyph left out) in its selected glyphs. The program of
/// another glyph stays when `same_programs` says the font programs do not change, or when it does
/// without them.
fn rewrite(font: &SfntFont, programs: &BTreeMap<usize, &[u8]>, selected: &dyn Fn(usize) -> bool, same_programs: bool) -> Result<Rewritten> {
    let glyf = checked_glyf(font)?;
    let ranges = glyph_ranges(font)?;
    let (mut dropped, mut kept) = (Vec::new(), Vec::new());
    let mut longest = 0usize;
    let mut pieces: Vec<Cow<'_, [u8]>> = Vec::with_capacity(ranges.len());
    for (gid, (start, end)) in ranges.into_iter().enumerate() {
        let data = glyf.get(start..end).ok_or_else(|| outside(gid))?;
        let own = program(data, gid)?;
        if selected(gid) {
            let new = programs.get(&gid).copied().unwrap_or_default();
            longest = longest.max(new.len());
            pieces.push(with_program(data, own, new, gid)?);
        } else if own.is_empty() {
            pieces.push(Cow::Borrowed(data));
        } else if same_programs || !uses_font_programs(own) {
            longest = longest.max(own.len());
            kept.push(gid);
            pieces.push(Cow::Borrowed(data));
        } else {
            dropped.push(gid);
            pieces.push(with_program(data, own, &[], gid)?);
        }
    }
    let mut out = font.clone();
    let head = font.get(HEAD).ok_or_else(|| missing(HEAD))?;
    let long = be_u16(head, 50).ok_or_else(|| short(HEAD, "indexToLocFormat"))? != 0;
    let (glyf, loca, use_long) = join_glyphs(&pieces, long)?;
    if use_long != long {
        let mut head = head.to_vec();
        put(&mut head, 50, &1u16.to_be_bytes()).ok_or_else(|| short(HEAD, "indexToLocFormat"))?;
        out.insert(HEAD, head);
    }
    out.insert(GLYF, glyf);
    out.insert(*b"loca", loca);
    Ok(Rewritten { font: out, dropped, kept, longest: u16::try_from(longest).unwrap_or(u16::MAX) })
}

fn cut(gid: usize) -> TablesError {
    TablesError::invalid(format!("glyph {gid} is cut short"))
}

/// The number of contours of a glyph's data, negative for a composite; 0 also for a glyph without
/// data or without room for a program.
fn contours(data: &[u8]) -> i16 {
    if data.len() < 12 { 0 } else { be_u16(data, 0).map_or(0, |v| v as i16) }
}

/// The program in a glyph's data, empty when it has none.
fn program(data: &[u8], gid: usize) -> Result<&[u8]> {
    let at = match contours(data) {
        0 => return Ok(&[]),
        n if n > 0 => 10 + 2 * usize::from(n.unsigned_abs()),
        // Without its program a composite ends where the program's length stood.
        _ => match strip_glyph(data, gid)? {
            Some(stripped) => stripped.len(),
            None => return Ok(&[]),
        },
    };
    let length = usize::from(be_u16(data, at).ok_or_else(|| cut(gid))?);
    data.get(at + 2..at + 2 + length).ok_or_else(|| cut(gid))
}

/// A glyph's data with `new` in place of its program `own`; the padding after a rewritten glyph
/// is left to `loca`'s. A composite can only lose its program.
fn with_program<'a>(data: &'a [u8], own: &[u8], new: &[u8], gid: usize) -> Result<Cow<'a, [u8]>> {
    let count = contours(data);
    if count == 0 || (own.is_empty() && new.is_empty()) {
        return Ok(Cow::Borrowed(data));
    }
    if count < 0 {
        return Ok(strip_glyph(data, gid)?.map_or(Cow::Borrowed(data), Cow::Owned));
    }
    let count = usize::from(count.unsigned_abs());
    let at = 10 + 2 * count;
    let points = usize::from(be_u16(data, at - 2).ok_or_else(|| cut(gid))?) + 1;
    let flags_at = at + 2 + own.len();
    let end = simple_data_end(data, flags_at, points).ok_or_else(|| cut(gid))?;
    let length = u16::try_from(new.len()).map_err(|_| TablesError::TooLarge { what: "a glyph program", limit: usize::from(u16::MAX) })?;
    let mut out = data.get(..at).ok_or_else(|| cut(gid))?.to_vec();
    out.extend(length.to_be_bytes());
    out.extend_from_slice(new);
    out.extend_from_slice(data.get(flags_at..end).ok_or_else(|| cut(gid))?);
    Ok(Cow::Owned(out))
}

/// Writes the seven hinting limits of `maxp`, from `maxZones` on; with `raise` the first six are
/// never lowered, since programs of an earlier run remain.
fn set_limits(font: &mut SfntFont, limits: [u16; 7], raise: bool) -> Result<()> {
    let mut maxp = font.get(MAXP).ok_or_else(|| missing(MAXP))?.to_vec();
    if be_u32(&maxp, 0) != Some(0x0001_0000) {
        return Err(TablesError::invalid("the maxp table is not of version 1.0, which TrueType outlines need"));
    }
    for (at, new) in (MAX_ZONES_AT..=MAX_INSTRUCTIONS_AT).step_by(2).zip(limits) {
        let old = be_u16(&maxp, at).ok_or_else(|| short(MAXP, "maxSizeOfInstructions"))?;
        let value = if raise && at != MAX_INSTRUCTIONS_AT { new.max(old) } else { new };
        put(&mut maxp, at, &value.to_be_bytes()).ok_or_else(|| short(MAXP, "maxSizeOfInstructions"))?;
    }
    font.insert(MAXP, maxp);
    Ok(())
}

fn set_head_flags(font: &mut SfntFont, change: impl FnOnce(u16) -> u16) -> Result<()> {
    let mut head = font.get(HEAD).ok_or_else(|| missing(HEAD))?.to_vec();
    let flags = be_u16(&head, 16).ok_or_else(|| short(HEAD, "flags"))?;
    put(&mut head, 16, &change(flags).to_be_bytes()).ok_or_else(|| short(HEAD, "flags"))?;
    font.insert(HEAD, head);
    Ok(())
}

/// Replaces the autohinter's note at the end of the version strings by `version` (`None`: only
/// removes it) and adds the family `suffix`, unless every family name ends with it already. The
/// table keeps its bytes when no text changes; a record whose encoding cannot be written, or
/// cannot hold the text, stays as it is.
fn rename(font: &mut SfntFont, version: Option<&str>, suffix: Option<&str>) -> Result<()> {
    let Some(data) = font.get(NAME) else { return Ok(()) };
    let (format, mut records, tags) = match names::parse(data) {
        Ok(parsed) => parsed,
        // A table that cannot be read matters only when there is something to write.
        Err(_) if version.is_none() && suffix.is_none() => return Ok(()),
        Err(e) => return Err(e),
    };
    // The records with readable text, each with its place in the table.
    let mut texts: Vec<(usize, NameRecord)> = Vec::new();
    for (i, r) in records.iter().enumerate() {
        if let Some(text) = &r.text {
            texts.push((i, NameRecord { platform: r.platform, encoding: r.encoding, language: r.language, id: r.id, text: text.clone() }));
        }
    }
    let (places, mut texts): (Vec<usize>, Vec<NameRecord>) = texts.into_iter().unzip();
    for r in texts.iter_mut().filter(|r| r.id == 5) {
        let text = format!("{}{}", without_version_note(&r.text), version.unwrap_or_default());
        if text.chars().count() <= glyphcraft_compile::info::MAX_NAME_CHARS {
            r.text = text;
        }
    }
    if let Some(suffix) = suffix
        && !(texts.iter().any(|r| r.id == 1) && texts.iter().filter(|r| r.id == 1).all(|r| r.text.ends_with(suffix)))
    {
        add_family_suffix(&mut texts, suffix);
    }
    let mut changed = false;
    for (place, new) in places.into_iter().zip(texts) {
        let Some(r) = records.get_mut(place) else { continue };
        if r.text.as_deref() != Some(new.text.as_str())
            && let Some(raw) = r.encode(&new.text)
        {
            r.raw = raw;
            r.text = Some(new.text);
            changed = true;
        }
    }
    if changed {
        font.insert(NAME, names::write(format, &records, &tags)?);
    }
    Ok(())
}

#[cfg(test)]
#[path = "autohint_tt_tests.rs"]
mod tests;
