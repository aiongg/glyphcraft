//! 12.2.1: the sets of keys a person can start from in Settings. Default is what the list gives each row; another set names only
//! the rows whose keys differ from it.

use serde_json::{Value, json};

/// The rows DesignCraft has as well, with its keys, and the rows that had those keys, with others.
const DESIGNCRAFT: &[(&str, &str)] = &[
    ("glyphcraft.settings", "Cmd+K"),
    ("edit.deselect-all", "Cmd+Shift+A"),
    ("path.align-selection", "Cmd+Alt+A"),
    ("glyph.duplicate", "Cmd+Alt+Shift+D"),
    // Place there.
    ("path.background-from-file", "Cmd+D"),
    ("path.transform-again", "Cmd+Alt+3"),
    ("view.zoom-to-selection", "Cmd+Alt+="),
    ("view.show-guides", "Cmd+;"),
];

/// The DesignCraft set, as `settings.importShortcuts` takes it in `shortcuts`.
pub fn designcraft() -> Value {
    DESIGNCRAFT.iter().map(|(command, shortcut)| json!({ "command": command, "shortcut": shortcut })).collect()
}
