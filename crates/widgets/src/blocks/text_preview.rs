//! A line of text in the font: as it is in pale blue, and over it in black as it will be. Both stand in the middle, as large as
//! there is room.

use egui::{Color32, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_kit::{Look, fill, gap, size};

use super::{Drawn, edge, letter_at};

/// Where the letters stand under the middle of the paper, as a part of the em: capitals are in the middle then.
const FOOT: f32 = 0.33;

/// How a letter stands in the line, in font units.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stand {
    /// How far its drawing is moved to the right.
    pub moved: f64,
    /// The way to the next letter: its width, with kerning where there is any.
    pub width: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Letter {
    pub name: String,
    pub was: Stand,
    pub then: Stand,
}

pub struct TextPreview<'a> {
    letters: &'a [Letter],
}

impl<'a> TextPreview<'a> {
    pub fn new(letters: &'a [Letter]) -> TextPreview<'a> {
        TextPreview { letters }
    }

    pub fn show(self, ui: &mut Ui, drawn: Option<Drawn<'_>>) {
        let look = Look::of(ui);
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), size::STAGE), Sense::hover());
        ui.painter().rect_filled(rect, size::RADIUS, look.paper);
        edge(ui, rect, false);
        let said: Vec<&str> = self.letters.iter().map(|letter| letter.name.as_str()).collect();
        response.widget_info(|| WidgetInfo::labeled(Role::Image, true, fill!("Preview: {letters}", letters = said.join(" ")).shown()));
        let Some(drawn) = drawn else { return };
        let long = |stand: fn(&Letter) -> Stand| self.letters.iter().map(|letter| stand(letter).width).sum::<f64>();
        let (was, then) = (long(|letter| letter.was), long(|letter| letter.then));
        let upm = f64::from(drawn.doc.font.units_per_em.max(1));
        let em = size::LETTER_STAGE.min(((f64::from(rect.width() - 2.0 * gap::l())) * upm / was.max(then).max(1.0)) as f32);
        let painter = ui.painter().with_clip_rect(rect.shrink(1.0).intersect(ui.clip_rect()));
        let line = |stand: fn(&Letter) -> Stand, long: f64, ink: Color32| {
            let part = f64::from(em) / upm;
            let mut x = f64::from(rect.center().x) - long * part / 2.0;
            for letter in self.letters {
                let own = stand(letter);
                let at = pos2((x + own.moved * part) as f32, rect.center().y + em * FOOT);
                letter_at(&painter, drawn, &letter.name, at, em, ink);
                x += own.width * part;
            }
        };
        if self.letters.iter().any(|letter| letter.was != letter.then) {
            line(|letter| letter.was, was, look.side);
        }
        line(|letter| letter.then, then, look.ink);
    }
}
