//! A glyph the font lacks and can make of components (card P26, [`Thing::MissingComposite`]). It has the form of any glyph the
//! font lacks ([`Lacking`]), which shows what it is made of.

use egui::Ui;

use super::p25_missing::Lacking;
use super::{Of, Thing};
use crate::places::PlaceCx;

/// The form shows. Until then the place shows what it did before.
pub const READY: bool = true;

/// What the form keeps from pass to pass.
#[derive(Default)]
pub struct Form {
    lacking: Lacking,
}

impl Form {
    pub fn show(&mut self, ui: &mut Ui, of: &mut Of<'_>, cx: &mut PlaceCx<'_>) {
        let thing = of.thing;
        if let Thing::MissingComposite(name) = thing {
            self.lacking.show(ui, name, of, cx);
        }
    }
}
