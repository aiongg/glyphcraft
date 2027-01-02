//! The cell of a glyph that a set holds and the font lacks: its character or picture, pale, and a line of words.

use egui::{Align2, FontId, Rect, Response, Sense, Stroke, Ui, vec2};
use glyphcraft_kit::controls::words_in;
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::engine::model::glyphdata::han_parts;
use glyphcraft_kit::faces::stand_in;
use glyphcraft_kit::tongue::{Label, own};
use glyphcraft_kit::{Look, size};

use crate::glyph_cell::{GlyphCell, LINE, name_and_codes};

pub struct MissingCell<'a> {
    pub name: &'a str,
    pub code_point: Option<u32>,
    /// The font that lacks it.
    pub font: Option<&'a Font>,
    /// It is of the set Components, whose official picture stands for it.
    pub component: bool,
    pub chosen: bool,
    pub current: bool,
    /// The line under the drawing; small cells have none.
    pub words: Option<Label<'a>>,
}

impl MissingCell<'_> {
    pub fn show(&self, ui: &mut Ui, rect: Rect) -> Response {
        let look = Look::of(ui);
        let response = ui.interact(rect, ui.scope_id().with(self.name), Sense::click_and_drag());
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, self.chosen, self.name));
        let inner = rect.shrink(2.0);
        if self.chosen {
            ui.painter().rect_filled(inner, size::RADIUS, look.soft);
        } else if response.hovered() {
            ui.painter().rect_filled(inner, size::RADIUS, look.hover);
        }
        if self.current {
            ui.painter().rect_stroke(inner, size::RADIUS, Stroke::new(1.0, look.hold), egui::StrokeKind::Inside);
        }
        let named = self.words.is_some();
        let (drawing, below) = inner.split_top_bottom_at_y(inner.bottom() - GlyphCell::words_height(named, 0));
        let letter = drawing.with_min_y(drawing.top() + GlyphCell::signs_height(named)).shrink(3.0);
        let pale = look.pale.gamma_multiply(0.6);
        let list = self.component.then(han_parts::parts);
        let part = list.and_then(|list| list.of(self.name, self.code_point).and_then(|at| list.components.get(at)));
        // A component's picture fills its square: smaller, it stands like the drawn letters beside it.
        let picture = part.map(|part| &part.picture).or_else(|| self.code_point.and_then(han_parts::stroke_picture));
        let room = if part.is_some() { letter.shrink(letter.height() * 0.1) } else { letter };
        if !picture.is_some_and(|picture| crate::part_picture::paint_of(ui.painter(), picture, room, pale)) {
            match self.code_point.and_then(char::from_u32).filter(|c| !c.is_control() && !c.is_whitespace()) {
                Some(character) => {
                    stand_in(ui, letter, letter.height() * 0.75, character, pale, self.font);
                }
                None => {
                    words_in(ui, letter, own(self.name), FontId::proportional(size::SMALL), pale, Align2::CENTER_CENTER);
                }
            }
        }
        if let Some(words) = &self.words {
            let line = Rect::from_min_size(below.min + vec2(3.0, 0.0), vec2(below.width() - 6.0, LINE));
            // Paler than under a glyph the font has.
            let color = if self.chosen { look.hold } else { look.quiet.gamma_multiply(0.6) };
            words_in(ui, line, words, FontId::proportional(size::SMALL), color, Align2::CENTER_CENTER);
        }
        response.on_hover_text(name_and_codes(self.name, self.code_point.into_iter()))
    }
}
