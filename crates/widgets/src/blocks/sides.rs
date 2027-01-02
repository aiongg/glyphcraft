//! Things that stand side by side, each under its name: what two states have.

use egui::{RichText, Ui, UiBuilder};
use glyphcraft_kit::tongue::Label;
use glyphcraft_kit::{Look, size, way};

/// One column for each name, all as wide; `fill` draws what stands under the name at that place.
pub fn sides<'a>(ui: &mut Ui, names: &[impl Clone + Into<Label<'a>>], mut fill: impl FnMut(&mut Ui, usize)) {
    if names.is_empty() {
        return;
    }
    let look = Look::of(ui);
    ui.columns(names.len(), |columns| {
        // egui places them from the left in every language.
        if way::from_right() {
            columns.reverse();
        }
        for (at, (ui, name)) in columns.iter_mut().zip(names).enumerate() {
            let name: Label<'_> = name.clone().into();
            let layout = way::layout(*ui.layout());
            ui.scope_builder(UiBuilder::new().layout(layout), |ui| {
                ui.label(RichText::new(name.shown()).size(size::WORDS).color(look.quiet));
                ui.push_id(("side", at), |ui| fill(ui, at));
            });
        }
    });
}
