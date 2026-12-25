//! The quiet page of a place that is not built yet.

use egui::{Align2, Response, Ui, vec2};

use super::kit::say;
use super::tokens::{Look, bold, font, size};
use super::{Parts, Place, PlaceCx};

craft::ui::words! {
    /// The words of a place that is not built yet.
    pub struct LaterWords {
        /// The page's title; `{place}` is the place's name.
        title: template "glyphcraftPlaces.laterTitle" = "{place} not available yet";
        /// Under the title.
        text: "glyphcraftPlaces.laterText" = "To use this, turn off “New window design” in Settings.";
    }
}

/// A page that says so.
pub struct Later {
    pub title: fn(&Ui) -> String,
}

impl Place for Later {
    fn parts(&self, _: &PlaceCx<'_>) -> Parts {
        Parts::NONE
    }

    fn middle(&mut self, ui: &mut Ui, _: &Response, _: &mut PlaceCx<'_>) {
        let words = craft::ui::runtime::env::Env::of(ui).words::<LaterWords>();
        let look = Look::of(ui);
        let at = ui.max_rect().center() - vec2(0.0, 40.0);
        let title = words.title.fill(&[("place", (self.title)(ui).as_str())]);
        let rect = say(ui, at, Align2::CENTER_CENTER, &title, bold(size::TITLE), look.text);
        say(ui, rect.center_bottom() + vec2(0.0, 14.0), Align2::CENTER_TOP, words.text.as_str(), font(size::TEXT), look.quiet);
    }
}
