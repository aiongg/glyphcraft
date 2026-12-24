//! The menu under the font's name.
//!
//! On Windows, Linux and in the browser it holds every menu of the app, each as a submenu, in the order and groups of
//! the menu bar (`app::catalog`): click the name or press F10, walk it with the arrows, Return and the letters.
//!
//! On the Mac those menus are at the top of the screen (`app::native_menu`), so the name lists the open fonts and
//! projects, to go from one to another. With one of them open there is nothing to list, and the name is plain words.

use craft::menu::{Item, MenuBar, Node, context};
use craft::ui::contract::{Bind, ShowContainer as _, Trigger};
use craft::ui::menu::Menu;
use egui::{Response, Ui};

use crate::app::{GlyphCraftApp, document_menu, menu_alternates};

/// Every menu of `bar` as one, a submenu each.
fn all_menus(bar: &MenuBar) -> Vec<Node> {
    bar.menus.iter().map(|menu| Node::submenu(menu.title.clone(), menu.children.clone())).collect()
}

/// The open fonts and projects, the active font with a check mark.
fn open_fonts(app: &GlyphCraftApp) -> Vec<Node> {
    let open = document_menu::open_documents(&app.session);
    open.into_iter().map(|font| Node::Item(Item::new(font.command, font.label).check(font.active))).collect()
}

/// Whether the font's name has a menu to open.
pub fn has_rows(app: &GlyphCraftApp) -> bool {
    app.native_menu.is_none() || app.session.documents().len() + app.session.projects().len() > 1
}

/// Shows the menu under `opener` while `open`, which a click on `opener` changes. A row that runs fires its command.
///
/// F10 opens it too, so the open state is ours, and craft then leaves it to us: a menu with an `open` binding does not
/// act on its opener's click.
pub fn show(ui: &mut Ui, name: &str, opener: &Response, open: &mut bool, app: &GlyphCraftApp) {
    if opener.clicked() {
        *open = !*open;
    }
    // Escape leaves the menu from any depth, not one submenu after the other.
    if *open && !craft::ui::runtime::keys::escape_places(ui.ctx()).is_empty() {
        *open = false;
    }
    let _ = Menu::new(name.to_string()).open(Bind::bound(open)).opened_by(opener, Trigger::Click).show(ui, |ui, _| {
        let nodes = if app.native_menu.is_some() {
            open_fonts(app)
        } else {
            let label = |command: &craft::menu::CommandRef| menu_alternates::alternate_label(&command.id).map(str::to_string);
            all_menus(&craft_ext::menu::held_alternate_labels(ui, &app.catalog.menu, label))
        };
        context::rows(ui, &nodes);
    });
}
