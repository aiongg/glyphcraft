//! The page Axes: the axes of the font and the map of what lies on them.

use egui::Ui;

use crate::places::PlaceCx;

/// What the page keeps.
#[derive(Default)]
pub struct Axes {}

impl Axes {
    pub fn show(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let _ = (ui, cx);
    }

    pub fn settle(&mut self) {}
}
