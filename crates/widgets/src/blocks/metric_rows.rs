//! Glyphs one under the other with numbers of each before and after, such as its sides and its width. A picture over each column
//! says which number it is.

use egui::{Align2, FontId, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::{Face, words, words_in};
use glyphcraft_kit::tongue::{Label, own, t};
use glyphcraft_kit::{Look, Way, gap, icons, size};

use super::{Drawn, Paper, before_after, glyph, number, whole_rows, wide};
use crate::form::room_for;

/// How many rows a dialog opens with at most.
const SEEN: usize = 5;

#[derive(Clone, Debug, Default)]
pub struct MetricRow {
    pub name: String,
    /// What stands in the place of its picture while it has none.
    pub character: Option<char>,
    /// The master it is drawn in.
    pub master: String,
    /// What stands in gray before the numbers, such as the name of the master.
    pub note: String,
    /// Each number before and after, in the order of the columns; `None` for one it doesn't have.
    pub numbers: Vec<Option<(f64, f64)>>,
}

pub struct MetricRows<'a> {
    glyphs: &'a [MetricRow],
    /// The picture and the name of each column.
    columns: &'a [(&'a str, &'static str)],
    empty: Label<'a>,
    waiting: usize,
}

impl<'a> MetricRows<'a> {
    pub fn new(glyphs: &'a [MetricRow], columns: &'a [(&'a str, &'static str)]) -> MetricRows<'a> {
        MetricRows { glyphs, columns, empty: own(""), waiting: 1 }
    }

    /// What stands on the paper while there are no rows.
    pub fn empty(self, words: impl Into<Label<'a>>) -> MetricRows<'a> {
        MetricRows { empty: words.into(), ..self }
    }

    /// The room is kept for so many rows while there are none yet.
    pub fn waiting(self, rows: usize) -> MetricRows<'a> {
        MetricRows { waiting: rows, ..self }
    }

    pub fn show(self, ui: &mut Ui, drawn: Option<Drawn<'_>>) {
        let (row, count, head) = (size::glyph_row(), self.glyphs.len(), size::control() + gap::xs());
        let rows = if count == 0 { self.waiting } else { count }.clamp(1, SEEN) as f32;
        let room = room_for(ui, head + rows * row + gap::xs());
        // The rows stand right under the head, with the usual distance under the last one.
        let height = head + whole_rows(room - head + gap::xs(), gap::xs(), row) - gap::xs();
        let top = ui.cursor().min;
        let noted = self.glyphs.iter().any(|glyph| !glyph.note.is_empty());
        let total = count as f32 * row + gap::xs();
        let paper = Paper { name: "numbers", height, total, step: Some(row), head, ..Paper::default() };
        paper.show(ui, |ui, all, seen| {
            if count == 0 {
                let middle = Rect::from_min_size(all.min, vec2(all.width(), height - head));
                words_in(ui, middle, &self.empty, FontId::proportional(size::WORDS), Look::of(ui).quiet, Align2::CENTER_CENTER);
                return;
            }
            let first = (seen.min / row).floor().max(0.0) as usize;
            let last = ((seen.max / row).ceil().max(0.0) as usize).min(count);
            for at in first..last {
                let Some(one) = self.glyphs.get(at) else { continue };
                self.row(ui, at, Rect::from_min_size(pos2(all.left(), all.top() + at as f32 * row), vec2(all.width(), row)), one, noted, drawn);
            }
        });
        if count == 0 {
            return;
        }
        let line = Rect::from_min_size(top, vec2(ui.min_rect().right() - top.x, head)).with_min_y(top.y + gap::xs());
        for (at, (icon, name)) in self.columns.iter().enumerate() {
            let place = self.column(line, at);
            let sign = Rect::from_center_size(pos2(place.right() - size::ICON / 2.0, place.center().y), vec2(size::ICON, size::ICON));
            icons::paint(ui.painter(), sign.center(), icon, size::ICON, Look::of(ui).quiet);
            let response = ui.interact(sign, ui.scope_id().with(("column", at)), Sense::HOVER);
            response.widget_info(|| WidgetInfo::labeled(Role::Label, true, t(name)));
            response.on_hover_text(t(name));
        }
    }

    /// The room of all numbers at the end of `row`, counted from the left.
    fn numbers(&self, row: Rect) -> Rect {
        let right = row.right() - gap::m();
        let left = right - self.columns.len().saturating_sub(1) as f32 * (size::NUMBERS + gap::s()) - size::NUMBERS;
        Rect::from_min_max(pos2(left, row.top()), pos2(right, row.bottom()))
    }

    /// The left and the right side of a letter keep their order in every language: only the room of all numbers turns.
    fn column(&self, row: Rect, at: usize) -> Rect {
        let after = self.columns.len().saturating_sub(at + 1) as f32;
        let right = Way::of(row).rect(self.numbers(row)).right() - after * (size::NUMBERS + gap::s());
        Rect::from_min_max(pos2(right - size::NUMBERS, row.top()), pos2(right, row.bottom()))
    }

    fn row(&self, ui: &Ui, at: usize, rect: Rect, one: &MetricRow, noted: bool, drawn: Option<Drawn<'_>>) {
        let look = Look::of(ui);
        let way = Way::of(rect);
        let picture = Rect::from_min_size(pos2(rect.left() + gap::s(), rect.top()), vec2(size::glyph_row(), rect.height()));
        let in_master = drawn.map(|drawn| Drawn { master: if one.master.is_empty() { drawn.master } else { &one.master }, ..drawn });
        glyph(ui, way.rect(picture), in_master, &one.name, &one.character.map(String::from).unwrap_or_default(), look.ink);
        let mut name = rect.with_min_x(picture.right() + gap::s()).with_max_x(self.numbers(rect).left() - gap::s());
        if noted {
            let note = name.with_min_x((name.right() - size::LABEL).max(name.left()));
            words_in(ui, way.rect(note), own(&one.note), FontId::proportional(size::SMALL), look.quiet, Align2::LEFT_CENTER);
            name.max.x = note.left() - gap::s();
        }
        words(ui, way.rect(name), own(&one.name), look.text);
        let mut said = format!("{} {}", one.name, one.note);
        for (at, value) in one.numbers.iter().enumerate() {
            let (Some((was, then)), Some((_, column))) = (value, self.columns.get(at)) else { continue };
            before_after(ui, self.column(rect, at), Some(*was), *then);
            said.push_str(&format!(", {} {} → {}", t(column), number(*was), number(*then)));
        }
        let response = ui.interact(rect, ui.scope_id().with(("numbers of", at)), Sense::HOVER);
        response.widget_info(|| WidgetInfo::labeled(Role::ListItem, true, said.clone()));
        if wide(ui, &one.name, Face::Plain, size::WORDS) > name.width() || wide(ui, &one.note, Face::Plain, size::SMALL) > size::LABEL {
            response.on_hover_text(format!("{}\n{}", one.name, one.note));
        }
    }
}
