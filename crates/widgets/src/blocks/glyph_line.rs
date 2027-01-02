//! Glyphs side by side on one line of paper, as many as fit, with how many there are at its end.

use egui::{Align2, FontId, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::{Face, words_in};
use glyphcraft_kit::{Look, Way, fill, gap, own, size};

use super::{Drawn, advance, edge, grouped, letter_at, wide};

const HIGH: f32 = 58.0;
const LETTER: f32 = 34.0;
/// Between two glyphs, and the least width of one: marks have none.
const BETWEEN: f32 = 14.0;
const LEAST: f32 = 8.0;

pub struct GlyphLine {
    count: usize,
}

impl GlyphLine {
    pub fn new(count: usize) -> GlyphLine {
        GlyphLine { count }
    }

    /// `names` are the glyphs from the first on; those without a drawing are passed over.
    pub fn show<'n>(self, ui: &mut Ui, drawn: Option<Drawn<'_>>, names: impl Iterator<Item = &'n str>) {
        let look = Look::of(ui);
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), HIGH), Sense::hover());
        ui.painter().rect_filled(rect, size::RADIUS, look.paper);
        edge(ui, rect, false);
        let inner = rect.shrink2(vec2(gap::m() + 2.0, 0.0));
        let count = grouped(self.count as u64);
        words_in(ui, inner, own(&count), FontId::proportional(size::WORDS), look.quiet, Align2::RIGHT_CENTER);
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, fill!("Glyphs: {count}", count).shown()));
        let Some(drawn) = drawn else { return };
        let end = inner.right() - wide(ui, &count, Face::Plain, size::WORDS) - gap::l();
        let part = LETTER / f32::from(drawn.doc.font.units_per_em.max(1));
        let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(rect));
        let way = Way::of(inner);
        let mut left = inner.left();
        for name in names {
            let Some(width) = advance(drawn, name).filter(|_| drawn.has(name)).map(|width| (width as f32 * part).max(LEAST)) else { continue };
            if left + width > end {
                break;
            }
            let place = way.rect(Rect::from_min_size(pos2(left, rect.top()), vec2(width, rect.height())));
            letter_at(&painter, drawn, name, pos2(place.left(), rect.center().y + LETTER * 0.28), LETTER, look.ink);
            left += width + BETWEEN;
        }
    }
}
