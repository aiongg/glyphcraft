//! The letters of one set, an arrow, and the letters they come to: the two groups that become one. More than a few lines of
//! them end in the number of the others.

use egui::{Align2, FontId, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::words_in;
use glyphcraft_kit::{Look, gap, size};

use super::side_mark::side_mark;
use super::{Drawn, LINES};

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
    More(usize),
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
        let width = |name: &str| drawn.map_or(0.0, |drawn| drawn.letters.drawn_width(drawn.doc, name, drawn.master, em)).max(gap::S) + gap::S;
        // Each set gets its letters as far as half of the lines take them.
        let most = room * LINES as f32 / 2.0 - size::CONTROL;
        let mut items = Vec::new();
        for (half, names) in [self.from, self.to].into_iter().enumerate() {
            if half == 1 {
                items.push((Item::Arrow, size::CONTROL + gap::S));
            }
            let mut used = 0.0;
            for (at, name) in names.iter().enumerate() {
                let wide = width(name);
                if used + wide > most {
                    items.push((Item::More(names.len() - at), size::LABEL / 2.0));
                    break;
                }
                used += wide;
                items.push((Item::Letter(name), wide));
            }
        }
        let mut places = Vec::new();
        let (mut x, mut lines) = (0.0, 0.0);
        for (item, wide) in items {
            if x + wide > room && x > 0.0 {
                (x, lines) = (0.0, lines + 1.0);
            }
            places.push((item, x, lines, wide));
            x += wide;
        }
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), (lines + 1.0) * line), Sense::hover());
        let look = Look::of(ui);
        if let Some(second) = self.second {
            side_mark(ui, Rect::from_min_size(rect.min, vec2(MARK, line)), second);
        }
        for (item, x, row, wide) in places {
            let place = Rect::from_min_size(pos2(rect.left() + start + x, rect.top() + row * line), vec2(wide, line));
            match item {
                Item::Letter(name) => {
                    if let Some(drawn) = drawn {
                        drawn.letters.paint_middle(ui.painter(), drawn.doc, name, drawn.master, place, em, look.ink);
                    }
                }
                Item::Arrow => words_in(ui, place, "→", FontId::proportional(size::TITLE), look.quiet, Align2::CENTER_CENTER),
                Item::More(count) => words_in(ui, place, &format!("+{count}"), FontId::proportional(size::WORDS), look.quiet, Align2::LEFT_CENTER),
            }
        }
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{} → {}", self.from.join(" "), self.to.join(" "))));
        response.on_hover_text(format!("{} → {}", self.from.join(", "), self.to.join(", ")));
    }
}
