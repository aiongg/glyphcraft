//! 23.5.1 New from Languages: a new font with the letters of languages, countries, scripts and character sets.

use glyphcraft_kit::cx::plain;
use glyphcraft_kit::{Cx, Part, Room, Ui, json};

use crate::glyphs::sets::Sets;

pub struct Languages {
    sets: Sets,
}

impl Default for Languages {
    fn default() -> Languages {
        Languages { sets: Sets::of_new_font() }
    }
}

impl Part for Languages {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        self.sets.show(ui, cx);
    }

    fn room(&self) -> Room {
        Sets::room()
    }

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        button != "Create" || !self.sets.ticked().is_empty()
    }

    fn escape(&mut self) -> bool {
        self.sets.escape()
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button == "Create" {
            let params = json!({ "entries": self.sets.ticked() });
            cx.work(move |session, _, _| session.execute("file.newFromGlyphSets", &params).err().map(|e| plain(&e)));
        }
        true
    }
}
