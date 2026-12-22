//! CFF masters merged into `CFF2`, as fontTools' `varLib.cff` merges them (MIT License,
//! Copyright (c) 2017 Google Inc. and the fontTools authors).
//!
//! Each master's charstrings are read into path steps, hints and widths. So that the masters are
//! matched, refused and left out exactly as TrueType masters are ([`super::glyphs`]), each
//! outline is also presented as a list of points.

use glyphcraft_cff::{CharstringHints, PathOp, PrivateDict};
use glyphcraft_compile::var::VarValue;
use glyphcraft_compile::var::cff2::{CompiledSources, MasterPrivate, cff2_from_compiled, write};
use glyphcraft_compile::var::gvar::{Models, SourceOutlines};
use glyphcraft_decompile::bare_cff::read_cff;
use glyphcraft_decompile::type1::PsKind;

use super::glyphs::MasterGlyphs;
use super::{Master, bad, compile_error, value};
use crate::convert::{cff_private, draw, hints};
use crate::instance::glyf::{Glyph, Simple, has_outline};
use crate::instance::static_tables::u16_at;
use crate::reorder::names::write_post_v2;
use crate::sfnt::SfntFont;
use crate::{Result, TablesError};

/// One master's `CFF ` table, by glyph id.
pub(super) struct CffGlyphs {
    paths: Vec<Vec<PathOp>>,
    hints: Vec<Option<CharstringHints>>,
    private: PrivateDict,
}

/// Reads the `CFF ` table of `font`, a font of `units_per_em` units, and the point lists that
/// stand for its outlines.
pub(super) fn read(font: &SfntFont, units_per_em: u16) -> Result<(CffGlyphs, Vec<Glyph>)> {
    let data = font.get(*b"CFF ").ok_or_else(|| bad("the font has no 'CFF ' table"))?;
    let mut warnings = Vec::new();
    let ps = read_cff(data, &mut warnings).map_err(|e| bad(e.to_string()))?;
    if let Some(w) = warnings.iter().find(|w| w.contains("could not be read")) {
        return Err(bad(w.clone()));
    }
    if ps.kind == PsKind::CffCid {
        return Err(TablesError::Unsupported("a variable font from CID-keyed CFF masters".into()));
    }
    let unit = 1.0 / f64::from(units_per_em.max(1));
    if let Some(m) = ps.top.font_matrix
        && m.iter().zip([unit, 0.0, 0.0, unit, 0.0, 0.0]).any(|(a, b)| (a - b).abs() > unit * 1e-3)
    {
        return Err(TablesError::Unsupported("a CFF FontMatrix other than one unit per font unit".into()));
    }
    let mut paths = Vec::with_capacity(ps.glyphs.len());
    let mut all_hints = Vec::with_capacity(ps.glyphs.len());
    let mut glyphs = Vec::with_capacity(ps.glyphs.len());
    for g in &ps.glyphs {
        let (path, seac) = draw(&g.ops);
        if seac.is_some() {
            return Err(TablesError::Unsupported(format!("the accented (seac) glyph `{}`", g.name)));
        }
        glyphs.push(as_points(&path).ok_or_else(|| bad(format!("glyph `{}` has more than 65,536 points", g.name)))?);
        all_hints.push(hints(&g.ops).filter(|h| !h.h_stems.is_empty() || !h.v_stems.is_empty()));
        paths.push(path);
    }
    Ok((CffGlyphs { paths, hints: all_hints, private: cff_private(&ps.private) }, glyphs))
}

/// `path` as a glyph of points: every point of every step, a control point marked as cubic.
fn as_points(path: &[PathOp]) -> Option<Glyph> {
    const ON: u8 = 0x01;
    const CUBIC: u8 = 0x80;
    let (mut points, mut flags, mut end_pts) = (Vec::new(), Vec::new(), Vec::new());
    let end = |points: &[(f64, f64)], end_pts: &mut Vec<u16>| -> Option<()> {
        if let Some(last) = points.len().checked_sub(1) {
            end_pts.push(u16::try_from(last).ok()?);
        }
        Some(())
    };
    for op in path {
        match *op {
            PathOp::MoveTo(p) => {
                end(&points, &mut end_pts)?;
                points.push(p);
                flags.push(ON);
            }
            PathOp::LineTo(p) => {
                points.push(p);
                flags.push(ON);
            }
            PathOp::CurveTo(a, b, c) => {
                points.extend([a, b, c]);
                flags.extend([CUBIC, CUBIC, ON]);
            }
        }
    }
    end(&points, &mut end_pts)?;
    if points.is_empty() {
        return Some(Glyph::Empty);
    }
    let start = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
    let bbox = points.iter().fold(start, |b, p| [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)]).map(|v| v.round() as i16);
    Some(Glyph::Simple(Simple { bbox, end_pts, instructions: Vec::new(), flags, points }))
}

