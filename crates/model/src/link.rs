//! Linked metrics: masters that take their widths and kerning from another master.
//!
//! The rule follows fontc's `glyphs-reader` (`font.rs`, the metrics-source lookup): *Link
//! Metrics With First Master* wins; *Link Metrics With Master* names a master by id, then by
//! name. One step only: the source's own parameters are not followed.

use std::borrow::Cow;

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

/// The layer whose width, vertical width and vertical origin an exported font has for `layer`. For
/// a master layer of a master that takes its metrics from another master ([`metrics_source`]), that
/// is the glyph's layer of the other master when the glyph has one. Every other layer, intermediate
/// layers included, keeps its own (fontc `glyphs2fontir/src/source.rs`).
pub fn metrics_layer<'a>(font: &Font, glyph: &'a Glyph, layer: &'a Layer) -> &'a Layer {
    if !layer.is_master_layer() {
        return layer;
    }
    match metrics_source(font, &layer.master) {
        Some(source) if source.id != layer.master => glyph.layer(&source.id).unwrap_or(layer),
        _ => layer,
    }
}

/// `layer` of `glyph` with the width, vertical width and vertical origin of its [`metrics_layer`].
/// A vertical width or origin that layer does not state keeps `layer`'s own, as fontc does.
pub fn with_linked_metrics<'a>(font: &Font, glyph: &'a Glyph, layer: &'a Layer) -> Cow<'a, Layer> {
    let source = metrics_layer(font, glyph, layer);
    if std::ptr::eq(source, layer) {
        return Cow::Borrowed(layer);
    }
    let mut out = layer.clone();
    out.width = source.width;
    out.info.vert_width = source.info.vert_width.or(out.info.vert_width);
    out.info.vert_origin = source.info.vert_origin.or(out.info.vert_origin);
    Cow::Owned(out)
}
