//! Large letters in rows on paper, each with guides drawn through it where they lie in the glyph. They fill the width: a wider
//! block has more of them in a row. Only what is seen is drawn.

use egui::{Rect, Stroke, Ui, pos2, vec2};
use glyphcraft_geom::Shape as _;
use glyphcraft_kit::engine::model::Guide;
use glyphcraft_kit::engine::model::guide_follow::{Holder, placed_x};
use glyphcraft_kit::{Look, Way, gap, icons, size};

use super::glyph_strip::{of_line, say};
use super::{Drawn, Paper, Sign, advance, shows};

/// The least width of a letter's room, from one row to the next, and what stays free between the lines of two guides.
const CELL: f32 = 48.0;
const ROW: f32 = 48.0;
const BETWEEN: f32 = 8.0;
/// At the left and the right edge of the paper, and above and under a letter.
fn edge() -> f32 {
    gap::l()
}
const INSET: f32 = 2.0;
const EM: f32 = 30.0;
/// The heights, as parts of the em, that every row has room for.
const HIGH: f64 = 0.8;
const LOW: f64 = -0.25;
/// The most rows seen before the block is given more height.
const FIRST: f32 = 4.0;

pub struct GuidedLetters<'a> {
    signs: &'a [Sign],
    guides: &'a [&'a Guide],
}

impl<'a> GuidedLetters<'a> {
    pub fn new(signs: &'a [Sign], guides: &'a [&'a Guide]) -> GuidedLetters<'a> {
        GuidedLetters { signs, guides }
    }

    /// The height the block asks for, and the least it is of use with.
    pub fn height() -> f32 {
        FIRST * ROW + gap::xs()
    }
    pub fn least() -> f32 {
        ROW + gap::xs()
    }
    /// The room under it for how many letters it has.
    pub fn count_high() -> f32 {
        gap::xs() + size::control()
    }

    pub fn show(self, ui: &mut Ui, height: f32, drawn: Option<Drawn<'_>>) {
        let width = ui.available_width();
        let paper = Rect::from_min_size(ui.cursor().min, vec2(width, height));
        ui.painter().rect_filled(paper, size::RADIUS, Look::of(ui).paper);
        let room = (width - 2.0 * edge()).max(CELL);
        let columns = ((room + BETWEEN) / CELL).floor().max(1.0) as usize;
        let cell = (room + BETWEEN) / columns as f32;
        let count = self.signs.len().div_ceil(columns);
        let total = count as f32 * ROW + gap::xs();
        let sheet = Paper { name: "guided letters", height, total, step: Some(ROW), bare: true, ..Paper::default() };
        sheet.show(ui, |ui, all, seen| {
            let first = (seen.min / ROW).floor().max(0.0) as usize;
            let last = ((seen.max / ROW).ceil().max(0.0) as usize).min(count);
            for at in (first..last).flat_map(|line| of_line(line, columns, self.signs.len())) {
                let Some(sign) = self.signs.get(at) else { continue };
                let (left, top) = (edge() + (at % columns) as f32 * cell, gap::xs() / 2.0 + (at / columns) as f32 * ROW);
                let place = Rect::from_min_size(pos2(paper.left() + left, all.top() + top), vec2(cell - BETWEEN, ROW));
                let place = Way::of(paper).rect(place);
                self.letter(ui, place, sign, drawn);
                say(ui, place, at, sign);
            }
        });
    }

    fn letter(&self, ui: &Ui, place: Rect, sign: &Sign, drawn: Option<Drawn<'_>>) {
        let look = Look::of(ui);
        let Some(drawn) = drawn else { return };
        let upm = f64::from(drawn.doc.font.units_per_em.max(1));
        let ink = drawn.letters.outline(drawn.doc, &sign.name, drawn.master).filter(|path| !path.elements().is_empty());
        let ink = ink.map(|path| path.bounding_box()).filter(|ink| ink.is_finite());
        let width = advance(drawn, &sign.name).filter(|width| width.is_finite()).unwrap_or(0.0);

        // A guide above or below the letters is seen too, but one so far away that they would be too small.
        let near = |y: &f64| (-upm..=2.0 * upm).contains(y);
        let heights = self.guides.iter().map(|guide| guide.y).filter(near);
        let (mut high, mut low) = heights.fold((HIGH * upm, LOW * upm), |(high, low), y| (high.max(y), low.min(y)));
        let inner = place.shrink2(vec2(0.0, INSET));
        let all = f64::from(inner.height());
        let mut scale = (f64::from(EM) / upm).min(all / (high - low));
        let line = all / 2.0 + (high + low) / 2.0 * scale;
        let mut middle = width / 2.0;
        if let Some(ink) = ink {
            (high, low) = (ink.y1, ink.y0);
            middle = (ink.x0 + ink.x1) / 2.0;
            // A letter that is higher or wider than its room is smaller.
            scale = scale.min(all / (high - low).max(1.0)).min(f64::from(place.width() + BETWEEN - 2.0) / ink.width().max(1.0));
        }
        // It stands on the line of the others, unless it would leave its room.
        let line = if ink.is_some() { line.min(all + low * scale).max(high * scale) } else { line };
        let origin = pos2(place.center().x - (middle * scale) as f32, inner.top() + line as f32);
        if ink.is_some() {
            drawn.letters.paint(ui.painter(), drawn.doc, &sign.name, drawn.master, origin, scale as f32, look.ink);
        } else if sign.letter.is_empty() || !shows(ui, place, &sign.letter) {
            icons::paint(ui.painter(), place.center(), "not-drawn", size::ICON, look.quiet);
        } else {
            let font = egui::FontId::proportional(size::LETTER_LARGE);
            ui.painter().text(place.center(), egui::Align2::CENTER_CENTER, &sign.letter, font, look.pale);
        }

        let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(place));
        for guide in self.guides {
            let x = placed_x(guide, Holder::Master, width);
            let at = origin + vec2((x * scale) as f32, (-guide.y * scale) as f32);
            let (sin, cos) = guide.angle.to_radians().sin_cos();
            // Long enough to cross the room from wherever the guide is held.
            let reach = (at.distance(place.center()) + place.width() + ROW).min(1.0e5);
            let by = vec2(cos as f32, -sin as f32) * reach;
            if at.is_finite() && by.is_finite() {
                painter.line_segment([at - by, at + by], Stroke::new(1.0, look.hand));
            }
        }
    }
}
