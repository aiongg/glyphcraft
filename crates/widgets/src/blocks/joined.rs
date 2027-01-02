//! The letters of one set, an arrow, and the letters they come to: the two groups that become one. They take as many lines as
//! they need, and scroll when these are higher than half of the window.

use egui::{Align2, FontId, Rect, Role, ScrollArea, Sense, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_geom::Shape as _;
use glyphcraft_kit::controls::words_in;
use glyphcraft_kit::{Look, Way, gap, size};

use super::letter_overlay::{FLOWING, column, em_in};
use super::side_mark::side_mark;
use super::{Drawn, onward};

/// The room of the mark of the side.
const MARK: f32 = size::LABEL / 2.0;

pub struct Joined<'a> {
    from: &'a [String],
    to: &'a [String],
    second: Option<bool>,
}

/// What stands at one place of the lines.
enum Item<'a> {
    Letter(&'a str),
    Arrow,
}

impl<'a> Joined<'a> {
    pub fn new(from: &'a [String], to: &'a [String]) -> Joined<'a> {
        Joined { from, to, second: None }
    }

    /// Marks at the start which glyph of a pair the sets are for: the first, or the `second`.
    pub fn side(self, second: Option<bool>) -> Joined<'a> {
        Joined { second, ..self }
    }

    pub fn show(self, ui: &mut Ui, drawn: Option<Drawn<'_>>) {
        let em = size::LETTER_ASKED;
        // High enough for accents and descenders: the letters of a line stand on one line.
        let line = em * 1.5;
        let start = if self.second.is_some() { MARK } else { 0.0 };
        let room = (ui.available_width() - start).max(line);
        let columns = self.from.len() + self.to.len() > FLOWING;
        let width = |name: &str| match drawn {
            _ if columns => column(em),
            Some(drawn) => drawn.letters.drawn_width(drawn.doc, name, drawn.master, em).max(gap::s()) + gap::s(),
            None => 2.0 * gap::s(),
        };
        let letters = |names: &'a [String]| names.iter().map(|name| (Item::Letter(name), width(name)));
        let items = letters(self.from).chain([(Item::Arrow, size::control() + gap::s())]).chain(letters(self.to));
        let mut places = Vec::new();
        let (mut x, mut lines) = (0.0, 0.0);
        for (item, wide) in items {
            if x + wide > room && x > 0.0 {
                (x, lines) = (0.0, lines + 1.0);
            }
            places.push((item, x, lines, wide));
            x += wide;
        }
        let total = (lines + 1.0) * line;
        let most = (ui.ctx().content_rect().height() / 2.0).max(line);
        // Where the rest scrolls, half a line shows that there is more.
        let height = if total > most { ((most / line - 0.5).floor().max(1.0) + 0.5) * line } else { total };
        let area = ScrollArea::vertical().id_salt("joined").max_height(height).min_scrolled_height(height).auto_shrink([false, true]);
        let response = area.show(ui, |ui| {
            let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), total), Sense::hover());
            let look = Look::of(ui);
            let way = Way::of(rect);
            if let Some(second) = self.second {
                side_mark(ui, way.rect(Rect::from_min_size(rect.min, vec2(MARK, line))), second);
            }
            for (item, x, row, wide) in places {
                let place = way.rect(Rect::from_min_size(pos2(rect.left() + start + x, rect.top() + row * line), vec2(wide, line)));
                if !ui.is_rect_visible(place) {
                    continue;
                }
                match item {
                    Item::Letter(name) => {
                        if let Some(drawn) = drawn {
                            let ink = drawn.letters.outline(drawn.doc, name, drawn.master).filter(|_| columns).map(|path| path.bounding_box());
                            let em = em_in(ink.filter(|ink| ink.is_finite()), em, wide, f32::from(drawn.doc.font.units_per_em.max(1)));
                            drawn.letters.paint_middle(ui.painter(), drawn.doc, name, drawn.master, place, em, look.ink);
                        }
                    }
                    Item::Arrow => words_in(ui, place, onward(), FontId::proportional(size::TITLE), look.quiet, Align2::CENTER_CENTER),
                }
            }
            response
        });
        let response = response.inner;
        if columns {
            return;
        }
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{} → {}", self.from.join(" "), self.to.join(" "))));
        response.on_hover_text(format!("{} → {}", self.from.join(", "), self.to.join(", ")));
    }
}
