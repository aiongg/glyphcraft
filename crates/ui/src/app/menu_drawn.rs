//! The menus as the window draws them, on Windows, Linux and in the browser: one bar for the window with panels and the
//! window with places.

use std::borrow::Cow;

use craft::menu::{MenuBarOutput, MenuBarUi};
use craft::ui::contract::Tracked;
use egui::Ui;

use super::GlyphCraftApp;

/// The keys that reach the drawn bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarKeys {
    /// F10, Alt alone, and Alt with a letter.
    All,
    /// F10. For a window in which Alt is held over the canvas: let go, it leaves the keyboard where it is.
    NoAlt,
    None,
}

/// The bar over the tree of the catalog, its rows named as the held modifiers make them.
pub fn show(ui: &mut Ui, app: &GlyphCraftApp, keys: BarKeys) -> MenuBarOutput {
    let held = craft_ext::menu::held_alternate_labels(ui, &app.catalog.menu, |command| app.catalog.alternate_label(&command.id));
    // While a held modifier relabels rows the bar is a value of this pass alone; otherwise the catalog's own.
    let relabelled = match held {
        Cow::Owned(bar) => Some(Tracked::new(bar)),
        Cow::Borrowed(_) => None,
    };
    let bar = MenuBarUi::new(relabelled.as_ref().unwrap_or(&app.catalog.menu));
    match keys {
        BarKeys::All => bar,
        BarKeys::NoAlt => bar.alt_keys(false),
        BarKeys::None => bar.keyboard(false),
    }
    .show(ui)
}
