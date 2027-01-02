//! What becomes of a glyph, as a sign: a letter in a box when it is built from components, a dashed box when it comes in empty,
//! ✓ when the font has it.

use egui::{Role, Sense, Ui, WidgetInfo, vec2};
use glyphcraft_kit::controls::words_in;
use glyphcraft_kit::{Look, Way, gap, icons, own, size, t};

use super::grouped;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlyphState {
    FromComponents,
    Empty,
    There,
    /// The font doesn't have it yet.
    Missing,
}

impl GlyphState {
    pub(super) fn icon(self) -> &'static str {
        match self {
            GlyphState::FromComponents => "from-parts",
            GlyphState::Empty => "not-drawn",
            GlyphState::There => "check",
            GlyphState::Missing => "plus",
        }
    }

    /// Its name in English. It stands under the pointer and is told to those who can't see the sign.
    pub fn name(self) -> &'static str {
        match self {
            GlyphState::FromComponents => "From components",
            GlyphState::Empty => "Empty",
            GlyphState::There => "In the font",
            GlyphState::Missing => "Add to Font",
        }
    }

    /// The sign alone, at the end of a row or before a heading.
    pub fn show(self, ui: &mut Ui) {
        self.draw(ui, None);
    }

    /// The sign with how many glyphs that are; nothing for 0.
    pub fn count(self, ui: &mut Ui, glyphs: u64) {
        if glyphs > 0 {
            self.draw(ui, Some(grouped(glyphs)));
        }
    }

    fn draw(self, ui: &mut Ui, count: Option<String>) {
        let look = Look::of(ui);
        let font = egui::FontId::proportional(size::SMALL);
        let wide =
            count.as_ref().map_or(0.0, |count| gap::xs() + ui.painter().layout_no_wrap(count.clone(), font.clone(), look.quiet).size().x.ceil());
        let (rect, response) = ui.allocate_exact_size(vec2(size::ICON + wide, size::control()), Sense::hover());
        let (sign, number) = rect.split_left_right_at_x(rect.left() + size::ICON);
        let way = Way::of(rect);
        icons::paint(ui.painter(), way.rect(sign).center(), self.icon(), size::ICON, look.quiet);
        let name = match &count {
            Some(count) => {
                let place = way.rect(number.with_min_x(number.left() + gap::xs()));
                words_in(ui, place, own(count), font, look.quiet, egui::Align2::LEFT_CENTER);
                format!("{}: {count}", t(self.name()))
            }
            None => t(self.name()).to_owned(),
        };
        response.widget_info(|| WidgetInfo::labeled(Role::Image, true, &name));
        response.on_hover_text(t(self.name()));
    }
}
