//! The `raw` text view of `CFF ` and `CFF2`. `CFF ` is listed as AFDKO spot prints it at its
//! default level 4 (`CFF_Dump` and `CFF_dumpfi` in `c/spot/CFF_.c`; Apache-2.0, Copyright 2014
//! Adobe Systems Incorporated): the table header line and the font information the CFF reader
//! keeps from the Name INDEX and the Top DICT, one field per line.
//!
//! spot prints nothing more in text: its other `CFF_` levels draw glyphs into PostScript proofs.
//! The INDEXes, the DICTs and the charstrings are in the `literal` view ([`super::cff_literal`],
//! `tx -dcf`).
//!
//! spot does not read `CFF2`. Its `raw` listing here keeps spot's layout for the fields a CFF2
//! table has: the units per em, the variation store's axes and regions, the font dicts and the
//! glyph count.
//!
//! Fields the CFF reader keeps but this listing cannot see in the table follow the reader's
//! defaults: a missing string prints empty, a missing number its Top DICT default. The obsolete
//! multiple-master fields (`MultipleMaster`, `nAxes` and the lines after it in spot) are not
//! listed.

use super::Out;
use super::cff_literal::g;
use super::spot::header;
use super::txdump::{CffStrings, Operand, cff_index, parse_dict};
use crate::sfnt::{SfntFont, Tag};
use crate::{Result, TablesError};

/// Most XUID numbers listed; the CFF reader keeps this many.
const MAX_XUID: usize = 16;

/// The raw listing of `tag`; `None` for tags this module does not cover.
pub(super) fn raw(font: &SfntFont, tag: Tag, offsets: &[(Tag, u32)]) -> Result<Option<String>> {
    if !matches!(&tag, b"CFF " | b"CFF2") {
        return Ok(None);
    }
    let data = font.get(tag).ok_or_else(|| TablesError::MissingTable(crate::sfnt::tag_str(tag)))?;
    let offset = offsets.iter().find(|(t, _)| *t == tag).map_or(0, |(_, o)| *o);
    let mut out = Out::new();
    if &tag == b"CFF " {
        cff(data, offset, &mut out)?;
    } else {
        cff2(data, offset, &mut out)?;
    }
    Ok(Some(out.text))
}

fn bad(what: &str) -> TablesError {
    TablesError::invalid(format!("the '{what}' table cannot be read"))
}

fn first(ops: &[(u16, Vec<Operand>)], op: u16) -> Option<&[Operand]> {
    ops.iter().find(|(o, _)| *o == op).map(|(_, v)| v.as_slice())
}

/// Operand `k` of `op`, or `default` when the DICT does not set it.
fn num(ops: &[(u16, Vec<Operand>)], op: u16, k: usize, default: f64) -> f64 {
    first(ops, op).and_then(|v| v.get(k)).map_or(default, |o| if o.0.is_finite() { o.0 } else { default })
}

/// A number as C prints it with `%hd` after the CFF reader stored it in a 16-bit field.
fn short(v: f64) -> i16 {
    v as i64 as i16
}

/// A 16.16 fixed-point value as spot's `DLF` prints it: `%.3f (%08x)`.
fn fixed(v: f64) -> String {
    let f = (v * 65536.0).round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32;
    format!("{:.3} ({:08x})", f64::from(f) / 65536.0, f as u32)
}

/// Units per em from the Top DICT's FontMatrix: the reciprocal of its first entry, rounded;
/// 1000 without one.
fn units_per_em(ops: &[(u16, Vec<Operand>)]) -> u16 {
    let a = num(ops, 1207, 0, 0.001);
    if a == 0.0 {
        return 1000;
    }
    let upem = (1.0 / a).abs().round();
    if upem.is_finite() { upem.min(f64::from(u16::MAX)) as u16 } else { 1000 }
}

/// `CFF `: spot's `CFF_Dump` at level 4.
pub(super) fn cff(d: &[u8], offset: u32, out: &mut Out) -> Result<()> {
    const WHAT: &str = "CFF ";
    let hdr = usize::from(*d.get(2).ok_or_else(|| bad(WHAT))?);
    let (names, after) = cff_index(d, hdr, false).ok_or_else(|| bad(WHAT))?;
    let (tops, after) = cff_index(d, after, false).ok_or_else(|| bad(WHAT))?;
    let (strings, _) = cff_index(d, after, false).ok_or_else(|| bad(WHAT))?;
    let top = tops.first().copied().ok_or_else(|| TablesError::invalid("the CFF table has no Top DICT"))?;
    let ops = parse_dict(top);
    let s = CffStrings { strings };
    // A string the DICT does not set prints empty, as spot prints the reader's undefined SID.
    let string = |op: u16, k: usize| first(&ops, op).and_then(|v| v.get(k)).map(|o| s.get(o.0)).unwrap_or_default();

    out.line(&header("CFF_", offset))?;
    let name = names.first().map(|n| String::from_utf8_lossy(n).into_owned()).unwrap_or_default();
    out.line(&format!("FontName    =<{name}>"))?;
    out.line(&format!("version     =<{}>", string(0, 0)))?;
    out.line(&format!("Notice      =<{}>", string(1, 0)))?;
    out.line(&format!("Copyright   =<{}>", string(1200, 0)))?;
    out.line(&format!("FamilyName  =<{}>", string(3, 0)))?;
    out.line(&format!("FullName    =<{}>", string(2, 0)))?;
    let bbox = |k: usize| short(num(&ops, 5, k, 0.0).round());
    out.line(&format!("FontBBox    =[{} {} {} {}]", bbox(0), bbox(1), bbox(2), bbox(3)))?;
    out.line(&format!("unitsPerEm  ={}", units_per_em(&ops) as i16))?;
    out.line(&format!("isFixedPitch={}", short(num(&ops, 1201, 0, 0.0))))?;
    out.line(&format!("ItalicAngle ={}", fixed(num(&ops, 1202, 0, 0.0))))?;
    out.line(&format!("UnderlinePosition ={}", short(num(&ops, 1203, 0, -100.0))))?;
    out.line(&format!("UnderlineThickness={}", short(num(&ops, 1204, 0, 50.0))))?;
    if let Some(id) = first(&ops, 13).and_then(|v| v.first()) {
        let id = id.0 as i64 as u32;
        if id != 4_000_000 {
            out.line(&format!("UniqueID    ={id}"))?;
        }
    }
    if let Some(xuid) = first(&ops, 14).filter(|v| !v.is_empty()) {
        out.push("XUID        =")?;
        for v in xuid.iter().take(MAX_XUID) {
            out.push(&format!("{} ", v.0 as i64 as u32))?;
        }
        out.line("")?;
    }
    out.line(&format!("Encoding    ={}", short(num(&ops, 16, 0, 0.0))))?;
    out.line(&format!("charset     ={}", short(num(&ops, 15, 0, 0.0))))?;
    if first(&ops, 1230).is_some() {
        out.line(&format!("version     ={}", g(num(&ops, 1231, 0, 0.0))))?;
        out.line(&format!("registry    =<{}>", string(1230, 0)))?;
        out.line(&format!("ordering    =<{}>", string(1230, 1)))?;
        out.line(&format!("supplement  ={}", short(num(&ops, 1230, 2, 0.0))))?;
        out.line("vOrig       =(0, 0)")?;
    }
    let glyphs = charstring_count(d, &ops, false).ok_or_else(|| bad(WHAT))?;
    out.line(&format!("nGlyphs     ={}", glyphs as u16))
}

