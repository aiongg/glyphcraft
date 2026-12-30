//! What there is and what takes its place, with an arrow between them.

use egui::{RichText, Ui};
use glyphcraft_kit::{Look, gap, size};

/// `told` is what the pointer finds out over the first.
pub fn from_to(ui: &mut Ui, from: &str, to: &str, told: &str) {
    let look = Look::of(ui);
    let words = |text: &str| RichText::new(text).size(size::TITLE);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap::m();
        let first = ui.label(words(from).color(look.text));
        if !told.is_empty() {
            first.on_hover_text(told);
        }
        ui.label(words("→").color(look.quiet));
        ui.label(words(to).color(look.text));
    });
}
