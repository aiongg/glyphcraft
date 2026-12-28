//! Things that stand side by side, each under its name: what two states have.

use egui::{RichText, Ui};
use glyphcraft_kit::{Look, size};

/// One column for each name, all as wide; `fill` draws what stands under the name at that place.
pub fn sides(ui: &mut Ui, names: &[String], mut fill: impl FnMut(&mut Ui, usize)) {
    if names.is_empty() {
        return;
    }
    let look = Look::of(ui);
    ui.columns(names.len(), |columns| {
        for (at, (ui, name)) in columns.iter_mut().zip(names).enumerate() {
            ui.label(RichText::new(name).size(size::WORDS).color(look.quiet));
            ui.push_id(("side", at), |ui| fill(ui, at));
        }
    });
}
