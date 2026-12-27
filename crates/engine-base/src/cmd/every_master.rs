//! Part of `cmd::every_master`: what more than one area uses of it.

use glyphcraft_model::{Glyph, Layer, Shape};

/// The other layers of `glyph` that blend with `layer`; none for one that is no source of the glyph, such as a kept
/// version or a color layer.
pub fn blends_with<'g>(glyph: &'g Glyph, layer: &'g Layer) -> impl Iterator<Item = &'g Layer> {
    let rules = &layer.info.attrs.axis_rules;
    let source = layer.is_source_layer();
    glyph.layers.iter().filter(move |l| source && l.id != layer.id && l.is_source_layer() && l.info.attrs.axis_rules == *rules)
}
