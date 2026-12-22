//! The mark writer's input for a static master build (`compile.markFeatureWriter`,
//! `compile.gdefClasses`, `compile.gdefLigatureCarets`): the master's anchors after propagation
//! and the generated features the source asks for. The layout stage ([`crate::layout`]) runs
//! the writer and hands its lookups to the feature compiler.
//!
//! - Anchors: the effective anchors of `glyphcraft_components::propagate` on the compiled master,
//!   with categories from the compile's glyph data, for the reference's format; for a UFO or
//!   designspace source only when its ufo2ft filter list has a `propagateAnchors` entry, and then
//!   only for the glyphs the entry reaches, as both reference compilers decide. Every other glyph
//!   gives its own anchors. With DisableAllAutomaticBehaviour on, every glyph of the reference's
//!   format gives its own anchors.
//! - Classes: worked out from the categories and anchors for the reference's format; for a UFO,
//!   the stated `public.openTypeCategories` (`glyphcraft_model::ufo_classes::stated`), those the
//!   reader left off the glyphs included.
//! - A variable font: each glyph's anchors on every master it has a layer for, and at the
//!   locations of intermediate layers ([`crate::marks_located`]).
//! - Which features: the feature-writer setting (as for the kerning), less the features the code
//!   declares without an `# Automatic Code` marker (`implicit.markerMissing`).

use std::collections::HashMap;

use glyphcraft_components::propagate::{EffectiveAnchor, effective_anchors_for_master_with};
use glyphcraft_features::FEATURE_WRITERS_KEY;
use glyphcraft_features::marks::{MarkAnchor, MarkGlyph, MarkInput, MarkTags, MasterAnchors, mark_tags};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, ORIGIN_ANCHOR, Resolved, ResolvedGlyph, is_ufo_family, ufo_classes};

use crate::components_opt::{Scope, listed_filter, reaches};
use crate::layout::{OtherMaster, VariableLayout};
use crate::marks_located::{Located, located};

/// The ufo2ft filter that propagates anchors, as [`listed_filter`] spells it.
const PROPAGATE_FILTER: &str = "propagateAnchors";
/// Anchors passed on from components, by glyph.
type Propagated = HashMap<String, Vec<EffectiveAnchor>>;

/// The mark writer's input for `resolved`'s master and, in a `variable` font, the other masters
/// and the locations of intermediate layers, whose anchors each glyph carries beside the first
/// master's. `sources` gives the source name of each renamed glyph of `order`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn input(
    font: Option<&Font>,
    data: Option<&GlyphData>,
    resolved: &Resolved,
    order: &[ResolvedGlyph],
    sources: &HashMap<&str, &str>,
    language_systems: Vec<(String, String)>,
    variable: Option<&VariableLayout>,
    warnings: &mut Vec<String>,
) -> MarkInput {
    let ufo = is_ufo_family(resolved.format);
    let scopes = match font {
        Some(font) if ufo => listed_filter(font, &resolved.master, PROPAGATE_FILTER),
        _ if crate::export_params::automatic_disabled(&resolved.params) => Vec::new(),
        _ => vec![Scope::All],
    };
    let first = propagated(font, data, &resolved.master, &scopes, warnings);
    // The other masters' warnings repeat the first master's.
    let others: Vec<(&OtherMaster, Option<Propagated>)> =
        variable.iter().flat_map(|v| &v.masters).map(|o| (o, propagated(font, data, o.id, &scopes, &mut Vec::new()))).collect();
    let source_name = |g: &ResolvedGlyph| -> String { sources.get(g.name.as_str()).map_or_else(|| g.name.clone(), |n| (*n).to_string()) };
    let names: Vec<String> = order.iter().map(source_name).collect();
    let passes = |name: &str| reaches(&scopes, name) && first.as_ref().is_some_and(|map| map.contains_key(name));
    let at_layers: Located = match (font, variable) {
        (Some(font), Some(v)) => {
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            located(font, data, v, &names, passes, warnings)
        }
        _ => Located::new(),
    };
    let stated = match font {
        Some(font) if ufo => GlyphData::new()
            .map(|data| ufo_classes::stated(font, &resolved.master, &ufo_classes::rule_classes(font, &resolved.master, &data)))
            .unwrap_or_default(),
        _ => HashMap::new(),
    };
    let placed = |list: &[EffectiveAnchor], passed: bool| -> Vec<MarkAnchor> {
        let anchors = list.iter().map(|a| MarkAnchor { name: a.name.clone(), x: a.x, y: a.y }).collect();
        if passed && !ufo { origin_adjusted(anchors) } else { anchors }
    };
    let anchors_of = |g: &ResolvedGlyph, name: &str, map: Option<&Propagated>| -> Vec<MarkAnchor> {
        match map.filter(|_| reaches(&scopes, name)).and_then(|map| map.get(name)) {
            Some(list) => placed(list, true),
            None => g.anchors.iter().map(|(name, p)| MarkAnchor { name: name.clone(), x: p.x, y: p.y }).collect(),
        }
    };
    let glyphs = order
        .iter()
        .zip(&names)
        .map(|(g, name)| {
            let mut anchors = vec![MasterAnchors { master: resolved.master.clone(), anchors: anchors_of(g, name, first.as_ref()) }];
            for (other, map) in &others {
                // Only the masters the glyph varies with, as for its outline.
                if let Some(own) = other.glyphs.get(g.name.as_str())
                    && variable.is_none_or(|v| is_source(v, name, &resolved.master, other.id))
                {
                    anchors.push(MasterAnchors { master: other.id.to_string(), anchors: anchors_of(own, name, map.as_ref()) });
                }
            }
            for (k, list) in at_layers.get(name).into_iter().flatten() {
                if let Some(place) = variable.and_then(|v| v.layout.intermediate().get(*k)) {
                    anchors.push(MasterAnchors { master: place.id.clone(), anchors: placed(list, passes(name)) });
                }
            }
            let opentype_category = if ufo { stated.get(name).cloned() } else { None };
            MarkGlyph {
                name: g.name.clone(),
                codepoints: g.unicodes.clone(),
                category: g.category.clone(),
                sub_category: g.sub_category.clone(),
                opentype_category,
                anchors,
            }
        })
        .collect();
    MarkInput { glyphs, explicit_classes: ufo, language_systems }
}

