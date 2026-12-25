//! The color layers of the glyph: what the bottom row of Layers adds. Their colors are in `edit/color`, their palettes in
//! the panel Palettes.

use craft::ui::runtime::env::Env;
use egui::Ui;

use super::{Layers, PaneWords};
use crate::places::PlaceCx;
use crate::places::edit::color::{ColorWords, New};
use crate::places::kit::panel::MenuRow;
use crate::places::tokens::Look;

impl Layers {
    /// The rows of "Add Color Layer".
    pub(super) fn color_rows(words: &PaneWords, off: bool) -> Vec<MenuRow> {
        [("color", &words.add_color), ("color.full", &words.add_full_color), ("color.svg", &words.add_svg), ("color.picture", &words.add_bitmap)]
            .into_iter()
            .map(|(id, words)| MenuRow::new(id, words.as_str()).off(off))
            .collect()
    }

    /// Whether `id` was one of [`Self::color_rows`], and adds its layer.
    pub(super) fn add_color(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>, id: &str) -> bool {
        let new = match id {
            "color" => New::Palette,
            "color.full" => New::Full,
            "color.svg" => New::Svg,
            "color.picture" => New::Picture,
            _ => return false,
        };
        let words = Env::of(ui).words::<ColorWords>();
        if let Some(here) = self.color.here(cx, &Look::of(ui)) {
            self.color.add(&here, new, &words, cx);
        }
        true
    }
}
