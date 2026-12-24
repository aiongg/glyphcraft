//! Marks: not built yet (`docs/ui-places.md`, "Building a place").

use craft::ui::runtime::env::Env;
use egui::Ui;

use super::PlaceDef;
use super::later::Later;

craft::ui::words! {
    /// The words of Marks.
    pub struct MarksWords {
        /// The place's name in the bar.
        title: "glyphcraftMarks.title" = "Marks";
    }
}

pub const DEF: PlaceDef = PlaceDef { id: "marks", title, key: None, group: None, shows: |facts| facts.marks, make: || Box::new(Later { title }) };

fn title(ui: &Ui) -> String {
    Env::of(ui).words::<MarksWords>().title.as_str().to_string()
}
