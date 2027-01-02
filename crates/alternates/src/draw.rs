//! Glyphs of the font as the window draws them.

use egui::{Color32, FontId, Rect, Ui};
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::{Cx, Look, own, size};

/// The font of the window and the master in view.
#[derive(Clone, Copy)]
pub struct Pen<'a> {
    pub cx: &'a Cx<'a>,
    pub doc: &'a DocState,
    pub master: &'a str,
}

impl<'a> Pen<'a> {
    pub fn of(cx: &'a Cx<'a>) -> Option<Pen<'a>> {
        Some(Pen { cx, doc: cx.doc()?, master: cx.master()? })
    }

    /// One glyph in the middle of `rect`, `em` points for the em. A glyph without a drawing shows its name.
    pub fn glyph(&self, ui: &Ui, rect: Rect, name: &str, em: f32, color: Color32) {
        if self.cx.letters.drawn_width(self.doc, name, self.master, em) > 0.0 {
            self.cx.letters.paint_middle(ui.painter(), self.doc, name, self.master, rect, em, color);
        } else {
            let font = FontId::proportional(size::SMALL);
            let quiet = Look::of(ui).quiet;
            glyphcraft_kit::controls::words_in(ui, rect, own(name), font, quiet, egui::Align2::CENTER_CENTER);
        }
    }

    pub fn advance(&self, name: &str, em: f32) -> f32 {
        let layer = self.doc.font.glyph(name).and_then(|glyph| glyph.layer(self.master));
        layer.map_or(em * 0.5, |layer| layer.width as f32 * em / f32::from(self.doc.font.units_per_em.max(1)))
    }

    /// Glyphs side by side from the left of `rect` on one line, each with its color. Gives the width.
    pub fn row(&self, ui: &Ui, rect: Rect, letters: &[(&str, Color32)], em: f32) -> f32 {
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let scale = em / f32::from(self.doc.font.units_per_em.max(1));
        let line = rect.center().y + em * 0.3;
        let mut x = rect.left();
        for (name, color) in letters {
            self.cx.letters.paint(&painter, self.doc, name, self.master, egui::pos2(x, line), scale, *color);
            x += self.advance(name, em);
        }
        x - rect.left()
    }

    /// The width of [`Pen::row`].
    pub fn width<'n>(&self, letters: impl Iterator<Item = &'n str>, em: f32) -> f32 {
        letters.map(|name| self.advance(name, em)).sum()
    }
}

/// How wide words of the window are on one line.
pub fn wide(ui: &Ui, words: &str) -> f32 {
    ui.painter().layout_no_wrap(words.to_owned(), FontId::proportional(size::WORDS), Color32::PLACEHOLDER).size().x
}

/// A thin line under `rect`.
pub fn under(ui: &Ui, rect: Rect) {
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Look::of(ui).rule());
}

/// A thin line at the left of `rect`.
pub fn before(ui: &Ui, rect: Rect) {
    ui.painter().vline(rect.left() + 0.5, rect.y_range(), Look::of(ui).rule());
}
