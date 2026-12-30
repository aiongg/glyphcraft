//! Part of `finished`: what only this area uses of it.

pub use glyphcraft_engine_base::finished::*;

use glyphcraft_interp::sources::left_out;
use glyphcraft_model::alternates::normal_layer;
use glyphcraft_model::{Font, Glyph};

use crate::interp_cache::parts_read;

/// Whether a style at the master with the id `master` has `glyph` otherwise than its master layers draw it: the drawing there
/// is left out or missing, of the glyph or of one it is made of.
pub fn is_left_out_at(font: &Font, glyph: &Glyph, master: &str) -> bool {
    let out = |part: &Glyph| {
        let layers = left_out(font, part);
        normal_layer(part, master).is_none_or(|layer| layers.contains(&layer.id.as_str()))
    };
    // Without axes no style stands between the masters, and each has its own drawing.
    !font.axes.is_empty() && parts_read(font, std::slice::from_ref(&glyph.name)).iter().filter_map(|name| font.glyph(name)).any(|part| out(part))
}
