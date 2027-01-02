//! What there is and what takes its place, with an arrow between them.

use egui::{RichText, Ui};
use glyphcraft_kit::{Label, Look, gap, size};

use super::onward;

/// `told` is what the pointer finds out over the first.
pub fn from_to<'l>(ui: &mut Ui, from: impl Into<Label<'l>>, to: impl Into<Label<'l>>, told: impl Into<Label<'l>>) {
    let (from, to, told) = (from.into(), to.into(), told.into());
    let look = Look::of(ui);
    let words = |text: &str| RichText::new(text).size(size::TITLE);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap::m();
        let first = ui.label(words(from.shown()).color(look.text));
        if !told.is_empty() {
            first.on_hover_text(told.shown());
        }
        ui.label(words(onward().shown()).color(look.quiet));
        ui.label(words(to.shown()).color(look.text));
    });
}
