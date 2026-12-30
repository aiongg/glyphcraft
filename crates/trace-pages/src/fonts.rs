//! The fonts a page is compared with to name its letters: the typefaces of the app, the open font, and the fonts on the
//! computer. What is taken of a font is chosen by [`compare_fonts`], for the command `file.tracePages` too.

use std::sync::Arc;

use egui::Ui;
use egui::epaint::text::FontData;
use glyphcraft_kit::Cx;
use glyphcraft_kit::engine::compare_fonts::{self, Letters};
use glyphcraft_scan::reading::Reading;
use glyphcraft_scan::scripts::Script;

/// What the window has at hand; the other letters are drawn beside it.
#[derive(Clone, Default)]
pub struct Fonts {
    faces: Vec<Arc<FontData>>,
    /// The letters of the open font.
    own: Option<Arc<Letters>>,
}

impl Fonts {
    pub fn gather(ui: &Ui, cx: &Cx<'_>, script: Script) -> Fonts {
        let faces = ui.ctx().fonts(|fonts| fonts.definitions().font_data.values().map(Arc::clone).collect());
        let own = cx.doc().zip(cx.master()).and_then(|(doc, master)| compare_fonts::of_font(&doc.font, master, script));
        Fonts { faces, own: own.map(Arc::new) }
    }

    /// Gives the reading the letters of every font that has the script. The fonts on the computer are read the first time.
    pub fn hand_to(&self, reading: &mut Reading, script: Script) {
        let faces: Vec<Letters> =
            self.faces.iter().filter_map(|face| compare_fonts::of_file(face.font.as_ref().as_ref(), face.index, script)).collect();
        let others = compare_fonts::on_computer(script, reading.kind(), &|| false);
        compare_fonts::hand_to(reading, self.own.as_deref().into_iter().chain(&faces).chain(others.iter()));
    }
}
