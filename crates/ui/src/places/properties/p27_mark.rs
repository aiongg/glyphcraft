//! A mark on a glyph (card P27, [`Thing::Mark`](super::Thing::Mark)).

use egui::Ui;

use super::Of;
use crate::places::PlaceCx;

/// The form shows. Until then the place shows what it did before.
pub const READY: bool = false;

/// What the form keeps from pass to pass.
#[derive(Default)]
pub struct Form {}

impl Form {
    pub fn show(&mut self, ui: &mut Ui, of: &mut Of<'_>, cx: &mut PlaceCx<'_>) {
        let _ = (ui, of, cx);
    }
}
