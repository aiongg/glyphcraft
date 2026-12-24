//! A glyph with components, the same in Edit and in Glyphs (card P3, [`Thing::Composite`]). It is the form of a glyph
//! ([`OneGlyph`]), whose sides say that they come from the base glyph.

use egui::Ui;

use super::p02_glyph::OneGlyph;
use super::{Of, Thing};
use crate::places::PlaceCx;

/// The form shows. Until then the place shows what it did before.
pub const READY: bool = true;

/// What the form keeps from pass to pass.
#[derive(Default)]
pub struct Form {
    glyph: OneGlyph,
}

impl Form {
    /// The field of the name takes the keyboard.
    pub fn rename(&mut self) {
        self.glyph.facts.name_next();
    }

    pub fn show(&mut self, ui: &mut Ui, of: &mut Of<'_>, cx: &mut PlaceCx<'_>) {
        let thing = of.thing;
        if let Thing::Composite(name) = thing {
            self.glyph.show(ui, name, of, cx);
        }
    }
}
