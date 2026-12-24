//! Pasting between fonts of different units per em. Copied outlines, glyphs and attributes carry
//! the units per em of the font they came from; `edit.paste`, `edit.pasteSpecial`,
//! `edit.pasteAfter` and `edit.pasteAttributes` scale every length in them by target ÷ source, so
//! that they keep their size relative to the em. `scale: false` pastes the numbers as they are.
//!
//! What counts as a length is [`glyphcraft_fontinfo::scale`]'s table, the same as for
//! `font.info.scaleToUnitsPerEm`: metrics keys, component scales and angles are kept. Results are
//! rounded to the target font's grid.
//!
//! They carry the file format version of that font too ([`mask_version`]): a paste keeps what each
//! mask does.

use std::sync::Arc;

use glyphcraft_fontinfo::ScaleError;
use glyphcraft_fontinfo::scale::Scaler;
use glyphcraft_model::Font;
use serde_json::{Value, json};

use super::common::grid;
use super::*;
use crate::EngineError;
use crate::params::Params;

/// The file format version the masks of `font`'s shapes read as: `mask` 2 intersects in version 4
/// and subtracts before it ([`glyphcraft_io_glyphs::keep_mask_modes`]).
pub(crate) fn mask_version(font: &Font) -> u32 {
    font.source.glyphs_version.unwrap_or(3)
}

/// Makes the masks of `source`, whose layers go into `font`, do there what they do in it.
pub(crate) fn keep_masks(source: &mut Font, font: &Font) {
    let (from, to) = (mask_version(source), mask_version(font));
    if from != to {
        glyphcraft_io_glyphs::keep_mask_modes(source, from, to);
    }
}

/// Gives the masks of two fonts one form, so that those that do the same compare equal although
/// the fonts are of format versions that read `mask` 2 differently.
pub(super) fn comparable_masks(a: &mut Arc<Font>, b: &mut Arc<Font>) {
    if (mask_version(a) >= 4) == (mask_version(b) >= 4) {
        return;
    }
    for font in [a, b] {
        let (from, font) = (mask_version(font), Arc::make_mut(font));
        // First the value says what the mask does, then intersecting is named too.
        glyphcraft_io_glyphs::keep_mask_modes(font, from, 4);
        glyphcraft_io_glyphs::keep_mask_modes(font, 4, 3);
    }
}

/// The scaling of one paste.
pub(super) struct PasteScale {
    pub(super) scaler: Scaler,
    from: u16,
    to: u16,
}

impl PasteScale {
    /// The scaling a paste into `font` needs for things copied at `from` units per em. `None`
    /// when both are the same, when the clipboard does not say (`from` is `None`), and with
    /// `scale: false`.
    pub(super) fn new(p: &Params, from: Option<u16>, font: &Font) -> Result<Option<Self>> {
        let wanted = p.bool_or("scale", true)?;
        let to = font.units_per_em;
        let Some(from) = from.filter(|from| wanted && *from != to) else { return Ok(None) };
        let scaler = Scaler::between(from, to, grid(font)).map_err(|e| refused(p, &e))?;
        Ok(Some(Self { scaler, from, to }))
    }

    /// States the scaling in the reply `out`: `scaled: {from, to}`, and one more of the `warnings`
    /// for each shape that kept its size.
    pub(super) fn report(&self, out: &mut Value) {
        let Some(o) = out.as_object_mut() else { return };
        o.insert("scaled".into(), json!({"from": self.from, "to": self.to}));
        let warnings = self.scaler.warnings();
        if warnings.is_empty() {
            return;
        }
        if let Some(list) = o.entry("warnings").or_insert_with(|| json!([])).as_array_mut() {
            list.extend(warnings.iter().map(|w| json!(w)));
        }
    }
}

/// The error of a paste that cannot be scaled.
pub(super) fn refused(p: &Params, e: &ScaleError) -> EngineError {
    p.bad(format!("the copied data cannot be scaled to this font's units per em: {e}; `scale: false` pastes it unscaled"))
}
