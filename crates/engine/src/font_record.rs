//! Part of `font_record`: what no area uses of it.

pub use glyphcraft_engine_glyphs::font_record::*;

use glyphcraft_model::Font;

/// A row of [`list`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub name: String,
    pub kind: Kind,
    pub bytes: usize,
    /// The value reads and keeps the limits.
    pub readable: bool,
}

/// What the record holds, at most [`MAX_VALUES`] of each kind.
pub fn list(font: &Font) -> Vec<Row> {
    let mut rows = Vec::new();
    for kind in KINDS {
        let Some(shelf) = shelf(&font.info.user_data, kind) else { continue };
        rows.extend(shelf.entries.iter().take(MAX_VALUES).map(|(name, stored)| Row {
            name: name.as_str().to_string(),
            kind,
            bytes: stored.as_str().map_or(0, str::len),
            readable: read(stored).is_some(),
        }));
    }
    rows
}

/// Whose value `name` is, also when it cannot be read.
pub fn kind_of(font: &Font, name: &str) -> Option<Kind> {
    held(&font.info.user_data, name)
}
