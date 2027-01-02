//! 23.2.3 Add Glyph Sets: languages, countries, scripts and character sets for the sidebar of the Glyphs view, and with them the
//! glyphs the font lacks.

use glyphcraft_kit::controls::check;
use glyphcraft_kit::cx::plain;
use glyphcraft_kit::{Cx, Label, Part, Room, Ui, gap, json};
use glyphcraft_widgets::asked::settings_changed;
use glyphcraft_widgets::blocks::GlyphState;

use super::names;
use super::sets::Sets;

#[derive(Default)]
pub struct GlyphSets {
    sets: Sets,
    missing: bool,
}

impl Part for GlyphSets {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        self.sets.show(ui, cx);
    }

    fn options(&mut self, ui: &mut Ui, _: &Cx<'_>) {
        if let Some(on) = check(ui, "Add missing glyphs", self.missing) {
            self.missing = on;
        }
        let lacks = self.sets.lacks();
        for (state, glyphs) in [(GlyphState::FromComponents, lacks.composed), (GlyphState::Empty, lacks.empty)] {
            ui.add_space(gap::xs());
            state.count(ui, glyphs);
        }
    }

    fn room(&self) -> Room {
        Sets::room()
    }

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        button != "Add" || !self.sets.ticked().is_empty()
    }

    fn label(&self, button: &str, _: &Cx<'_>) -> Option<Label<'static>> {
        let count = self.sets.ticked().len();
        (button == "Add" && count > 1).then(|| glyphcraft_kit::count!(count, "Add {n} Set", "Add {n} Sets"))
    }

    fn escape(&mut self) -> bool {
        self.sets.escape()
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button == "Add" {
            let params = json!({ "entries": self.sets.ticked(), "missing": self.missing });
            cx.work(move |session, _, stand| {
                let answer = match session.execute("fontView.addGlyphSets", &params) {
                    Ok(answer) => answer,
                    Err(e) => return Some(plain(&e)),
                };
                settings_changed();
                let added = names(&answer, "added");
                if !added.is_empty() {
                    stand.picked = added.into_iter().collect();
                }
                None
            });
        }
        true
    }
}
