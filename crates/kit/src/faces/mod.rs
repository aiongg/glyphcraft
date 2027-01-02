//! The fonts that show every script: files beside the program, each read when a character first needs it.
//!
//! The window's own font has Latin, Greek and Cyrillic. For any other character `characters.tsv` in the folder of the fonts
//! names the file ([`table`]). [`shelf`] gives it to egui, for every text of the window, and reads it on a thread of its own:
//! until it is there the character is blank ([`blank`]). What no file of the folder has is looked for among the installed
//! fonts, and what they lack too has no font: its code stands there then.
//!
//! [`stand_in`] draws a character for a glyph without a drawing. It uses the file alone, as a font family of its own, so that
//! Han characters take the forms of the language of the font that is open ([`han`]) and marks stand without a letter.
//! `cargo fonts` fetches the files. They are only drawn with: nothing of them gets into a font that is exported.

mod blank;
mod han;
pub mod home;
mod shelf;
mod table;

use std::sync::Arc;

use egui::{Align2, Color32, FontFamily, FontId, Rect, Shape, Ui};
use glyphcraft_engine::model::Font;

pub use shelf::{begin, provider};

use crate::size;

/// Before a mark: without a letter it would be drawn with a dotted circle.
const ALONE: char = '\u{00A0}';

/// What a character is drawn with.
#[derive(Clone, Debug, PartialEq)]
pub enum Face {
    /// The font of the window, or an installed one.
    Own,
    /// A file of the folder, as a family of its own. `true` when the file has a no-break space.
    File(FontFamily, bool),
    /// Its file is being read.
    Waiting,
    /// No font has it.
    Nowhere,
}

impl Face {
    /// What `character` is drawn with where it stands for a glyph of `font`.
    pub fn of(ui: &Ui, character: char, font: Option<&Font>) -> Face {
        let own = || FontId::proportional(size::WORDS);
        match shelf::face(character, font) {
            Face::Nowhere if ui.fonts_mut(|fonts| fonts.has_glyph(&own(), character)) => Face::Own,
            face => face,
        }
    }

    pub fn font(&self, points: f32) -> FontId {
        match self {
            Face::File(family, _) => FontId::new(points, family.clone()),
            _ => FontId::proportional(points),
        }
    }

    /// `character` as it is to be set: a mark after a no-break space.
    pub fn text(&self, character: char) -> String {
        let spaced = !matches!(self, Face::File(_, false)) && unicode_normalization::char::is_combining_mark(character);
        if spaced { format!("{ALONE}{character}") } else { character.to_string() }
    }
}

/// Whether the Han characters of `text` have other forms in the language of `font` than in the window's texts.
pub fn differs(text: &str, font: Option<&Font>) -> bool {
    shelf::differs(text, font)
}

/// `character`, for a glyph of `font` without a drawing, `points` high and in the middle of `room`: in the window's font, else in
/// the font for its script. One that no font has is told by its code.
pub fn stand_in(ui: &Ui, room: Rect, points: f32, character: char, color: Color32, font: Option<&Font>) {
    let face = Face::of(ui, character, font);
    match face {
        Face::Waiting => {}
        Face::Nowhere => code(ui, room, character, color),
        Face::Own if !unicode_normalization::char::is_combining_mark(character) => {
            ui.painter().text(room.center(), Align2::CENTER_CENTER, character, face.font(points), color);
        }
        // The rows of the fonts have different heights: the ink itself stands in the middle.
        Face::Own | Face::File(..) => {
            let galley = ui.painter().layout_no_wrap(face.text(character), face.font(points), color);
            let mut letter = Shape::Text(egui::epaint::TextShape::new(egui::Pos2::ZERO, Arc::clone(&galley), color));
            let ink = letter.visual_bounding_rect();
            if !ink.is_finite() || !ink.is_positive() {
                return;
            }
            let by = (room.width() / ink.width()).min(room.height() / ink.height()).min(1.0);
            letter.transform(egui::emath::TSTransform::new(room.center().to_vec2() - ink.center().to_vec2() * by, by));
            ui.painter().add(letter);
        }
    }
}

/// The code of `character` in the middle of `room`, as far as there is room for it.
pub fn code(ui: &Ui, room: Rect, character: char, color: Color32) {
    let words = format!("{:04X}", u32::from(character));
    crate::controls::words_in(ui, room, crate::own(words), FontId::proportional(size::SMALL), color, Align2::CENTER_CENTER);
}
