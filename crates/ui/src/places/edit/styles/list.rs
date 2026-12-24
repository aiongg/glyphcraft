//! The page Styles: every style of the font.

use egui::Ui;

use crate::places::PlaceCx;

/// What the page keeps.
#[derive(Default)]
pub struct List {}

impl List {
    pub fn show(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let _ = (ui, cx);
    }
}
