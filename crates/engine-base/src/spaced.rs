//! Which letters were never spaced: a drawing that is still as wide as a new glyph, has no metrics key, and whose sides
//! nobody set or moved.
//!
//! The width tells it for every glyph but one that was spaced and is as wide as a new one again. Such a layer gets a mark
//! that is saved with the font ([`SPACED`]) when a command ends that moved its drawing as a whole or set its sides
//! ([`mark`]). A command that changes the drawing itself sets no sides.

use std::sync::Arc;

use glyphcraft_model::fc_keys::SPACED;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::plist::{Number, Value};
use glyphcraft_model::{Font, Glyph, Layer, Master, MetricsKeys, param_flag};
use glyphcraft_spacing::{derives_metrics, measure, metrics_source};

use crate::cmd::widths::{new_layer_width, new_width_unless_cjk};

/// Whether the sides of `glyph` in the layer of `master` were never set. False without a drawing there, for a side that
/// follows something else (a key, the parts of a built letter, another master), in fonts and scripts where all glyphs
/// share one width, and for a glyph nobody types: a part (`_…`) or one that is not exported. `script` is the effective
/// one of the glyph.
pub fn is_unspaced(font: &Font, data: &GlyphData, glyph: &Glyph, script: Option<&str>, master: &Master) -> bool {
    let Some(layer) = glyph.layer(&master.id) else { return false };
    glyph.export
        && !glyph.name.starts_with('_')
        && !layer.shapes.is_empty()
        && layer.info.user_data.get(SPACED).is_none()
        && !is_linked(glyph, layer)
        && new_width_unless_cjk(font, data, script, glyph, &layer.master) == Some(layer.width)
        && metrics_source(font, &master.id).is_none_or(|source| source.id == master.id)
        && !font.info.params.get("isFixedPitch").and_then(param_flag).unwrap_or(false)
        && !derives_metrics(font, data, glyph, layer)
        && matches!(measure::glyph_bounds(font, glyph, layer), Ok(Some(_)))
}

fn has_new_width(font: &Font, data: &GlyphData, glyph: &Glyph, layer: &Layer) -> bool {
    !layer.shapes.is_empty() && layer.width == new_layer_width(font, Some(data), &glyph.name, &layer.master)
}

fn is_linked(glyph: &Glyph, layer: &Layer) -> bool {
    let none = MetricsKeys::default();
    glyph.info.metrics_keys != none || layer.info.metrics_keys != none
}

/// Marks the master layers of `new` whose sides changed since `old` with the drawing as it was, where the width does not
/// tell it. Glyphs for which `put_back` holds are left as they are.
pub(crate) fn mark(old: &Font, new: &mut Font, data: &GlyphData, put_back: &dyn Fn(&str) -> bool) {
    if old.units_per_em != new.units_per_em {
        return;
    }
    let mut found: Vec<(String, Vec<String>)> = Vec::new();
    for glyph in new.glyphs.as_arcs() {
        let Some(was) = old.glyph(&glyph.name).filter(|was| !Arc::ptr_eq(was, glyph)) else { continue };
        if put_back(&glyph.name) {
            continue;
        }
        let layers: Vec<String> = glyph
            .layers
            .iter()
            .filter(|layer| layer.is_master_layer() && layer.info.user_data.get(SPACED).is_none() && !is_linked(glyph, layer))
            .filter(|layer| has_new_width(new, data, glyph, layer))
            .filter(|layer| was.layer(&layer.id).is_some_and(|before| sides_were_set((old, was, before), (new, glyph, layer))))
            .map(|layer| layer.id.clone())
            .collect();
        if !layers.is_empty() {
            found.push((glyph.name.clone(), layers));
        }
    }
    for (name, layers) in found {
        let Ok(mut glyph) = new.glyph_mut(&name) else { continue };
        for layer in glyph.layers.iter_mut().filter(|layer| layers.contains(&layer.id)) {
            layer.info.user_data.0.insert(SPACED, Value::Number(Number::int(1)));
        }
    }
}

/// Whether a side changed while the drawing kept its size.
fn sides_were_set((old, was, before): (&Font, &Glyph, &Layer), (new, glyph, layer): (&Font, &Glyph, &Layer)) -> bool {
    let bounds = |font, glyph, layer| measure::glyph_bounds(font, glyph, layer).ok().flatten();
    // A layer that was empty is not measured now: thousands of glyphs may have been built in one step.
    let Some(a) = bounds(old, was, before) else { return false };
    let Some(b) = bounds(new, glyph, layer) else { return false };
    let same = |x: f64, y: f64| (x - y).abs() < 1e-3;
    same(a.x1 - a.x0, b.x1 - b.x0) && same(a.y1 - a.y0, b.y1 - b.y0) && !(same(a.x0, b.x0) && same(before.width, layer.width))
}
