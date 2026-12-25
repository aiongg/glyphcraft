//! The kern writer's input for a static master build (`kerning.implicitKernFeature`): the glyphs
//! of the compiled font with their marks, and the generated features the source's
//! feature-writer setting asks for. The layout stage ([`crate::layout`]) runs the writer
//! (`glyphcraft_features::kern_lookups`) next to the feature code, as fontc does.
//!
//! A glyph of the mark class is one of category `Mark` and subcategory `Nonspacing` or `Spacing
//! Combining` (after the glyph database filled what the glyph does not state), or one the code's
//! `table GDEF` block puts in the mark class when it has one; it is spacing when it has an
//! advance.

use std::collections::BTreeMap;

use glyphcraft_fea::{GlyphClass, GlyphId16};
use glyphcraft_features::{FEATURE_WRITERS_KEY, KernGlyph, KernLimits, KernTags, MarkSpacing, kern_tags};
use glyphcraft_model::link::metrics_source;
use glyphcraft_model::{Font, ResolvedGlyph, noun};

/// Most contexts the warning about contextual kerning names, and most characters of each: both
/// come from the file.
const MAX_NAMED_CONTEXTS: usize = 10;
const MAX_CONTEXT_CHARS: usize = 80;

/// Warns that the export leaves contextual kerning out (the model keeps a context as stored, so
/// no writer can read it): the contexts with a value where one of `masters`, the masters of the
/// font being written, takes its kerning from ([`metrics_source`]).
pub(crate) fn warn_contextual(font: &Font, masters: &[&str], warnings: &mut Vec<String>) {
    let sources: Vec<&str> = masters.iter().map(|id| metrics_source(font, id).map_or(*id, |m| m.id.as_str())).collect();
    let mut lost = font.kerning.context.iter().filter(|c| c.values.iter().any(|(m, _)| sources.contains(&m.as_str())));
    let named: Vec<String> = lost
        .by_ref()
        .take(MAX_NAMED_CONTEXTS)
        .map(|c| {
            let mut chars = c.context.chars().map(|c| if c.is_control() { ' ' } else { c });
            let text: String = chars.by_ref().take(MAX_CONTEXT_CHARS).collect();
            let cut = if chars.next().is_some() { "…" } else { "" };
            format!("`{text}{cut}`")
        })
        .collect();
    if named.is_empty() {
        return;
    }
    let more = lost.count();
    let count = named.len().saturating_add(more);
    let rest = if more > 0 { format!(" and {more} more") } else { String::new() };
    warnings.push(format!(
        "{count} contextual kerning {pairs} left out of the font: {list}{rest}",
        pairs = noun(count, "pair was", "pairs were"),
        list = named.join(", ")
    ));
}

#[cfg(test)]
thread_local! {
    /// Smaller caps for a test's compiles on its own thread.
    pub(crate) static TEST_LIMITS: std::cell::Cell<Option<KernLimits>> = const { std::cell::Cell::new(None) };
}

pub(crate) fn limits() -> KernLimits {
    #[cfg(test)]
    if let Some(limits) = TEST_LIMITS.with(std::cell::Cell::get) {
        return limits;
    }
    KernLimits::default()
}

fn spacing(g: &ResolvedGlyph) -> MarkSpacing {
    if g.width == 0.0 { MarkSpacing::NonSpacing } else { MarkSpacing::Spacing }
}

fn mark(g: &ResolvedGlyph) -> Option<MarkSpacing> {
    let is_mark = g.category.as_deref() == Some("Mark") && matches!(g.sub_category.as_deref(), Some("Nonspacing" | "Spacing Combining"));
    is_mark.then(|| spacing(g))
}

/// The glyphs of `order` (the final glyph order) as the kern writer reads them. `sources` maps an
/// exported name to the source name it was renamed from: the kerning names glyphs as the source
/// does. `gdef` is the code's `table GDEF` classes, which decide the marks when given.
pub(crate) fn glyphs<'a>(
    order: &'a [ResolvedGlyph],
    sources: &std::collections::HashMap<&'a str, &'a str>,
    gdef: Option<&BTreeMap<GlyphId16, GlyphClass>>,
) -> Vec<KernGlyph<'a>> {
    glyphs_at(order.iter().enumerate().map(|(i, g)| (u16::try_from(i).ok(), g)), sources, gdef)
}

/// [`glyphs`] of a few glyphs, each with its glyph id.
pub(crate) fn glyphs_at<'a>(
    glyphs: impl Iterator<Item = (Option<u16>, &'a ResolvedGlyph)>,
    sources: &std::collections::HashMap<&'a str, &'a str>,
    gdef: Option<&BTreeMap<GlyphId16, GlyphClass>>,
) -> Vec<KernGlyph<'a>> {
    glyphs
        .map(|(id, g)| {
            let mark = match gdef {
                Some(classes) => {
                    let is_mark = id.map(GlyphId16::new).and_then(|gid| classes.get(&gid)) == Some(&GlyphClass::Mark);
                    is_mark.then(|| spacing(g))
                }
                None => mark(g),
            };
            KernGlyph { name: sources.get(g.name.as_str()).copied().unwrap_or(&g.name), codepoints: &g.unicodes, mark }
        })
        .collect()
}

/// The kern features the source asks for: its feature-writer setting (the font's first, then the
/// master's: a UFO's lib, where glyphsLib also puts a `.glyphs` master's user data), less the
/// features `declared_without_marker` names.
pub(crate) fn tags(font: &Font, master: &str, declared_without_marker: &[&str], one_lookup: bool, warnings: &mut Vec<String>) -> KernTags {
    let setting = font.info.user_data.get(FEATURE_WRITERS_KEY).or_else(|| font.master(master).ok()?.user_data.get(FEATURE_WRITERS_KEY));
    KernTags { one_lookup, ..kern_tags(setting, warnings).without(declared_without_marker) }
}
