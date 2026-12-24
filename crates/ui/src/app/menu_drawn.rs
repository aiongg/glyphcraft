//! The menus as the window draws them, on Windows, Linux and in the browser: one bar for the window with panels and the
//! window with places.

use std::borrow::Cow;
use std::collections::HashSet;

use craft::menu::{Item, MenuBar, MenuBarOutput, MenuBarUi, Node};
use craft::ui::contract::Tracked;
use egui::Ui;

use super::GlyphCraftApp;
use super::plain_text;
use super::tongue::Tongue;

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
    let held = craft_ext::menu::held_alternate_labels(ui, app.catalog.drawn_menu(), |command| {
        app.catalog.alternate_label(&command.id).map(|label| app.tongue.command(&command.id, &label).into_owned())
    });
    // While a held modifier relabels rows the bar is a value of this pass alone; otherwise the catalog's own.
    let relabelled = match held {
        Cow::Owned(bar) => Some(Tracked::new(bar)),
        Cow::Borrowed(_) => None,
    };
    let bar = MenuBarUi::new(relabelled.as_ref().unwrap_or(app.catalog.drawn_menu()));
    match keys {
        BarKeys::All => bar,
        BarKeys::NoAlt => bar.alt_keys(false),
        BarKeys::None => bar.keyboard(false),
    }
    .show(ui)
}

/// How deep submenus are followed.
const MAX_DEPTH: usize = 8;

/// `menu` in the language of `t`, each name with its English beside it: craft takes the underlined letter and the Mac its
/// search from it. An item that has its English already, and a submenu in `folders`, has a name of its own.
pub(super) fn in_language(menu: &MenuBar, t: &Tongue, folders: &HashSet<&str>) -> MenuBar {
    let mut bar = menu.clone();
    for menu in &mut bar.menus {
        let shown = t.name(&menu.title).into_owned();
        menu.english = Some(std::mem::replace(&mut menu.title, shown));
        translate(&mut menu.children, t, folders, MAX_DEPTH);
    }
    bar
}

fn translate(nodes: &mut [Node], t: &Tongue, folders: &HashSet<&str>, depth: usize) {
    for node in nodes {
        match node {
            Node::Item(item) => translate_item(item, t),
            Node::Submenu { label, english, children, .. } => {
                if english.is_none() && !folders.contains(label.as_str()) {
                    let shown = t.name(label).into_owned();
                    *english = Some(std::mem::replace(label, shown));
                }
                if let Some(depth) = depth.checked_sub(1) {
                    translate(children, t, folders, depth);
                }
            }
            Node::Heading(text) => *text = t.name(text).into_owned(),
            _ => {}
        }
    }
}

fn translate_item(item: &mut Item, t: &Tongue) {
    if item.english.is_none() {
        let shown = t.command(&item.command.id, &item.label).into_owned();
        item.english = Some(std::mem::replace(&mut item.label, shown));
    }
    for why in [&mut item.tooltip, &mut item.disabled_reason].into_iter().flatten() {
        *why = plain_text::refusal(t, why, None);
    }
}
