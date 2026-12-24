//! Weights: not built yet (`docs/ui-places.md`, "Building a place").

use craft::ui::runtime::env::Env;
use egui::Ui;

use super::PlaceDef;
use super::later::Later;

craft::ui::words! {
    /// The words of Weights.
    pub struct WeightsWords {
        /// The place's name in the bar.
        title: "glyphcraftWeights.title" = "Weights";
    }
}

pub const DEF: PlaceDef = PlaceDef { id: "weights", title, key: None, group: None, shows: |facts| facts.weights, make: || Box::new(Later { title }) };

fn title(ui: &Ui) -> String {
    Env::of(ui).words::<WeightsWords>().title.as_str().to_string()
}
