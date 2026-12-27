//! Part of `cmd::metrics_io`: what more than one area uses of it.

use glyphcraft_components::AnchorCache;
use glyphcraft_components::align::{Before, align_layer_after};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, Layer, Shape};

use super::*;
use crate::EngineError;

pub fn write_text(path: &std::path::Path, text: &str) -> Result<()> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        glyphcraft_format::output::create_dir_all(dir).map_err(|e| EngineError::Io(format!("cannot create {}: {e}", dir.display())))?;
    }
    glyphcraft_format::write_atomic(path, text.as_bytes())?;
    Ok(())
}

/// The layer of `glyph` with the id `layer` as alignment leaves it, with the gaps between its bases that it had in `before`;
/// `None` when nothing would change or it cannot be aligned.
pub fn realigned_since(before: &Font, font: &Font, data: &GlyphData, glyph: &str, layer: &str) -> Option<Layer> {
    let glyph = font.glyph(glyph)?;
    let layer = glyph.layers.iter().find(|l| l.id == layer)?;
    align_layer_after(&mut Before::new(before), font, glyph, layer, &mut AnchorCache::new(data)).ok().flatten()
}
