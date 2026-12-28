//! Letters side by side: black ones are in the font, gray ones are missing. Only those that are seen are drawn, so that a set of
//! tens of thousands scrolls as well as an alphabet.

use std::ops::Range;

use egui::{Align2, FontId, Rect, Role, ScrollArea, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::words_in;
use glyphcraft_kit::{Cx, Look, gap, size};

use super::{edge, shows};
use crate::name_field::picture;

/// Up to here each letter takes the width it has; more stand in columns, so that no width has to be asked for.
const FLOWING: usize = 2_000;
/// The lines of large letters that are seen at once.
const LINES: usize = 3;

/// One letter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sign {
    /// How it is shown; empty for a glyph that stands for no character or shows nothing. Then its name stands there.
    pub letter: String,
    /// The name of its glyph.
    pub name: String,
    /// The font has it.
    pub there: bool,
}

pub struct GlyphStrip<'a> {
    signs: &'a [Sign],
}

impl<'a> GlyphStrip<'a> {
    pub fn new(signs: &'a [Sign]) -> GlyphStrip<'a> {
        GlyphStrip { signs }
    }

    /// Small letters to read through, in the font of the window. They take all the room there is and scroll in it.
    pub fn show(self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 0.0;
        let width = ui.available_width();
        let flows = self.signs.len() <= FLOWING;
        let lines = if flows { self.flow(ui, width) } else { Vec::new() };
        let cell = size::LETTER + gap::S;
        let columns = ((width + gap::S) / cell).floor().max(1.0) as usize;
        let count = if flows { lines.len() } else { self.signs.len().div_ceil(columns) };
        ScrollArea::vertical().id_salt("letters").auto_shrink(false).show_rows(ui, size::CONTROL, count, |ui, seen| {
            for line in seen {
                let (rect, _) = ui.allocate_exact_size(vec2(width, size::CONTROL), Sense::hover());
                if flows {
                    for (at, left, wide) in lines.get(line).into_iter().flatten() {
                        self.letter(ui, *at, Rect::from_min_size(pos2(rect.left() + left, rect.top()), vec2(*wide, rect.height())));
                    }
                } else {
                    for at in of_line(line, columns, self.signs.len()) {
                        let left = rect.left() + (at % columns) as f32 * cell;
                        self.letter(ui, at, Rect::from_min_size(pos2(left, rect.top()), vec2(size::LETTER, rect.height())));
                    }
                }
            }
        });
    }

    /// Large letters on paper of their own, each in a cell, as `master` of the font has them: for a question about these
    /// glyphs. Three lines are seen; the rest scrolls.
    pub fn show_large(self, ui: &mut Ui, cx: &Cx<'_>, master: &str) {
        let (pad, cell) = (gap::S, size::LETTER_CELL);
        let width = ui.available_width();
        let columns = ((width - 2.0 * pad) / cell).floor().max(1.0) as usize;
        let count = self.signs.len().div_ceil(columns);
        // The cut line shows that it goes on.
        let seen = if count > LINES { LINES as f32 + 0.3 } else { count.max(1) as f32 };
        let (whole, _) = ui.allocate_exact_size(vec2(width, seen * cell + 2.0 * pad), Sense::hover());
        ui.painter().rect_filled(whole, size::RADIUS, Look::of(ui).paper);
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(whole.shrink2(vec2(pad, pad))).id_salt("large letters"));
        inner.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical().auto_shrink(false).show_rows(&mut inner, cell, count, |ui, seen| {
            for line in seen {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), cell), Sense::hover());
                for at in of_line(line, columns, self.signs.len()) {
                    let Some(sign) = self.signs.get(at) else { continue };
                    let place = Rect::from_min_size(pos2(rect.left() + (at % columns) as f32 * cell, rect.top()), vec2(cell, cell));
                    match cx.doc().filter(|_| sign.there) {
                        Some(doc) => picture(ui, place, cx.letters, doc, &sign.name, master, sign.letter.chars().next()),
                        None => draw(ui, place, sign, size::LETTER_LARGE),
                    }
                    say(ui, place, at, sign);
                }
            }
        });
        edge(ui, whole, false);
    }

    /// Where each letter stands when they follow each other as words do: its place, its left edge and its width, by lines.
    fn flow(&self, ui: &Ui, room: f32) -> Vec<Vec<(usize, f32, f32)>> {
        let (font, small) = (FontId::proportional(size::LETTER), FontId::proportional(size::SMALL));
        let mut lines: Vec<Vec<(usize, f32, f32)>> = Vec::new();
        let mut left = 0.0;
        for (at, sign) in self.signs.iter().enumerate() {
            let wide = ui.fonts_mut(|fonts| {
                if !sign.letter.is_empty() && fonts.has_glyphs(&font, &sign.letter) {
                    // An accent stands over what comes before it.
                    sign.letter.chars().map(|c| fonts.glyph_width(&font, c)).fold(0.0, f32::max)
                } else {
                    sign.name.chars().map(|c| fonts.glyph_width(&small, c)).sum()
                }
            });
            let wide = wide.ceil().clamp(gap::XS, room.max(gap::XS));
            if lines.is_empty() || left + wide > room {
                lines.push(Vec::new());
                left = 0.0;
            }
            if let Some(line) = lines.last_mut() {
                line.push((at, left, wide));
            }
            left += wide + gap::S;
        }
        lines
    }

    fn letter(&self, ui: &Ui, at: usize, place: Rect) {
        if let Some(sign) = self.signs.get(at) {
            draw(ui, place, sign, size::LETTER);
            say(ui, place, at, sign);
        }
    }
}

/// The places of the letters in a line of `columns`.
fn of_line(line: usize, columns: usize, count: usize) -> Range<usize> {
    let from = line.saturating_mul(columns).min(count);
    from..from.saturating_add(columns).min(count)
}

/// A letter in the font of the window, `high` points high. Where there is none, the name of its glyph stands there, or an empty
/// box when the name has no room.
fn draw(ui: &Ui, place: Rect, sign: &Sign, high: f32) {
    let look = Look::of(ui);
    let ink = if sign.there { look.ink } else { look.pale };
    if !sign.letter.is_empty() && shows(ui, place, &sign.letter) {
        ui.painter().text(place.center(), Align2::CENTER_CENTER, &sign.letter, FontId::proportional(high), ink);
        return;
    }
    let small = FontId::proportional(size::SMALL);
    let wide: f32 = ui.fonts_mut(|fonts| sign.name.chars().map(|c| fonts.glyph_width(&small, c)).sum());
    if high <= size::LETTER && wide.floor() > place.width() {
        let empty = Rect::from_center_size(place.center(), vec2(place.width() * 0.5, place.width() * 0.8));
        ui.painter().rect_stroke(empty, 0.0, Stroke::new(1.0, ink), StrokeKind::Inside);
    } else {
        words_in(ui, place, &sign.name, small, ink, Align2::LEFT_CENTER);
    }
}

/// The name of a letter under the pointer, and whether the font has it for those who can't see its color.
fn say(ui: &Ui, place: Rect, at: usize, sign: &Sign) {
    let response = ui.interact(place, ui.scope_id().with(("letter", at)), Sense::HOVER);
    response.widget_info(|| WidgetInfo::labeled(Role::Image, true, if sign.there { sign.name.clone() } else { format!("{}, missing", sign.name) }));
    response.on_hover_text(&sign.name);
}
