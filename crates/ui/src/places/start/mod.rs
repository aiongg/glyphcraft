//! Start: not built yet (`docs/ui-places.md`, "Build a place").

use craft::ui::runtime::env::Env;
use egui::Ui;

use super::PlaceDef;
use super::later::Later;

craft::ui::words! {
    /// The words of Start.
    pub struct StartWords {
        /// The place's name in the bar.
        title: "glyphcraftStart.title" = "Start";
    }
}

pub const DEF: PlaceDef = PlaceDef { id: "start", title, key: None, group: None, shows: |_| true, make: || Box::new(Later { title }) };

fn title(ui: &Ui) -> String {
    Env::of(ui).words::<StartWords>().title.as_str().to_string()
}