/// Whether the glyph `name` varies with `master`: it has a layer there that takes part in the
/// interpolation, and one for `origin`. A glyph the source does not have (the drawn `.notdef`)
/// varies with every master.
fn is_source(variable: &VariableLayout, name: &str, origin: &str, master: &str) -> bool {
    let Some(sources) = variable.glyph_sources.get(name) else { return true };
    !sources.missing_masters.iter().any(|m| m == origin) && sources.main.iter().any(|s| s.is_master && s.master == master)
}

/// The anchors of `master`'s glyphs passed on from their components, or `None` when they are not
/// passed on (each glyph then uses its own).
fn propagated(font: Option<&Font>, data: Option<&GlyphData>, master: &str, scopes: &[Scope], warnings: &mut Vec<String>) -> Option<Propagated> {
    let font = font.filter(|_| !scopes.is_empty())?;
    match effective_anchors_for_master_with(font, data, master) {
        Ok(master) => {
            if let Some((glyph, e)) = master.failed.first() {
                let more = master.failed.len().saturating_sub(1);
                let others = if more == 0 { String::new() } else { format!(" (and {more} more glyphs)") };
                warnings.push(format!(
                    "anchors were not passed on from components to `{glyph}`{others}, so it uses its own anchors for mark attachment: {e}"
                ));
            }
            if let Some((glyph, e)) = master.smart_fallbacks.first() {
                let more = master.smart_fallbacks.len().saturating_sub(1);
                let others = if more == 0 { String::new() } else { format!(" (and {more} more)") };
                warnings.push(format!(
                    "a smart component in `{glyph}`{others} passes on its glyph's master-layer anchors for mark attachment, not anchors at its values: {e}"
                ));
            }
            Some(master.anchors)
        }
        Err(e) => {
            warnings.push(format!("anchors were not passed on from components for mark attachment, so each glyph's own anchors were used: {e}"));
            None
        }
    }
}

/// `anchors` moved by minus the first `*origin` anchor's position, without the `*origin` anchors.
fn origin_adjusted(anchors: Vec<MarkAnchor>) -> Vec<MarkAnchor> {
    let Some((ox, oy)) = anchors.iter().find(|a| a.name == ORIGIN_ANCHOR).map(|a| (a.x, a.y)) else { return anchors };
    anchors.into_iter().filter(|a| a.name != ORIGIN_ANCHOR).map(|a| MarkAnchor { x: a.x - ox, y: a.y - oy, ..a }).collect()
}

/// The generated features the source asks for: its feature-writer setting, less the features
/// `declared_without_marker` names (declared in the code without an `# Automatic Code` marker).
/// The setting's warnings are given only when the font has anchors.
pub(crate) fn tags(font: &Font, master: &str, any_anchor: bool, declared_without_marker: &[&str], warnings: &mut Vec<String>) -> MarkTags {
    // The font's setting first, then the master's, as for the kerning.
    let setting = font.info.user_data.get(FEATURE_WRITERS_KEY).or_else(|| font.master(master).ok()?.user_data.get(FEATURE_WRITERS_KEY));
    let mut quiet = Vec::new();
    let notes = if any_anchor { &mut *warnings } else { &mut quiet };
    let mut tags = mark_tags(setting, notes);
    for (tag, flag) in
        [("mark", &mut tags.mark), ("mkmk", &mut tags.mkmk), ("abvm", &mut tags.abvm), ("blwm", &mut tags.blwm), ("curs", &mut tags.curs)]
    {
        if declared_without_marker.contains(&tag) {
            *flag = false;
        }
    }
    tags
}

#[cfg(test)]
#[path = "marks_tests.rs"]
mod tests;
