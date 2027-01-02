//! A box to tick with its name, what belongs to it after the name, and how many it is about at the end of the line.

use egui::{Align, Align2, FontId, Layout, Role, Sense, Ui, UiBuilder, WidgetInfo, vec2};
use glyphcraft_kit::controls::{check, fresh, words_in};
use glyphcraft_kit::{Look, gap, size, unsorted};

use super::grouped;

pub struct TickCount<'a> {
    name: &'a str,
    on: bool,
    count: Option<u64>,
    hint: &'a str,
}

impl<'a> TickCount<'a> {
    pub fn new(name: &'a str, on: bool) -> TickCount<'a> {
        TickCount { name, on, count: None, hint: "" }
    }

    /// How many it is about.
    pub fn count(self, count: Option<usize>) -> TickCount<'a> {
        TickCount { count: count.map(|count| count as u64), ..self }
    }

    /// What the pointer over the count says.
    pub fn hint(self, hint: &'a str) -> TickCount<'a> {
        TickCount { hint, ..self }
    }

    /// The new state after a click. `after` adds what stands after the name, such as a field.
    pub fn show(self, ui: &mut Ui, after: impl FnOnce(&mut Ui)) -> Option<bool> {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::control()), Sense::hover());
        let mut row = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(self.name).layout(Layout::left_to_right(Align::Center)));
        let turned = check(&mut row, unsorted(self.name), self.on).filter(|_| fresh(ui));
        row.add_space(gap::s());
        after(&mut row);
        if let Some(count) = self.count {
            let look = Look::of(ui);
            let words = grouped(count);
            let place = rect.with_min_x(rect.right() - size::CODE);
            words_in(ui, place, unsorted(&words), FontId::proportional(size::WORDS), look.quiet, Align2::RIGHT_CENTER);
            let response = ui.interact(place, ui.scope_id().with(("count", self.name)), Sense::hover());
            response.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{}: {words}", self.name)));
            if !self.hint.is_empty() {
                response.on_hover_text(self.hint);
            }
        }
        turned
    }
}
