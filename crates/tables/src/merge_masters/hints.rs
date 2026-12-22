//! The masters' TrueType hinting: the default master's programs, and `cvar` from every master's
//! control values. Ports `_merge_TTHinting` and `_remove_TTHinting` of fontTools' `varLib` (MIT
//! License).
//!
//! One set of programs drives every location, so the masters must agree on them: `fpgm` and
//! `prep` in each master that has them, each glyph's instructions in each master that has any,
//! and the number of control values. When they do not, all TrueType hinting is taken out, with a
//! warning, since the default master's would move the other masters' points wrongly.

use glyphcraft_compile::var::cvar::build_cvar;

use super::{Master, bad, glyphs::MasterGlyphs};
use crate::Result;
use crate::dehint::{DehintOptions, dehint};
use crate::instance::glyf::Glyph;
use crate::sfnt::{SfntFont, Tag, tag_str};

const CVT: Tag = *b"cvt ";
/// What `_remove_TTHinting` deletes besides the glyphs' instructions.
const HINTING_TABLES: [Tag; 4] = [*b"cvar", CVT, *b"fpgm", *b"prep"];

fn instructions(glyph: &Glyph) -> &[u8] {
    match glyph {
        Glyph::Empty => &[],
        Glyph::Simple(s) => &s.instructions,
        Glyph::Composite(c) => c.instructions.as_deref().unwrap_or_default(),
    }
}

fn control_values(font: &SfntFont) -> Option<Vec<i16>> {
    font.get(CVT).map(|t| t.as_chunks::<2>().0.iter().map(|b| i16::from_be_bytes(*b)).collect())
}

/// What keeps the masters (the default first) from sharing the default's programs.
fn conflict(masters: &[&Master], read: &[MasterGlyphs]) -> Option<String> {
    let (default, others) = masters.split_first()?;
    for tag in [*b"fpgm", *b"prep"] {
        if let Some(m) = others.iter().find(|m| m.font.get(tag).is_some_and(|t| Some(t) != default.font.get(tag))) {
            return Some(format!("the '{}' table of master `{}` is not the default master's", tag_str(tag), m.name));
        }
    }
    let (own, theirs) = read.split_first()?;
    for (gid, glyph) in own.glyphs.iter().enumerate() {
        for (master, r) in others.iter().zip(theirs) {
            let Some((_, other)) = r.glyph(gid) else { continue };
            let program = instructions(other);
            if !program.is_empty() && program != instructions(glyph) {
                return Some(format!("glyph `{}` has other instructions in master `{}`", own.name(gid), master.name));
            }
        }
    }
    let count = control_values(&default.font).map(|v| v.len());
    let uneven = others.iter().find(|m| control_values(&m.font).is_some_and(|v| Some(v.len()) != count))?;
    Some(format!("master `{}` has another number of control values", uneven.name))
}

/// Gives `out` its `cvar`, or takes its hinting out (see the module notes).
pub(super) fn merge(out: &mut SfntFont, masters: &[&Master], read: &[MasterGlyphs], axis_count: u16, warnings: &mut Vec<String>) -> Result<()> {
    if let Some(why) = conflict(masters, read) {
        *out = dehint(out, &DehintOptions { hinting_tables: HINTING_TABLES.to_vec(), ..DehintOptions::default() })?;
        warnings.push(format!("the TrueType hinting was left out: {why}"));
        return Ok(());
    }
    let Some((default, others)) = masters.split_first() else { return Ok(()) };
    let Some(own) = control_values(&default.font) else { return Ok(()) };
    let theirs: Vec<(Vec<f64>, Vec<i16>)> = others.iter().filter_map(|m| Some((m.location.clone(), control_values(&m.font)?))).collect();
    if let Some(cvar) = build_cvar(axis_count, &own, &theirs, warnings).map_err(|e| bad(format!("the control values: {e}")))? {
        out.insert(*b"cvar", cvar);
    }
    Ok(())
}
