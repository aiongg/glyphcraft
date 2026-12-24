//! Features: not built yet (`docs/ui-places.md`, "Building a place").

use craft::ui::runtime::env::Env;
use egui::Ui;

use super::PlaceDef;
use super::later::Later;

craft::ui::words! {
    /// The words of Features.
    pub struct FeaturesWords {
        /// The place's name in the bar.
        title: "glyphcraftFeatures.title" = "Features";
    }
}

pub const DEF: PlaceDef = PlaceDef { id: "features", title, key: None, group: None, shows: |_| true, make: || Box::new(Later { title }) };

fn title(ui: &Ui) -> String {
    Env::of(ui).words::<FeaturesWords>().title.as_str().to_string()
}
