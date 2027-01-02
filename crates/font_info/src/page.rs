//! What the pages are made of: the column of names, a heading with what stands at its end, and letters of the font.

use egui::text::{CCursor, CCursorRange};
use egui::text_edit::TextEditState;
use egui::{Align, Rect, Ui, pos2, vec2};
use glyphcraft_kit::controls::{Face, font_as, words, words_as_in};
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::engine::model::{Font, Master, axes};
use glyphcraft_kit::{Cx, Label, Look, gap, size, way};

/// The column of the names of the fields.
pub const NAME: f32 = 112.0;
/// The room around a page.
pub const AROUND: f32 = 20.0;

/// A row `height` high with `name` in the column of names, beside the first line.
pub fn field_row<'l, R>(ui: &mut Ui, name: impl Into<Label<'l>>, height: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let name = name.into();
    let width = ui.available_width();
    let align = if height > size::control() { Align::Min } else { Align::Center };
    ui.allocate_ui_with_layout(vec2(width, height), way::from_start(align), |ui| {
        ui.set_min_height(height);
        ui.spacing_mut().item_spacing.x = gap::s();
        let (place, response) = ui.allocate_exact_size(vec2(NAME - gap::s(), size::control()), egui::Sense::hover());
        words(ui, place, &name, Look::of(ui).text);
        if ui.painter().layout_no_wrap(name.shown().to_owned(), egui::FontId::proportional(size::WORDS), Look::of(ui).text).size().x > place.width() {
            response.on_hover_text(name.shown());
        }
        add(ui)
    })
    .inner
}

/// The name of a page's content, with `add` at the end.
pub fn heading<'l>(ui: &mut Ui, title: impl Into<Label<'l>>, add: impl FnOnce(&mut Ui)) {
    let title = title.into();
    ui.allocate_ui_with_layout(vec2(ui.available_width(), size::control()), way::from_end(Align::Center), |ui| {
        add(ui);
        ui.with_layout(way::from_start(Align::Center), |ui| {
            let ink = Look::of(ui).text;
            let font = font_as(ui, Face::Bold, size::TITLE);
            let wide = ui.painter().layout_no_wrap(title.shown().to_owned(), font, ink).size().x.ceil();
            let (place, _) = ui.allocate_exact_size(vec2(wide, size::control()), egui::Sense::hover());
            words_as_in(ui, place, &title, Face::Bold, size::TITLE, ink, egui::Align2::LEFT_CENTER);
        });
    });
    ui.add_space(gap::s());
}

/// Whether the pointer is over `place`, or the keys are in a widget in it: what only then is shown.
pub fn in_hand(ui: &Ui, place: Rect) -> bool {
    let focused = ui.memory(|memory| memory.focused()).and_then(|id| ui.ctx().read_response(id));
    ui.rect_contains_pointer(place) || focused.is_some_and(|widget| place.contains(widget.rect.center()))
}

/// Where the next row of `height` will stand.
pub fn next_row(ui: &Ui, height: f32) -> Rect {
    let from = ui.cursor().min;
    Rect::from_min_max(from, pos2(from.x + ui.available_width(), from.y + height))
}

/// The letter `wanted`, or the first letter the font has a drawing of in this master.
pub fn letter_for<'a>(cx: &Cx<'_>, doc: &'a DocState, master: &str, wanted: &'a str) -> Option<&'a str> {
    let drawn = |name: &str| cx.letters.outline(doc, name, master).is_some_and(|path| !path.elements().is_empty());
    if drawn(wanted) {
        return Some(wanted);
    }
    let letters = doc.font.glyphs.iter().filter(|glyph| glyph.unicodes.iter().any(|&code| char::from_u32(code).is_some_and(char::is_alphabetic)));
    letters.map(|glyph| glyph.name.as_str()).find(|name| drawn(name))
}

/// A word set in a master with the font's own letters; a letter the font lacks is left out.
pub struct Word {
    /// Each glyph with where it starts, in font units.
    glyphs: Vec<(String, f64)>,
    pub width: f64,
}

impl Word {
    pub fn set(font: &Font, master: &str, text: &str) -> Word {
        let (mut glyphs, mut width) = (Vec::new(), 0.0);
        for letter in text.chars().take(120) {
            let Some(glyph) = font.encoded_glyph(u32::from(letter)) else { continue };
            let Some(layer) = glyph.layer(master) else { continue };
            glyphs.push((glyph.name.clone(), width));
            width += layer.width;
        }
        Word { glyphs, width }
    }

    /// Whether the font draws every letter of `text`; where it doesn't, the name is written in the app's own font.
    pub fn complete(cx: &Cx<'_>, doc: &DocState, master: &str, text: &str) -> bool {
        text.chars().filter(|letter| !letter.is_whitespace()).all(|letter| {
            let glyph = doc.font.encoded_glyph(u32::from(letter));
            glyph.and_then(|glyph| cx.letters.outline(doc, &glyph.name, master)).is_some_and(|path| !path.elements().is_empty())
        })
    }

    /// Fills the word from `at` on its baseline, `scale` points for a font unit.
    pub fn paint(&self, painter: &egui::Painter, cx: &Cx<'_>, doc: &DocState, master: &str, at: egui::Pos2, scale: f32, ink: egui::Color32) {
        for (name, x) in &self.glyphs {
            cx.letters.paint(painter, doc, name, master, at + vec2(*x as f32 * scale, 0.0), scale, ink);
        }
    }
}

/// A large name that a click makes a field.
#[derive(Default)]
pub struct Naming {
    /// The field is open, and for how many frames it has had the keys.
    open: Option<u8>,
    /// For how many frames it has been without them again.
    left: u8,
}

/// For how many frames the whole name is chosen once the field has the keys: the field settles its own cursor first.
const SETTLES: u8 = 3;

impl Naming {
    pub fn open(&mut self) {
        *self = Naming { open: Some(0), left: 0 };
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// After the field in `place` was drawn with `text`. The whole text is chosen as the field opens, so that typing
    /// replaces it; the field closes once the keys have left it.
    pub fn after(&mut self, ui: &Ui, place: Rect, text: &str) {
        let Some(had) = self.open else { return };
        let focused = ui.memory(|memory| memory.focused());
        let inside = focused.filter(|&id| ui.ctx().read_response(id).is_some_and(|field| place.contains(field.rect.center())));
        if let Some(field) = inside {
            self.left = 0;
            if had < SETTLES {
                let mut state = TextEditState::load(ui.ctx(), field).unwrap_or_default();
                state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(text.chars().count()))));
                state.store(ui.ctx(), field);
                self.open = Some(had.saturating_add(1));
                ui.ctx().request_repaint();
            }
        } else if had > 0 {
            // A frame later, so that the field has given what was typed.
            self.left = self.left.saturating_add(1);
            ui.ctx().request_repaint();
            if self.left > 1 {
                self.open = None;
            }
        }
    }
}

/// The master that stands for the font as a whole.
pub fn main_master(font: &Font) -> Option<&Master> {
    axes::origin(font)
}
