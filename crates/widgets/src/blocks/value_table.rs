//! Numbers in rows and columns, as they are and as they become: the old ones small and gray over the new one. A number that stays is
//! gray. Under them what goes altogether, crossed out.

use egui::{Align2, FontId, Rect, Role, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::{Face, words, words_as, words_in};
use glyphcraft_kit::dialog::rows_apart;
use glyphcraft_kit::{Look, gap, own, size, unsorted};

use super::busy::turning;
use super::{line, lines_seen, number, rows, wide};

/// What several things have now, from the least to the most, and what all of them get.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Valued {
    pub from: f64,
    pub to: f64,
    pub then: f64,
}

impl Valued {
    fn stays(&self) -> bool {
        self.from == self.then && self.to == self.then
    }

    fn was(&self) -> String {
        if self.from == self.to {
            return number(self.from);
        }
        // Before a minus the dash needs room.
        let dash = if self.to < 0.0 { " – " } else { "–" };
        format!("{}{dash}{}", number(self.from), number(self.to))
    }
}

/// A row: its name, and the number in each column, `None` where it has none.
pub type ValueRow<'a> = (&'a str, Vec<Option<Valued>>);

pub struct ValueTable<'a> {
    columns: &'a [&'a str],
    rows: &'a [ValueRow<'a>],
    gone: &'a [(String, String)],
    waiting: bool,
}

impl<'a> ValueTable<'a> {
    pub fn new(columns: &'a [&'a str], rows: &'a [ValueRow<'a>]) -> ValueTable<'a> {
        ValueTable { columns, rows, gone: &[], waiting: false }
    }

    /// What goes: whose it is, and what.
    pub fn gone(self, gone: &'a [(String, String)]) -> ValueTable<'a> {
        ValueTable { gone, ..self }
    }

    /// The values are being calculated: the ring turns where they will be.
    pub fn waiting(self, waiting: bool) -> ValueTable<'a> {
        ValueTable { waiting, ..self }
    }

    pub fn show(self, ui: &mut Ui) {
        let look = Look::of(ui);
        let names = self.rows.iter().map(|(name, _)| wide(ui, name, Face::Plain, size::WORDS)).fold(0.0, f32::max) + gap::xl();
        let each = (ui.available_width() - names).max(0.0) / self.columns.len().max(1) as f32;
        let cell = |rect: Rect, at: usize| {
            let left = rect.left() + names + at as f32 * each;
            Rect::from_min_max(pos2(left, rect.top()), pos2(left + each - gap::s(), rect.bottom()))
        };
        let (heads, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::control()), Sense::hover());
        for (at, name) in self.columns.iter().enumerate() {
            words(ui, cell(heads, at), unsorted(*name), look.quiet);
        }
        let top = ui.cursor().top();
        for (name, values) in self.rows {
            let changes = values.iter().flatten().any(|value| !value.stays());
            let (rect, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), if changes { size::tall() } else { size::control() }), Sense::hover());
            words(ui, rect.with_max_x(rect.left() + names), unsorted(*name), look.text);
            let mut said = (*name).to_owned();
            for (at, value) in values.iter().enumerate() {
                let (Some(value), place) = (value, cell(rect, at)) else { continue };
                let column = self.columns.get(at).copied().unwrap_or_default();
                if value.stays() {
                    words(ui, place, unsorted(&value.was()), look.quiet);
                    said.push_str(&format!(", {column} {}", value.was()));
                    continue;
                }
                let (was, then) = place.split_top_bottom_at_y(place.center().y);
                words_in(ui, was, own(format!("{} →", value.was())), FontId::proportional(size::SMALL), look.quiet, Align2::LEFT_CENTER);
                words_as(ui, then, unsorted(&number(value.then)), Face::Bold, look.text);
                said.push_str(&format!(", {column} {} → {}", value.was(), number(value.then)));
            }
            response.widget_info(|| WidgetInfo::labeled(Role::Label, true, said.as_str()));
        }
        if self.waiting {
            let values = Rect::from_min_max(pos2(heads.left() + names, top), pos2(heads.right(), ui.min_rect().bottom()));
            turning(ui, values.center());
        }
        if !self.gone.is_empty() {
            line(ui);
            self.crossed_out(ui);
        }
    }

    fn crossed_out(&self, ui: &mut Ui) {
        let row = size::control();
        let height = lines_seen(self.gone.len()) * row + rows_apart();
        rows(ui, "removed", height, rows_apart() / 2.0, row, self.gone.len(), |ui, at, rect| {
            let Some((whose, what)) = self.gone.get(at) else { return };
            let look = Look::of(ui);
            let rect = rect.shrink2(vec2(gap::m(), 0.0));
            let (left, right) = rect.split_left_right_at_fraction(0.5);
            words(ui, left.with_max_x(left.right() - gap::s()), unsorted(whose), look.text);
            words(ui, right, unsorted(what), look.quiet);
            let long = wide(ui, what, Face::Plain, size::WORDS).min(right.width());
            ui.painter().hline(right.left()..=right.left() + long, right.center().y, Stroke::new(1.0, look.quiet));
            let response = ui.interact(rect, ui.scope_id().with(("removed", at)), Sense::HOVER);
            response.widget_info(|| WidgetInfo::labeled(Role::ListItem, true, format!("Removed: {whose}, {what}")));
            response.on_hover_text("Removed");
        });
    }
}
