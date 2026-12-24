//! A kerning pair (card P20, [`Thing::Pair`](super::Thing::Pair)). The Kerning tool draws it
//! ([`crate::places::edit::kern::form`]): it holds the pair and carries out what is done to it.

use egui::Ui;

use super::Of;
use crate::places::PlaceCx;
use crate::places::edit::kern::form;

/// The form shows.
pub const READY: bool = true;

/// What the form keeps from pass to pass.
#[derive(Default)]
pub struct Form {
    pair: form::Form,
}

impl Form {
    pub fn show(&mut self, ui: &mut Ui, of: &mut Of<'_>, cx: &mut PlaceCx<'_>) {
        if let (Some(canvas), Some(kern)) = (of.canvas.as_deref_mut(), of.kern.as_deref_mut()) {
            kern.form(&mut self.pair, ui, canvas, cx);
        }
    }
}
