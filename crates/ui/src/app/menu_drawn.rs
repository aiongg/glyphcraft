//! The menus as the window draws them, on Windows, Linux and in the browser: one bar for the window with panels and the
//! window with places.

use std::borrow::Cow;

use craft::menu::{MenuBarOutput, MenuBarUi};
use craft::ui::contract::Tracked;
use egui::Ui;

use super::GlyphCraftApp;

/// The bar over the tree of the catalog, its rows named as the held modifiers make them. Without `keys` it takes neither
/// F10 nor Alt.
pub fn show(ui: &mut Ui, app: &GlyphCraftApp, keys: bool) -> MenuBarOutput {
    let held = craft_ext::menu::held_alternate_labels(ui, &app.catalog.menu, |command| app.catalog.alternate_label(&command.id));
    // While a held modifier relabels rows the bar is a value of this pass alone; otherwise the catalog's own.
    let relabelled = match held {
        Cow::Owned(bar) => Some(Tracked::new(bar)),
        Cow::Borrowed(_) => None,
    };
    let mut bar = MenuBarUi::new(relabelled.as_ref().unwrap_or(&app.catalog.menu));
    if !keys {
        bar = bar.keyboard(false);
    }
    bar.show(ui)
}
