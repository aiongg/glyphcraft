//! The texts of the tables the app has at run time: commands, tools, checks, settings, font fields, glyph data, help, and the
//! menus, panels, windows and dialogs of the feature list.
//!
//! Those of the engine come out of a file that `glyphcraft-cli i18n-tables FILE` writes, so that this package compiles without
//! the engine.

use std::collections::BTreeSet;
use std::path::Path;

use serde::Deserialize;

use super::{english, list};

/// A name of a table.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
pub struct Named {
    pub text: String,
    /// The table and the row: `command file.open`.
    pub place: String,
}

/// What the command line tool wrote about the engine.
#[derive(Default, Deserialize)]
pub struct Tables {
    pub names: Vec<Named>,
    /// The ids of all commands.
    pub commands: BTreeSet<String>,
}

impl Tables {
    pub fn read(file: &Path) -> Result<Tables, String> {
        let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))
    }

    /// Every name of the tables and of the feature list, without a final "…".
    pub fn all_names(&self) -> Vec<Named> {
        let mut out = BTreeSet::new();
        let mut add = |text: &str, place: String| {
            let text = text.trim().trim_end_matches('…');
            if text.chars().any(char::is_alphabetic) && !english::kept(text) {
                out.insert(Named { text: text.to_owned(), place });
            }
        };
        // The rows `Tongue` itself looks up.
        for template in [english::OF_COMMAND, english::QUOTED] {
            add(template, "every message".into());
        }
        names_of_the_window(&mut add);
        for Named { text, place } in &self.names {
            add(text, place.clone());
        }
        out.into_iter().collect()
    }
}

/// The names the feature list gives the parts of the window, without those for later.
fn names_of_the_window(add: &mut impl FnMut(&str, String)) {
    for entry in list::entries().iter().filter(|entry| !entry.later) {
        let place = format!("feature {}", entry.id);
        for row in entry.rows.iter().filter(|row| !row.later) {
            // `Open Recent: *file*` has names of files behind the colon.
            let label = row.label.as_deref().map(|label| label.split(": *").next().unwrap_or(label));
            for text in label.into_iter().chain(row.heading.as_deref()) {
                add(text, place.clone());
            }
        }
        for (button, _) in list::buttons(entry) {
            add(button, place.clone());
        }
    }
    for surface in list::surfaces().iter().filter(|surface| !surface.later) {
        add(surface.name, format!("feature {}", surface.id));
        // The pages of a window and the sections of a panel.
        for entry in surface.entries.iter().filter(|entry| !entry.later) {
            add(&entry.name, format!("feature {}", entry.id));
        }
    }
    for menu in list::menus() {
        add(menu.name, "menu".into());
    }
}
