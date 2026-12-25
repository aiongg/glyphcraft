//! Commands while something lies over the place that has the keys, as the view of Batch Edit does over the canvas: the glyph
//! under it is out of sight, so no key and no menu row changes the font or what is selected there.

use craft::ui::runtime::commands::{CommandRef, FireSource};
use craft::ui::runtime::env::WordSet as _;
use glyphcraft_engine::find_command;

use super::lent;
use crate::app::GlyphCraftApp;
use crate::places::change::BatchWords;
use crate::places::used;

/// The commands of the engine that keep a journal and still leave the glyphs alone begin with one of these.
const BESIDE: [&str; 8] = ["file.", "settings.", "view.", "window.", "app.", "preview.", "textPreview.", "fontView."];
/// These go to what lies over the place, or take back a step of the font.
const TAKEN: [&str; 3] = ["edit.undo", "edit.redo", "edit.selectAll"];
/// These read the glyph, or take from it by way of the clipboard, whatever the engine says of them.
const CLIPBOARD: [&str; 4] = ["edit.copy", "edit.cut", "edit.paste", "edit.delete"];

/// Whether the command `id` is about the glyphs under what lies over a place.
fn is_under(id: &str) -> bool {
    if TAKEN.contains(&id) || BESIDE.iter().any(|begin| id.starts_with(begin)) {
        return false;
    }
    CLIPBOARD.contains(&id) || used::is_for_canvas(id) || used::DELETES.contains(&id) || find_command(id).is_some_and(|spec| spec.journal)
}

/// Whether `command`, given by a key or in a menu, must not run now. A menu row says why.
pub fn keeps_from(app: &mut GlyphCraftApp, command: &CommandRef, source: FireSource) -> bool {
    if !matches!(source, FireSource::Key | FireSource::Menu) || !is_under(&command.id) {
        return false;
    }
    let covered = lent(app, |places, app| {
        let second = places.on_second && places.second.is_some();
        places.with(app, second, |made, _| made.covers()).unwrap_or(false)
    });
    if covered && source == FireSource::Menu {
        app.status = BatchWords::english().covered.as_str().to_string();
        app.status_failed = true;
    }
    covered
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_changes_or_selects_under_a_view_waits_and_the_rest_runs() {
        for id in ["edit.cut", "edit.copy", "edit.paste", "edit.deleteInAllMasters", "selection.selectNext", "glyph.newGlyph", "path.addExtremes"] {
            assert!(is_under(id), "{id}");
        }
        for id in ["edit.undo", "edit.redo", "edit.selectAll", "file.save", "view.selectMaster", "window.togglePanel", "places.go"] {
            assert!(!is_under(id), "{id}");
        }
    }
}
