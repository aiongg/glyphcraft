//! Letters side by side: black ones are in the font, gray ones are missing. Only those that are seen are drawn, so that a set of
//! tens of thousands scrolls as well as an alphabet.

use std::ops::Range;

use egui::{Align2, FontId, Rect, Role, ScrollArea, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::words_in;
use glyphcraft_kit::{Label, Look, Way, fill, gap, icons, own, size};

use super::{Drawn, Paper, glyph, lines_seen, rows, shows};

/// Up to here each letter takes the width it has; more stand in columns, so that no width has to be asked for.
const FLOWING: usize = 2_000;

/// One letter.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sign {
    /// How it is shown; empty for a glyph that stands for no character or shows nothing. Then its name stands there.
    pub letter: String,
    /// The name of its glyph.
    pub name: String,
    /// The font has it.
    pub there: bool,
    /// What the pointer finds out under its name, as it shows: words of the app, or names of glyphs.
    pub note: String,
    /// Something is wrong with it, which the note says: it has a red ring.
    pub bad: bool,
}

pub struct GlyphStrip<'a> {
    signs: &'a [Sign],
    lines: Option<usize>,
    empty: Label<'a>,
}

impl<'a> GlyphStrip<'a> {
    pub fn new(signs: &'a [Sign]) -> GlyphStrip<'a> {
        GlyphStrip { signs, lines: None, empty: own("") }
    }

    /// Paper that is always this many lines of large letters high, for what changes while one types.
    pub fn lines(self, lines: usize) -> GlyphStrip<'a> {
        GlyphStrip { lines: Some(lines.max(1)), ..self }
    }

    /// How high so many lines of large letters are.
    pub fn height(lines: usize) -> f32 {
        lines as f32 * (size::LETTER_CELL + gap::xs()) + 2.0 * gap::xs()
    }

    /// What stands on the paper of large letters while there are none.
    pub fn empty(self, words: impl Into<Label<'a>>) -> GlyphStrip<'a> {
        GlyphStrip { empty: words.into(), ..self }
    }

    /// Small letters to read through, in the font of the window. They take all the room there is and scroll in it.
    pub fn show(self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 0.0;
        let width = ui.available_width();
        let flows = self.signs.len() <= FLOWING;
        let lines = if flows { self.flow(ui, width) } else { Vec::new() };
        let cell = size::LETTER + gap::s();
        let columns = ((width + gap::s()) / cell).floor().max(1.0) as usize;
        let count = if flows { lines.len() } else { self.signs.len().div_ceil(columns) };
        ScrollArea::vertical().id_salt("letters").auto_shrink(false).show_rows(ui, size::control(), count, |ui, seen| {
            for line in seen {
                let (rect, _) = ui.allocate_exact_size(vec2(width, size::control()), Sense::hover());
                let way = Way::of(rect);
                if flows {
                    for (at, left, wide) in lines.get(line).into_iter().flatten() {
                        let place = Rect::from_min_size(pos2(rect.left() + left, rect.top()), vec2(*wide, rect.height()));
                        self.letter(ui, *at, way.rect(place));
                    }
                } else {
                    for at in of_line(line, columns, self.signs.len()) {
                        let left = rect.left() + (at % columns) as f32 * cell;
                        self.letter(ui, at, way.rect(Rect::from_min_size(pos2(left, rect.top()), vec2(size::LETTER, rect.height()))));
                    }
                }
            }
        });
    }

    /// Large letters on paper of their own, each in a cell, as the font has them: for a question about these glyphs. Three
    /// lines are seen; the rest scrolls.
    pub fn show_large(self, ui: &mut Ui, drawn: Option<Drawn<'_>>) {
        let step = size::LETTER_CELL + gap::xs();
        let columns = ((ui.available_width() - 2.0 * gap::s() + gap::xs()) / step).floor().max(1.0) as usize;
        let count = self.signs.len().div_ceil(columns);
        let high = self.lines.map_or_else(|| lines_seen(count), |lines| lines as f32);
        let height = high * step + 2.0 * gap::xs();
        if count == 0 && !self.empty.is_empty() {
            Paper { name: "large letters", height, total: height, step: Some(step), ..Paper::default() }.show(ui, |ui, all, _| {
                words_in(ui, all, &self.empty, FontId::proportional(size::WORDS), Look::of(ui).quiet, Align2::CENTER_CENTER);
            });
            return;
        }
        rows(ui, "large letters", height, gap::xs(), step, count, |ui, line, rect| {
            for at in of_line(line, columns, self.signs.len()) {
                let Some(sign) = self.signs.get(at) else { continue };
                let left = rect.left() + gap::s() + (at % columns) as f32 * step;
                let place = Rect::from_min_size(pos2(left, rect.top() + gap::xs() / 2.0), vec2(size::LETTER_CELL, size::LETTER_CELL));
                let place = Way::of(rect).rect(place);
                if !sign.there {
                    draw(ui, place, sign, size::LETTER_LARGE);
                } else if !glyph(ui, place, drawn, &sign.name, &sign.letter, Look::of(ui).ink) {
                    icons::paint(ui.painter(), place.center(), "not-drawn", size::ICON, Look::of(ui).quiet);
                }
                if sign.bad {
                    ui.painter().rect_stroke(place, size::RADIUS, Stroke::new(1.0, Look::of(ui).bad), StrokeKind::Inside);
                }
                say(ui, place, at, sign);
            }
        });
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
            let wide = wide.ceil().clamp(gap::xs(), room.max(gap::xs()));
            if lines.is_empty() || left + wide > room {
                lines.push(Vec::new());
                left = 0.0;
            }
            if let Some(line) = lines.last_mut() {
                line.push((at, left, wide));
            }
            left += wide + gap::s();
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
pub(super) fn of_line(line: usize, columns: usize, count: usize) -> Range<usize> {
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
        words_in(ui, place, own(&sign.name), small, ink, Align2::LEFT_CENTER);
    }
}

/// The name of a letter under the pointer, and whether the font has it for those who can't see its color.
pub(super) fn say(ui: &Ui, place: Rect, at: usize, sign: &Sign) {
    let response = ui.interact(place, ui.scope_id().with(("letter", at)), Sense::HOVER);
    response.widget_info(|| {
        let name = if sign.there { own(&sign.name) } else { fill!("{name}, missing", name = sign.name) };
        WidgetInfo::labeled(Role::Image, true, name.shown())
    });
    response.on_hover_text(if sign.note.is_empty() { sign.name.clone() } else { format!("{}\n{}", sign.name, sign.note) });
}
