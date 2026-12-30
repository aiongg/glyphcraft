//! What stands in the place of a part that isn't built.

use egui::{Sense, Ui, vec2};

use crate::controls::words;
use crate::look::{Look, size};

/// Says that the part isn't built yet. What it will have stands in the list, under its number.
pub fn show(ui: &mut Ui) {
    // A row has its height from the start: craft measures a section before it shows it.
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::control()), Sense::hover());
    words(ui, rect, "Not built yet", Look::of(ui).quiet);
}
