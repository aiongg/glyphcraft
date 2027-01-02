//! Names side by side on paper, such as the instances that will be: as many in a line as there is room for. Those that are there
//! already are gray, with ✓.

use egui::{Align2, FontId, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::{Face, words, words_in};
use glyphcraft_kit::{Look, Way, gap, icons, own, size};

use super::{rows, whole_rows, wide};
use crate::form::room_for;

/// The most lines a dialog opens with.
const SEEN: usize = 8;

#[derive(Clone, Debug, Default)]
pub struct Named {
    pub name: String,
    /// It is there already.
    pub there: bool,
}

pub struct NameGrid<'a> {
    name: &'a str,
    names: &'a [Named],
    columns: usize,
}

impl<'a> NameGrid<'a> {
    /// `name` is for its ids.
    pub fn new(name: &'a str, names: &'a [Named]) -> NameGrid<'a> {
        NameGrid { name, names, columns: 0 }
    }

    /// So many in a line, when they fit: names that belong together then stand under each other.
    pub fn columns(self, columns: usize) -> NameGrid<'a> {
        NameGrid { columns, ..self }
    }

    pub fn show(self, ui: &mut Ui) {
        let room = ui.available_width() - 2.0 * gap::m();
        let long = |one: &Named| wide(ui, &one.name, Face::Plain, size::WORDS) + if one.there { size::ICON + gap::xs() } else { 0.0 };
        let widest = self.names.iter().map(long).fold(1.0, f32::max) + gap::m();
        let fit = ((room + gap::m()) / widest).floor().max(1.0) as usize;
        let columns = if (1..=fit).contains(&self.columns) { self.columns } else { fit };
        let lines = self.names.len().div_ceil(columns);
        let (row, pad) = (size::control(), gap::xs());
        let height = whole_rows(room_for(ui, lines.clamp(1, SEEN) as f32 * row + 2.0 * pad), pad, row);
        rows(ui, self.name, height, pad, row, lines, |ui, line, rect| {
            let (look, way) = (Look::of(ui), Way::of(rect));
            let each = (rect.width() - 2.0 * gap::m()) / columns as f32;
            let first = line.saturating_mul(columns);
            for (at, one) in self.names.iter().enumerate().skip(first).take(columns) {
                let left = rect.left() + gap::m() + (at - first) as f32 * each;
                let place = egui::Rect::from_min_size(pos2(left, rect.top()), vec2(each - gap::s(), row));
                ui.interact(way.rect(place), ui.scope_id().with((self.name, at)), Sense::HOVER)
                    .widget_info(|| WidgetInfo::selected(Role::ListItem, true, one.there, &one.name));
                if !one.there {
                    words(ui, way.rect(place), own(&one.name), look.text);
                    continue;
                }
                let name = place.with_max_x(place.right() - size::ICON - gap::xs());
                words_in(ui, way.rect(name), own(&one.name), FontId::proportional(size::WORDS), look.quiet, Align2::LEFT_CENTER);
                let end = name.left() + wide(ui, &one.name, Face::Plain, size::WORDS).min(name.width());
                let sign = pos2(end + gap::xs() + size::ICON / 2.0, place.center().y);
                icons::paint(ui.painter(), way.pos(sign), "check", size::ICON, look.quiet);
            }
        });
    }
}