/// The number of charstrings: the item count of the INDEX the Top DICT's CharStrings points at, 0
/// without the operator; `None` when the INDEX cannot be read.
fn charstring_count(d: &[u8], ops: &[(u16, Vec<Operand>)], cff2: bool) -> Option<usize> {
    let Some(at) = first(ops, 17).and_then(|v| v.first()).map(|o| o.0) else { return Some(0) };
    if !(0.0..=crate::limits::MAX_SFNT as f64).contains(&at) {
        return None;
    }
    cff_index(d, at as usize, cff2).map(|(items, _)| items.len())
}

fn be(d: &[u8], at: usize, n: usize) -> Option<usize> {
    let mut v = 0usize;
    for b in d.get(at..at.checked_add(n)?)? {
        v = (v << 8) | usize::from(*b);
    }
    Some(v)
}

/// `CFF2`: the fields of spot's CFF listing that a CFF2 table has, and its variation store.
pub(super) fn cff2(d: &[u8], offset: u32, out: &mut Out) -> Result<()> {
    const WHAT: &str = "CFF2";
    let major = be(d, 0, 1).ok_or_else(|| bad(WHAT))?;
    let minor = be(d, 1, 1).ok_or_else(|| bad(WHAT))?;
    let hdr = be(d, 2, 1).ok_or_else(|| bad(WHAT))?;
    let len = be(d, 3, 2).ok_or_else(|| bad(WHAT))?;
    let top = d.get(hdr..hdr.saturating_add(len)).ok_or_else(|| bad(WHAT))?;
    let ops = parse_dict(top);
    let offset_of = |op: u16| {
        first(&ops, op).and_then(|v| v.first()).map(|o| o.0).filter(|v| (0.0..=crate::limits::MAX_SFNT as f64).contains(v)).map(|v| v as usize)
    };

    out.line(&header(WHAT, offset))?;
    out.line(&format!("version     ={major}.{minor}"))?;
    out.line(&format!("unitsPerEm  ={}", units_per_em(&ops) as i16))?;
    // The variation store: its length, then an ItemVariationStore.
    if let Some(at) = offset_of(24) {
        let ivs = at.saturating_add(2);
        let regions_at = be(d, ivs + 2, 4).ok_or_else(|| bad(WHAT))?;
        let axes = be(d, ivs.saturating_add(regions_at), 2).ok_or_else(|| bad(WHAT))?;
        let regions = be(d, ivs.saturating_add(regions_at).saturating_add(2), 2).ok_or_else(|| bad(WHAT))?;
        let data_count = be(d, ivs + 6, 2).ok_or_else(|| bad(WHAT))?;
        out.line(&format!("nAxes       ={axes}"))?;
        out.line(&format!("nRegions    ={regions}"))?;
        out.line(&format!("nVarData    ={data_count}"))?;
        for k in 0..data_count {
            let data_at = be(d, ivs + 8 + 4 * k, 4).ok_or_else(|| bad(WHAT))?;
            let n = be(d, ivs.saturating_add(data_at).saturating_add(4), 2).ok_or_else(|| bad(WHAT))?;
            out.push(&format!("vsindex[{k}]  ="))?;
            for r in 0..n {
                let region = be(d, ivs.saturating_add(data_at).saturating_add(6 + 2 * r), 2).ok_or_else(|| bad(WHAT))?;
                out.push(&format!("{region} "))?;
            }
            out.line("")?;
        }
    }
    if let Some(at) = offset_of(1236) {
        let (fds, _) = cff_index(d, at, true).ok_or_else(|| bad(WHAT))?;
        out.line(&format!("nFontDicts  ={}", fds.len()))?;
    }
    let glyphs = charstring_count(d, &ops, true).ok_or_else(|| bad(WHAT))?;
    out.line(&format!("nGlyphs     ={}", glyphs as u16))
}
