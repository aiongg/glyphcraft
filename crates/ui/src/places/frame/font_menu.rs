//! The menu under the font's name.
//!
//! On Windows, Linux and in the browser it holds every menu of the app, each as a submenu, in the order and groups of
//! the menu bar (`app::catalog`): click the name or press F10, walk it with the arrows, Return and the letters.
//!
//! On the Mac those menus are at the top of the screen (`app::native_menu`), so the name lists what one reaches for
//! from a font's name: the open fonts, and the File menu.

use craft::menu::{Item, MenuBar, Node, context};
use craft::ui::contract::{Bind, ShowContainer as _, Trigger};
use craft::ui::menu::Menu;
use egui::{Response, Ui};

use crate::app::{GlyphCraftApp, document_menu, menu_alternates};

/// Every menu of `bar` as one, a submenu each.
fn all_menus(bar: &MenuBar) -> Vec<Node> {
    bar.menus.iter().map(|menu| Node::submenu(menu.title.clone(), menu.children.clone())).collect()
}

/// The open fonts, then the rows of the File menu.
fn file_menu(app: &GlyphCraftApp) -> Vec<Node> {
    let open = document_menu::open_documents(&app.session);
    let fonts = open.into_iter().map(|font| Node::Item(Item::new(font.command, font.label).check(font.active)));
    let mut nodes: Vec<Node> = fonts.take(document_menu::MAX_LISTED).collect();
    if !nodes.is_empty() {
        nodes.push(Node::Separator);
    }
    nodes.extend(app.catalog.menu.menus.iter().find(|menu| menu.title == "File").into_iter().flat_map(|menu| menu.children.iter().cloned()));
    nodes
}

/// Shows the menu under `opener` while `open`, which a click on `opener` changes. A row that runs fires its command.
///
/// F10 opens it too, so the open state is ours, and craft then leaves it to us: a menu with an `open` binding does not
/// act on its opener's click.
pub fn show(ui: &mut Ui, name: &str, opener: &Response, open: &mut bool, app: &GlyphCraftApp) {
    if opener.clicked() {
        *open = !*open;
    }
    let _ = Menu::new(name.to_string()).open(Bind::bound(open)).opened_by(opener, Trigger::Click).show(ui, |ui, _| {
        let nodes = if app.native_menu.is_some() {
            file_menu(app)
        } else {
            let label = |command: &craft::menu::CommandRef| menu_alternates::alternate_label(&command.id).map(str::to_string);
            all_menus(&craft_ext::menu::held_alternate_labels(ui, &app.catalog.menu, label))
        };
        context::rows(ui, &nodes);
    });
}
