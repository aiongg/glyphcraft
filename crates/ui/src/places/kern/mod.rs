//! Kern: not built yet (`docs/ui-places.md`, "Building a place").

use craft::ui::runtime::env::Env;
use egui::Ui;

use super::PlaceDef;
use super::later::Later;

craft::ui::words! {
    /// The words of Kern.
    pub struct KernWords {
        /// The place's name in the bar.
        title: "glyphcraftKern.title" = "Kern";
    }
}

pub const DEF: PlaceDef =
    PlaceDef { id: "kern", title, key: Some(egui::Key::K), group: Some("letters"), shows: |facts| facts.letters, make: || Box::new(Later { title }) };

fn title(ui: &Ui) -> String {
    Env::of(ui).words::<KernWords>().title.as_str().to_string()
}
