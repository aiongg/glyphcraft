//! Part of `cmd::make_component`: what only this area uses of it.

pub use glyphcraft_engine_base::cmd::make_component::*;

use std::collections::BTreeSet;

use glyphcraft_geom::Shape as _;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Component, Font, LayerSide, Shape};
use serde_json::{Value, json};

use super::detect::component;
use super::*;
use crate::params::{Params, Targets};

/// The name `glyph.componentFromSelection` gives the new glyph for `shapes` of `glyph`'s layer `layer` (the first master's
/// without one): that of the accent they draw, else [`part_name`].
pub fn suggested_name(font: &Font, data: &GlyphData, glyph: &str, layer: Option<&str>, shapes: &[usize]) -> String {
    let accent = || {
        let g = font.glyph(glyph)?;
        let id = layer.or_else(|| font.masters.first().map(|m| m.id.as_str()))?;
        let layer = g.layers.iter().find(|l| l.id == id)?;
        let picked: BTreeSet<usize> = shapes.iter().copied().collect();
        if picked.is_empty() || !all_plain(&[layer], &picked) {
            return None;
        }
        accent_of(font, data, g, layer, &picked)
    };
    accent().map_or_else(|| part_name(font, glyph), |accent| new_accent(font, &accent).0)
}

pub(super) fn component_from_selection(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("glyph.componentFromSelection", value)?;
    let mut t = Targets::parse(&p)?;
    if t.side != LayerSide::Foreground {
        return Err(p.bad("works on the foreground of a layer"));
    }
    if !(t.points.is_empty() && t.segments.is_empty() && t.anchors.is_empty() && t.guides.is_empty() && t.annotations.is_empty()) {
        return Err(p.bad("takes `shapes` only"));
    }
    let own = match p.opt_str("masters")? {
        Some("own") => true,
        None | Some("matching") => p.get("matchLayers") == Some(&Value::Bool(false)),
        Some(_) => return Err(p.bad("`masters` must be \"matching\" or \"own\"")),
    };
    let data = s.glyph_data()?;
    let made = s.edit_told("Component from Selection", |font, told| make(font, &data, &p, &t, own, told))?;
    t.layer = Some(made.layer.clone());
    t.shapes = made.components.iter().take(1).copied().collect();
    Ok(json!({
        "name": made.name,
        "created": made.created,
        "glyph": t.glyph,
        "layer": made.layer,
        "component": made.components.first(),
        "components": made.components,
        "linked": made.components.len().saturating_sub(1),
        "notLinked": refusals(&made.not_linked),
        "skipped": made.skipped,
        "warnings": made.warnings,
        "selection": t.to_json(),
    }))
}
