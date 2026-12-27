//! The rows of a form: the name at the left in a column of its own, the field after it. A row allocates its full height at
//! once, because craft measures a section before it shows it.

use craft::ui::contract::{Props as _, ShowContainer as _};
use craft::ui::sections::Section;
use egui::{Align, Layout, Sense, Ui, vec2};
use glyphcraft_kit::controls::{icon_button, words};
use glyphcraft_kit::{Look, gap, size};

/// The column of the names in a window. A panel has [`size::LABEL`].
pub const LABEL: f32 = 136.0;

/// A row one control high.
pub fn row<R>(ui: &mut Ui, name: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    tall_row(ui, name, size::CONTROL, add)
}

/// A row `height` high; its name stands beside the first line.
pub fn tall_row<R>(ui: &mut Ui, name: &str, height: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let width = ui.available_width();
    let align = if height > size::CONTROL { Align::Min } else { Align::Center };
    ui.allocate_ui_with_layout(vec2(width, height), Layout::left_to_right(align), |ui| {
        ui.set_min_height(height);
        ui.spacing_mut().item_spacing.x = gap::S;
        let (rect, response) = ui.allocate_exact_size(vec2(LABEL.min(width * 0.4), size::CONTROL), Sense::hover());
        words(ui, rect, name, Look::of(ui).quiet);
        response.on_hover_text(name);
        add(ui)
    })
    .inner
}

/// A sentence under the field of the row above, in the color of a warning.
pub fn warn(ui: &mut Ui, sentence: &str) {
    note(ui, sentence, Look::of(ui).warn);
}

/// A sentence under the field of the row above.
pub fn note(ui: &mut Ui, sentence: &str, color: egui::Color32) {
    let width = ui.available_width();
    let indent = LABEL.min(width * 0.4) + gap::S;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(indent);
        let room = (width - indent).max(80.0);
        let text = egui::RichText::new(sentence).size(size::SMALL).color(color);
        ui.allocate_ui_with_layout(vec2(room, 0.0), Layout::top_down(Align::Min), |ui| {
            ui.set_width(room);
            ui.add(egui::Label::new(text).wrap());
        });
    });
}

/// A section with a **+** at the end of its heading; `true` when it was pressed. `tip` names what it adds.
pub fn section_plus(ui: &mut Ui, heading: &str, tip: &str, mut add: impl FnMut(&mut Ui)) -> bool {
    let mut pressed = false;
    let _ = Section::new(heading.to_owned())
        .id_salt(heading.to_owned())
        .controls(|ui, _| pressed |= icon_button(ui, "plus", tip, true))
        .show(ui, |ui, _| add(ui));
    pressed
}
