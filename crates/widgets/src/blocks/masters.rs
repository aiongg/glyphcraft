//! The button nn at the right end of the first row of a dialog: a change is for the master in view, or for all of them. The yellow
//! sign stands beside it when something is not as it should be.

use egui::{Align, Rect, Ui, UiBuilder, vec2};
use glyphcraft_kit::controls::icon_toggle;
use glyphcraft_kit::{gap, size, told_as, way};

use super::warning;

pub struct AllMasters<'a> {
    all: bool,
    sign: Option<&'a str>,
}

impl<'a> AllMasters<'a> {
    pub fn new(all: bool) -> AllMasters<'a> {
        AllMasters { all, sign: None }
    }

    /// The yellow sign, with what is wrong, in English, under the pointer. Each sentence is a line of its own.
    pub fn sign(self, what: Option<&'a str>) -> AllMasters<'a> {
        AllMasters { sign: what, ..self }
    }

    /// Stands in the row that begins at `top`, which is laid out already, and takes no room of its own.
    /// Gives the new state when the button was pressed.
    pub fn show(self, ui: &mut Ui, top: f32) -> Option<bool> {
        let row = Rect::from_min_size(egui::pos2(ui.max_rect().left(), top), vec2(ui.max_rect().width(), size::control()));
        let mut end = ui.new_child(UiBuilder::new().id_salt("All Masters").max_rect(row).layout(way::from_end(Align::Center)));
        end.spacing_mut().item_spacing.x = gap::s();
        let pressed = icon_toggle(&mut end, "weights", "All Masters", self.all);
        if let Some(what) = self.sign {
            warning(&mut end, told_as(what));
        }
        pressed.then_some(!self.all)
    }
}
