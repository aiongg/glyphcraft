//! Proof: not built yet (`docs/ui-places.md`, "Building a place").

use craft::ui::runtime::env::Env;
use egui::Ui;

use super::PlaceDef;
use super::later::Later;

craft::ui::words! {
    /// The words of Proof.
    pub struct ProofWords {
        /// The place's name in the bar.
        title: "glyphcraftProof.title" = "Proof";
    }
}

pub const DEF: PlaceDef = PlaceDef { id: "proof", title, key: None, group: None, shows: |_| true, make: || Box::new(Later { title }) };

fn title(ui: &Ui) -> String {
    Env::of(ui).words::<ProofWords>().title.as_str().to_string()
}
