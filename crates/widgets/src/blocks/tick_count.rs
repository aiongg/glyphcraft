//! A box to tick with its name, what belongs to it after the name, and how many it is about at the end of the line.

use egui::{Align, Align2, FontId, Role, Sense, Ui, UiBuilder, WidgetInfo, vec2};
use glyphcraft_kit::controls::{check, fresh, words_in};
use glyphcraft_kit::tongue::{Label, own, t};
use glyphcraft_kit::{Look, Way, gap, size, way};

use super::grouped;

pub struct TickCount<'a> {
    name: &'static str,
    on: bool,
    count: Option<u64>,
    hint: Label<'a>,
}

impl<'a> TickCount<'a> {
    pub fn new(name: &'static str, on: bool) -> TickCount<'a> {
        TickCount { name, on, count: None, hint: own("") }
    }

    /// How many it is about.
    pub fn count(self, count: Option<usize>) -> TickCount<'a> {
        TickCount { count: count.map(|count| count as u64), ..self }
    }

    /// What the pointer over the count says.
    pub fn hint(self, hint: impl Into<Label<'a>>) -> TickCount<'a> {
        TickCount { hint: hint.into(), ..self }
    }

    /// The new state after a click. `after` adds what stands after the name, such as a field.
    pub fn show(self, ui: &mut Ui, after: impl FnOnce(&mut Ui)) -> Option<bool> {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::control()), Sense::hover());
        let mut row = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(self.name).layout(way::from_start(Align::Center)));
        let turned = check(&mut row, self.name, self.on).filter(|_| fresh(ui));
        row.add_space(gap::s());
        after(&mut row);
        if let Some(count) = self.count {
            let look = Look::of(ui);
            let words = grouped(count);
            let place = Way::of(rect).rect(rect.with_min_x(rect.right() - size::CODE));
            words_in(ui, place, own(&words), FontId::proportional(size::WORDS), look.quiet, Align2::RIGHT_CENTER);
            let response = ui.interact(place, ui.scope_id().with(("count", self.name)), Sense::hover());
            response.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{}: {words}", t(self.name))));
            if !self.hint.is_empty() {
                response.on_hover_text(self.hint.shown());
            }
        }
        turned
    }
}
