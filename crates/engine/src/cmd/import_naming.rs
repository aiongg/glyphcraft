//! Part of `cmd::import_naming`: what no area uses of it.

pub use glyphcraft_engine_automation::cmd::import_naming::*;

use std::collections::HashSet;

use glyphcraft_model::glyphdata::{GlyphData, validate};
use glyphcraft_model::{Font, MAX_NAME_LEN};
use serde_json::{Value, json};

/// A copy of `font` with every glyph but `.notdef` and `.null` under its production name (its
/// own, else the glyph data's), for `file.exportUfo`, and the losses to report: the glyphs that keep their names. A
/// renamed glyph's own production name is dropped, since it is now the glyph's name.
pub(crate) fn production_copy(font: &Font, data: &GlyphData) -> (Font, Vec<Value>) {
    let existing: HashSet<&str> = font.glyphs.iter().map(|g| g.name.as_str()).collect();
    let mut taken: HashSet<String> = HashSet::new();
    let mut pairs = Vec::new();
    let mut refused = Vec::new();
    for g in font.glyphs.iter() {
        if g.name.starts_with('.') {
            continue;
        }
        let target = g.info.production.clone().unwrap_or_else(|| data.production_name(&g.name, &g.unicodes));
        if target == g.name {
            continue;
        }
        let usable = !target.is_empty() && target.len() <= MAX_NAME_LEN && validate(&target, g.export).is_ok() && !existing.contains(target.as_str());
        if usable && taken.insert(target.clone()) {
            pairs.push((g.name.clone(), target));
        } else {
            refused.push(g.name.clone());
        }
    }
    let mut losses = Vec::new();
    if !refused.is_empty() {
        losses.push(json!({
            "family": "ufo", "entries": refused.len(),
            "what": "glyphs written under their own names: their production names are empty, break the naming rules or are taken by another glyph",
            "items": refused,
        }));
    }
    if pairs.is_empty() {
        return (font.clone(), losses);
    }
    let renamed = match rename_followed(font, pairs) {
        Ok(r) => r,
        Err(e) => {
            losses.push(json!({ "family": "ufo", "entries": font.glyphs.len(), "what": format!("glyphs written under their own names: {e}") }));
            return (font.clone(), losses);
        }
    };
    if !renamed.held.is_empty() {
        losses.push(json!({
            "family": "ufo", "entries": renamed.held.len(),
            "what": "glyphs written under their own names because feature code or other text uses those names",
            "items": renamed.held,
        }));
    }
    let mut out = renamed.font;
    for r in &renamed.report.renamed {
        if let Ok(mut g) = out.glyph_mut(&r.to)
            && g.info.production.is_some()
        {
            g.info.production = None;
            g.info.tidy();
        }
    }
    (out, losses)
}
