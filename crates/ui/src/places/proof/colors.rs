//! The letters of the page in their colors, as Edit paints them. The palette is the one for the paper they stand on: on
//! dark paper the first for dark backgrounds, else the first.

use std::rc::Rc;
use std::sync::Arc;

use egui::{Color32, Painter};
use glyphcraft_engine::color::layers::{GlyphColor, glyph_color};
use glyphcraft_geom::Affine;
use glyphcraft_model::Font;
use glyphcraft_textlayout::preview::Source;

use super::set::{Letter, SetLine};
use crate::canvas::color::{ColorArt, paint, swatch};
use crate::places::PlaceCx;
use crate::places::edit::color::paint::{Art, Setting, dark_palette};
use crate::places::shared::weights::Weight;

/// What was read of a font.
struct Read {
    font: Arc<Font>,
    /// Some letter has colors.
    some: bool,
    /// The first palette for dark backgrounds.
    dark: Option<usize>,
}

#[derive(Default)]
pub struct Colors {
    art: Art,
    read: Option<Read>,
    /// The page is set in black.
    pub black: bool,
}

impl Colors {
    /// Whether the font has letters with colors.
    pub fn some(&mut self, font: &Arc<Font>) -> bool {
        if !self.read.as_ref().is_some_and(|read| Arc::ptr_eq(&read.font, font)) {
            let some = font.glyphs.iter().any(|glyph| glyph_color(glyph) != GlyphColor::None);
            self.read = Some(Read { font: Arc::clone(font), some, dark: dark_palette(font, None) });
        }
        self.read.as_ref().is_some_and(|read| read.some)
    }

    /// Before letters are asked for in a pass: they stand on `dark` paper or not, and `ink` is the text color.
    pub fn begin(&mut self, ink: Color32, dark: bool, cx: &PlaceCx<'_>) {
        let font = Arc::clone(&cx.view.doc.font);
        if self.black || !self.some(&font) {
            return;
        }
        let palette = self.read.as_ref().and_then(|read| read.dark).filter(|_| dark).unwrap_or(0);
        self.art.begin(cx.view.doc.id, &font, cx.view.doc.files, Setting { palette, ink, dark });
    }

    /// Finds the colors of the letters of `lines` at a weight.
    pub fn find(&mut self, lines: &[SetLine], weight: &Weight, cx: &mut PlaceCx<'_>) {
        let doc = Rc::clone(&cx.view.doc);
        if lines.is_empty() || self.black || !self.some(&doc.font) {
            return;
        }
        let name = |letter: &Letter| match &letter.source {
            Source::Glyph(name) => Some(Arc::clone(name)),
            Source::Fallback(_) => None,
        };
        let names: Vec<Arc<str>> = lines.iter().flat_map(|line| line.letters.iter().filter_map(name)).collect();
        let assets: Arc<dyn glyphcraft_engine::color::AssetStore> = cx.old_window().session.files_seen();
        match &weight.drawn {
            Some(master) => names.iter().for_each(|name| self.art.letter(name, master, assets.as_ref())),
            None => self.art.between(&names, &weight.location, &mut cx.old_window().session, assets.as_ref()),
        }
    }

    /// The colors of a letter that [`Colors::find`] found; `None` for one that is black.
    pub fn of(&self, letter: &Letter, weight: &Weight) -> Option<&ColorArt> {
        if self.black {
            return None;
        }
        let Source::Glyph(name) = &letter.source else { return None };
        self.art.at(weight)?.art(name)
    }
}

/// Paints a letter in its colors with its origin at `(x, y)`, `scale` points per font unit.
pub fn draw(painter: &Painter, art: &ColorArt, (x, y): (f32, f32), scale: f32, ink: Color32) {
    let scale = f64::from(scale);
    paint::draw(painter, art, Affine::new([scale, 0.0, 0.0, -scale, f64::from(x), f64::from(y)]), swatch::text(ink));
}
