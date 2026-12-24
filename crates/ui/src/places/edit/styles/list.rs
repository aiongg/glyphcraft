//! The page Styles: every style of the font.

use egui::Ui;
use serde_json::Value;

use crate::places::PlaceCx;

/// What the page keeps.
#[derive(Default)]
pub struct List {}

impl List {
    pub fn show(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let _ = (ui, cx);
    }

    /// The reply to a question asked under a tag that begins with [`super::TAG`].
    pub fn answer(&mut self, tag: &'static str, out: &Result<Value, String>, cx: &mut PlaceCx<'_>) {
        let _ = (tag, out, cx);
    }
}
