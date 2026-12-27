//! Part of `glyph_data`: what no area uses of it.

pub use glyphcraft_engine_base::glyph_data::*;

use std::sync::Arc;

use glyphcraft_glyphquery::LanguageSet;
use glyphcraft_model::glyphdata::sets;

use crate::Result;

/// The built-in language sets (grouped by script), as the sidebar takes them.
pub fn language_sets() -> Result<Arc<Vec<LanguageSet>>> {
    Languages::built_in().map(|l| l.sets)
}
