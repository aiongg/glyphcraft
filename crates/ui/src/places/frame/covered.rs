//! Commands while something lies over the place that has the keys, as the view of Batch Edit does over the canvas: the glyph
//! under it is out of sight, so no key, no menu row, no answer of Search and no dropped image changes the font or what is
//! selected there. A control somebody presses is in sight, and what it is about with it. What somebody asked for before it lay
//! there still arrives: files that were being chosen, a clipboard that was being read.

use craft::ui::runtime::commands::{CommandRef, FireSource};
use craft::ui::runtime::env::WordSet as _;
use glyphcraft_engine::find_command;

use super::{Places, lent};
use crate::app::GlyphCraftApp;
use crate::places::change::BatchWords;
use crate::places::{doors, make, used};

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
    // Add to Other Glyphs leaves the glyph alone; Replace and Make change it.
    CLIPBOARD.contains(&id)
        || [doors::REPLACE, make::MAKE].contains(&id)
        || used::is_for_canvas(id)
        || used::DELETES.contains(&id)
        || find_command(id).is_some_and(|spec| spec.journal)
}

/// Whether something lies over the place of a side.
fn covers(places: &mut Places, app: &mut GlyphCraftApp, second: bool) -> bool {
    places.with(app, second, |made, _| made.covers()).unwrap_or(false)
}

/// Whether something lies over the place that has the keys: the commands take their glyphs from it.
fn is_covered(places: &mut Places, app: &mut GlyphCraftApp) -> bool {
    let second = places.on_second && places.second.is_some();
    covers(places, app, second)
}

fn say_why(app: &mut GlyphCraftApp) {
    app.status = BatchWords::english().covered.as_str().to_string();
    app.status_failed = true;
}

/// Whether `command` must not run now. All but a key say why.
pub fn keeps_from(app: &mut GlyphCraftApp, command: &CommandRef, source: FireSource) -> bool {
    if matches!(source, FireSource::Pointer | FireSource::Access | FireSource::Automation) || !is_under(&command.id) {
        return false;
    }
    let covered = lent(app, is_covered);
    if covered && source != FireSource::Key {
        say_why(app);
    }
    covered
}

/// The same of an answer of Search, which has the places.
pub(super) fn keeps_answer(places: &mut Places, app: &mut GlyphCraftApp, command: &CommandRef) -> bool {
    let covered = is_under(&command.id) && is_covered(places, app);
    if covered {
        say_why(app);
    }
    covered
}

/// Whether files that were dropped on the canvas must not go into the font now, and says why. They go into the glyph the old
/// window shows, or into those with their names. It may show the covered glyph whichever side has the keys, so they wait
/// while something lies over either side.
pub fn keeps_files(app: &mut GlyphCraftApp) -> bool {
    let covered = lent(app, |places, app| covers(places, app, false) || covers(places, app, true));
    if covered {
        say_why(app);
    }
    covered
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_changes_or_selects_under_a_view_waits_and_the_rest_runs() {
        for id in [
            "edit.cut",
            "edit.copy",
            "edit.paste",
            "edit.deleteInAllMasters",
            "selection.selectNext",
            "glyph.newGlyph",
            "path.addExtremes",
            doors::REPLACE,
            make::MAKE,
        ] {
            assert!(is_under(id), "{id}");
        }
        for id in ["edit.undo", "edit.redo", "edit.selectAll", "file.save", "view.selectMaster", "window.togglePanel", "places.go", doors::ADD] {
            assert!(!is_under(id), "{id}");
        }
    }
}
