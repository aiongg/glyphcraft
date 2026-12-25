//! What a menu row says of its command: a row that asks before it runs, in a dialog or a file chooser, ends in an
//! ellipsis, and one that runs at once or shows a panel does not.
//!
//! The commands' own labels do not decide it: the engine does not know which of its commands the window has a dialog
//! for. [`label`] sets the ellipsis where the menu bar is made (`app::catalog`).

use std::borrow::Cow;

/// The commands of the window, and the engine's that the window answers itself, that open a dialog which is no
/// `DialogSpec`, or a panel in place of one.
const OWN_DIALOGS: &[&str] = &[
    "app.about",
    "app.settings",
    "dialog.actions",
    "dialog.auditKerningExceptions",
    "dialog.autoKern",
    "dialog.externalChanges",
    "dialog.kernToDistance",
    "dialog.matchKerning",
    "dialog.overlayFonts",
    "dialog.removeKerningPairs",
    "dialog.verticalKerning",
    "edit.find",
    "edit.selectSampleText",
    "file.listVersions",
    "file.newFromGlyphSets",
    "file.print",
    "glyph.addComponent",
    "glyph.addComponentAllMasters",
    "places.addToOthers",
    "places.replacePart",
    "settings.editShortcuts",
    "transform.show",
    "window.crossAxisMappings",
];

/// The commands whose row leads to a panel in the window with places ([`crate::places::commands::door`]), and runs at once in the
/// window with panels.
const ASKS_IN_PLACES: &[&str] = &["spacing.autoSpace"];

/// What Settings is called on Windows and Linux.
const PREFERENCES: &str = "Preferences…";

/// What File › Export… is called: the menu Export beside it holds what is not the font itself.
const EXPORT_FONT: &str = "Export Font…";

/// Rows whose dialog says something and asks nothing, by the custom of every platform.
const SHOWS_ONLY: &[&str] = &["app.about"];

/// Commands that ask in some states only, and mostly run at once: Save asks for a place the first time, Export All
/// when a font has no export folder, and Record Macro when it stops.
const ASKS_SOMETIMES: &[&str] = &["file.save", "file.exportAll", "script.recordMacro"];

/// Whether choosing the menu row of `id` asks something before it does its work. `dialogs`: the commands with a
/// `DialogSpec` (`dialogs::commands_with_dialogs`); `places`: in the window with places.
pub fn asks(id: &str, dialogs: &[&str], places: bool) -> bool {
    let picks_file = super::files::PICKED.iter().any(|(command, _)| *command == id);
    let own = OWN_DIALOGS.contains(&id) || (places && ASKS_IN_PLACES.contains(&id));
    (dialogs.contains(&id) || own || picks_file) && !SHOWS_ONLY.contains(&id) && !ASKS_SOMETIMES.contains(&id)
}

/// `text`, the label of the command `id`, as its menu row shows it, in the window with places or the one with panels.
pub fn label<'a>(id: &str, text: &'a str, dialogs: &[&str], places: bool) -> Cow<'a, str> {
    if id == "app.settings" && !cfg!(target_os = "macos") {
        return Cow::Borrowed(PREFERENCES);
    }
    if id == "file.export" {
        return Cow::Borrowed(EXPORT_FONT);
    }
    let plain = text.trim_end_matches('…');
    if !asks(id, dialogs, places) {
        Cow::Borrowed(plain)
    } else if plain.len() < text.len() {
        Cow::Borrowed(text)
    } else {
        Cow::Owned(format!("{plain}…"))
    }
}

#[cfg(test)]
mod tests {
    use craft::menu::Node;
    use glyphcraft_engine::menu_layout::{Entry, places};

    use super::{ASKS_IN_PLACES, ASKS_SOMETIMES, OWN_DIALOGS, SHOWS_ONLY, asks};
    use crate::app::catalog::Catalog;

    fn rows(nodes: &[Node], out: &mut Vec<(String, String)>) {
        for node in nodes {
            match node {
                Node::Item(item) => out.push((item.command.id.clone(), item.label.clone())),
                Node::Submenu { children, .. } => rows(children, out),
                _ => {}
            }
        }
    }

    /// Over the whole bar: the rows that end in an ellipsis are those whose command has a dialog or a file chooser.
    #[test]
    fn a_row_ends_in_an_ellipsis_when_its_command_asks() {
        let dialogs = crate::dialogs::commands_with_dialogs();
        let mut all = Vec::new();
        for menu in &Catalog::build().menu.menus {
            rows(&menu.children, &mut all);
        }
        assert!(all.iter().any(|(id, _)| id == "filter.offsetCurve"), "the filters' generated dialogs are among them");
        let wrong: Vec<_> = all.iter().filter(|(id, label)| label.ends_with('…') != asks(id, &dialogs, false)).collect();
        assert!(wrong.is_empty(), "{wrong:?}");
        let doubled: Vec<_> = all.iter().filter(|(_, label)| label.ends_with("……") || label.ends_with("...")).collect();
        assert!(doubled.is_empty(), "{doubled:?}");
    }

    /// Auto Space opens Batch Edit in the window with places, and spaces what is selected at once in the one with panels.
    #[test]
    fn a_row_that_leads_to_a_panel_of_the_places_ends_in_an_ellipsis_only_there() {
        let mut catalog = Catalog::build();
        for (places, shown) in [(false, "Auto Space"), (true, "Auto Space…"), (false, "Auto Space")] {
            catalog.set_places(places);
            let mut all = Vec::new();
            for menu in &catalog.menu.menus {
                rows(&menu.children, &mut all);
            }
            let label = all.iter().find(|(id, _)| id == "spacing.autoSpace").map(|(_, label)| label.as_str());
            assert_eq!(label, Some(shown), "places: {places}");
        }
    }

    /// The lists here name commands of the menu table, and none that has a `DialogSpec` is listed twice. A window command
    /// named `dialog.…` opens a dialog, so each in the table is listed, but for the group editor, which is a panel.
    #[test]
    fn the_lists_name_menu_commands() {
        let table: Vec<&str> = places().into_iter().filter_map(|(_, entry)| if let Entry::Row(id) = entry { Some(id) } else { None }).collect();
        let unknown: Vec<_> =
            OWN_DIALOGS.iter().chain(ASKS_IN_PLACES).chain(SHOWS_ONLY).chain(ASKS_SOMETIMES).filter(|id| !table.contains(id)).collect();
        assert!(unknown.is_empty(), "not in the menus: {unknown:?}");
        let dialogs = crate::dialogs::commands_with_dialogs();
        let twice: Vec<_> = OWN_DIALOGS.iter().filter(|id| dialogs.contains(id)).collect();
        assert!(twice.is_empty(), "found by their dialog already: {twice:?}");
        let missed: Vec<_> =
            table.iter().filter(|id| id.starts_with("dialog.") && **id != "dialog.kerningGroupsEditor" && !asks(id, &dialogs, false)).collect();
        assert!(missed.is_empty(), "{missed:?}");
    }
}
