//! Linked metrics: masters that take their widths and kerning from another master.
//!
//! The rule follows fontc's `glyphs-reader` (`font.rs`, the metrics-source lookup): *Link
//! Metrics With First Master* wins; *Link Metrics With Master* names a master by id, then by
//! name. One step only: the source's own parameters are not followed.

use std::borrow::Cow;

use crate::alternates::normal_layer;
use crate::{Font, Glyph, Layer, Master, param_flag};

pub const LINK_WITH_FIRST_MASTER: &str = "Link Metrics With First Master";
pub const LINK_WITH_MASTER: &str = "Link Metrics With Master";

/// The master whose widths and kerning `master` shows: the one its parameters name, else itself.
/// `None` when the font has no master with that id. A parameter that names no master is ignored.
pub fn metrics_source<'a>(font: &'a Font, master: &str) -> Option<&'a Master> {
    let m = font.masters.iter().find(|m| m.id == master)?;
    if m.params.get(LINK_WITH_FIRST_MASTER).and_then(param_flag) == Some(true) {
        return font.masters.first();
    }
    if let Some(target) = m.params.get(LINK_WITH_MASTER).and_then(|v| v.as_str())
        && let Some(source) = font.masters.iter().find(|s| s.id == target).or_else(|| font.masters.iter().find(|s| s.name == target))
    {
        return Some(source);
    }
    Some(m)
}

/// The layer that gives `glyph` its advances in the master `master`, and the glyph's own there. The first is the glyph's layer
/// of the master that `master` takes its metrics from ([`metrics_source`]), or its own when that master has none for it. Both
/// are the ones with the normal drawing ([`normal_layer`]), also in a font that is not in plain form.
fn advance_layers<'a>(font: &Font, glyph: &'a Glyph, master: &str) -> Option<(&'a Layer, &'a Layer)> {
    let own = normal_layer(glyph, master)?;
    let source = metrics_source(font, master).and_then(|source| normal_layer(glyph, &source.id));
    Some((source.unwrap_or(own), own))
}

/// The layer whose width, vertical width and vertical origin an exported font has for `layer`. For a
/// master layer that is the one of the master it takes its metrics from, or the glyph's own where
/// that master has none for it, each the one with the normal drawing. Every other layer,
/// intermediate layers included, keeps its own (fontc `glyphs2fontir/src/source.rs`).
pub fn metrics_layer<'a>(font: &Font, glyph: &'a Glyph, layer: &'a Layer) -> &'a Layer {
    if !layer.is_master_layer() {
        return layer;
    }
    advance_layers(font, glyph, &layer.master).map_or(layer, |(source, _)| source)
}

/// The vertical width and the vertical origin an exported font has for `glyph` in the master `master`, where a layer states
/// them: those of its [`metrics_layer`], and the glyph's own for one that is not stated there, as fontc does.
pub fn stated_vertical(font: &Font, glyph: &Glyph, master: &str) -> (Option<f64>, Option<f64>) {
    let Some((source, own)) = advance_layers(font, glyph, master) else { return (None, None) };
    (source.info.vert_width.or(own.info.vert_width), source.info.vert_origin.or(own.info.vert_origin))
}

/// `layer` of `glyph`; where it is a master layer of a master that takes its metrics from another, with the width of its
/// [`metrics_layer`] and its [`stated_vertical`] metrics.
pub fn with_linked_metrics<'a>(font: &Font, glyph: &'a Glyph, layer: &'a Layer) -> Cow<'a, Layer> {
    if !layer.is_master_layer() || metrics_source(font, &layer.master).is_none_or(|source| source.id == layer.master) {
        return Cow::Borrowed(layer);
    }
    let mut out = layer.clone();
    out.width = metrics_layer(font, glyph, layer).width;
    (out.info.vert_width, out.info.vert_origin) = stated_vertical(font, glyph, &layer.master);
    Cow::Owned(out)
}
