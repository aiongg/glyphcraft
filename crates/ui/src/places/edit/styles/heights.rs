//! The page Heights: the heights, the slant, the usual stems and the zones.

use egui::Ui;

use crate::places::PlaceCx;

/// What the page keeps.
#[derive(Default)]
pub struct Heights {
    /// The height whose field is to take the keyboard.
    asked: Option<String>,
}

impl Heights {
    /// The field of the height `name` takes the keyboard when the page shows next.
    pub fn ask(&mut self, name: &str) {
        self.asked = Some(name.to_string());
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let _ = (ui, cx, &self.asked);
    }

    pub fn settle(&mut self) {}
}