/// The y of each glyph's vertical origin where the default master has a `VORG` table, varying
/// between the masters (the default first) that have one and draw the glyph.
pub(super) fn vertical_origins(masters: &[&Master], read: &[MasterGlyphs], models: &mut Models) -> Result<Option<Vec<VarValue>>> {
    let Some(default) = read.first() else { return Ok(None) };
    if masters.first().is_none_or(|m| m.font.get(*b"VORG").is_none()) {
        return Ok(None);
    }
    // Per master, the default origin and the listed ones.
    let tables: Vec<Option<(u16, std::collections::HashMap<usize, u16>)>> = masters
        .iter()
        .map(|m| {
            let t = m.font.get(*b"VORG")?;
            let count = usize::from(u16_at(t, 6)?);
            let listed = (0..count).filter_map(|i| Some((usize::from(u16_at(t, 8 + 4 * i)?), u16_at(t, 10 + 4 * i)?))).collect();
            Some((u16_at(t, 4)?, listed))
        })
        .collect();
    let mut out = Vec::with_capacity(default.glyphs.len());
    for (gid, own) in default.glyphs.iter().enumerate() {
        let (mut locations, mut values) = (Vec::new(), Vec::new());
        for (k, ((master, r), table)) in masters.iter().zip(read).zip(&tables).enumerate() {
            let (Some((id, glyph)), Some((standard, listed))) = (r.glyph(gid), table) else { continue };
            if k > 0 && has_outline(own) && !has_outline(glyph) {
                continue;
            }
            locations.push(master.location.clone());
            values.push(f64::from(listed.get(&id).copied().unwrap_or(*standard) as i16));
        }
        out.push(value(models, &locations, &values, || format!("the vertical origin of glyph `{}`", default.name(gid)))?);
    }
    Ok(Some(out))
}

/// Replaces the `CFF ` table of `out` (the default master's font) with the `CFF2` table of the
/// masters (the default first), and names the glyphs in `post`, which `CFF2` does not.
/// `outlines` says which masters draw each glyph.
pub(super) fn install(
    out: &mut SfntFont,
    masters: &[&Master],
    read: &[MasterGlyphs],
    outlines: &[SourceOutlines],
    axis_count: u16,
    units_per_em: u16,
    warnings: &mut Vec<String>,
) -> Result<()> {
    let missing = || bad("a master of a glyph is not one of the masters");
    let mut glyphs = Vec::with_capacity(outlines.len());
    for (gid, outline) in outlines.iter().enumerate() {
        let mut glyph = CompiledSources { glyph: outline.glyph.clone(), locations: outline.locations.clone(), ..Default::default() };
        for location in &outline.locations {
            let k = masters.iter().position(|m| m.location == *location).ok_or_else(missing)?;
            let r = read.get(k).ok_or_else(missing)?;
            let id = r.ids.get(gid).copied().flatten().ok_or_else(missing)?;
            let cff = r.cff.as_ref().ok_or_else(missing)?;
            glyph.ops.push(cff.paths.get(id).cloned().ok_or_else(missing)?);
            glyph.hints.push(cff.hints.get(id).cloned().flatten());
        }
        glyphs.push(glyph);
    }
    // A sparse master (one without `OS/2`) has no Private DICT of its own to vary with.
    let privates: Vec<MasterPrivate> = masters
        .iter()
        .zip(read)
        .enumerate()
        .filter(|(k, (m, _))| *k == 0 || m.font.get(*b"OS/2").is_some())
        .filter_map(|(_, (m, r))| Some((m.location.clone(), r.cff.as_ref()?.private.clone())))
        .collect();
    let font = cff2_from_compiled(axis_count, &glyphs, &privates, units_per_em, warnings).map_err(compile_error)?;
    let built = write(&font, warnings).map_err(compile_error)?;
    out.remove(*b"CFF ");
    out.insert(*b"CFF2", built.table);
    if let Some(post) = out.get(*b"post") {
        let names: Vec<String> = outlines.iter().map(|o| o.glyph.clone()).collect();
        let post = write_post_v2(post, &names)?;
        out.insert(*b"post", post);
    }
    Ok(())
}
