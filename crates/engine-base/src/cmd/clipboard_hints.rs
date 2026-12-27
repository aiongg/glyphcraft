//! Part of `cmd::clipboard_hints`: what more than one area uses of it.

use std::collections::BTreeSet;

use glyphcraft_hinting::settings::is_hint_master;
use glyphcraft_model::attach::used_glyph;
use glyphcraft_model::{Font, Hint, MAX_LAYER_HINTS, Shape};

/// Most glyphs that one message names.
const MAX_NAMED: usize = 5;
/// Longest glyph name in a message, in characters.
const MAX_SHOWN: usize = 60;

/// What a paste left out or changed.
#[derive(Default)]
pub struct Said {
    /// The glyphs that the font does not have.
    pub missing: BTreeSet<String>,
    /// Something would have been part of its own glyph.
    pub itself: bool,
    pub renumbered: bool,
    pub deltas: bool,
    /// The text did not say what font it is from.
    pub unnamed: bool,
    /// How many hints the layers had no room for.
    pub full: usize,
}

impl Said {
    /// One sentence for each kind.
    pub fn warnings(&self) -> Vec<String> {
        let mut out = Vec::new();
        if !self.missing.is_empty() {
            let mut names: Vec<String> = self.missing.iter().take(MAX_NAMED).map(|name| name.chars().take(MAX_SHOWN).collect()).collect();
            let more = self.missing.len().saturating_sub(names.len());
            if more > 0 {
                names.push(format!("{more} more"));
            }
            out.push(format!("Pasted without the corners, caps, segments and brushes whose glyphs this font does not have: {}", names.join(", ")));
        }
        if self.itself {
            out.push("Pasted without the corners, caps, segments and brushes that use this glyph itself".into());
        }
        if self.renumbered {
            out.push(if self.unnamed {
                "Pasted TrueType instructions now find their own zone or stem: the text does not say what these are called".into()
            } else {
                "Pasted TrueType instructions whose zone or stem this font does not have now find their own".into()
            });
        }
        if self.deltas {
            out.push(if self.unnamed {
                "Pasted without the Delta instructions: the text does not say what font they are for".into()
            } else {
                "Pasted without the Delta instructions: they are for the pixel sizes of another font".into()
            });
        }
        if self.full > 0 {
            let hints = glyphcraft_model::noun(self.full, "hint", "hints");
            out.push(format!("Pasted without {} {hints}: a layer holds at most {MAX_LAYER_HINTS}", self.full));
        }
        out
    }
}

/// Those of `hints`, which hang on shapes that one layer of `font` got, that go with the same shapes to a layer of `master`.
pub fn for_filled(font: &Font, master: &str, hints: &[Hint]) -> Vec<Hint> {
    let all = !hints.is_empty() && is_hint_master(font, master);
    hints.iter().filter(|hint| all || used_glyph(hint).is_some()).cloned().collect()
}
