//! `VARC` in a variable font merge (GlyphCraft's rule; fontTools' merge has no rule for it).
//!
//! The result keeps the glyph record of each glyph it takes from a font, with its components'
//! glyph ids renumbered. The fonts' condition lists, axis indices lists and multi-item variation
//! stores are joined (equal regions shared), and each font's condition, axis indices and
//! variation indices move to its part ([`VarcWriter`]). A glyph whose components name a glyph
//! the result does not take loses its record, with a warning.

use super::plan::Plan;
use crate::Result;
use crate::sfnt::{SfntFont, Tag};
use crate::subset::varc::{Varc, VarcWriter};

const VARC: Tag = *b"VARC";

/// Writes the merged `VARC` of `fonts` into `out`.
pub(super) fn merge(fonts: &[SfntFont], plan: &Plan, out: &mut SfntFont, warnings: &mut Vec<String>) -> Result<()> {
    let mut tables: Vec<(usize, Varc<'_>)> = Vec::new();
    for (font, f) in fonts.iter().enumerate() {
        if let Some(varc) = Varc::read(f)? {
            tables.push((font, varc));
        }
    }
    let Some(version) = tables.first().map(|(_, v)| v.version) else { return Ok(()) };
    let mut writer = VarcWriter::new(version);
    let mut left_out = Vec::new();
    for (font, varc) in &mut tables {
        let font = *font;
        let new_glyph = |g: u32| u16::try_from(g).ok().and_then(|g| plan.new_id(font, g)).map(u32::from);
        let records: Vec<(u32, usize)> = varc.records.iter().map(|(g, i)| (*g, *i)).collect();
        let mut kept = Vec::new();
        let mut dropped = 0usize;
        for (g, i) in records {
            let Some(new) = u16::try_from(g).ok().and_then(|g| plan.own_id(font, g)) else { continue };
            if varc.component_glyphs(g)?.into_iter().any(|c| new_glyph(c).is_none()) {
                dropped += 1;
                continue;
            }
            kept.push((new, i));
        }
        if dropped > 0 {
            left_out.push(format!("{dropped} of font {}", font + 1));
        }
        writer.add(varc, &kept, &new_glyph)?;
    }
    if !left_out.is_empty() {
        warnings.push(format!(
            "glyphs whose variable components name glyphs the result does not take lose their 'VARC' records: {}",
            left_out.join(", ")
        ));
    }
    if let Some(table) = writer.write()? {
        out.insert(VARC, table);
    }
    Ok(())
}
