//! The menu under the font's name: the open fonts and projects, to go from one to another. With one of them open there is
//! nothing to list, and the name is plain words. The menus of the app are in the menu bar ([`super::menu_bar`]).

use craft::menu::{Item, Node, context};
use craft::ui::contract::{Bind, ShowContainer as _, Trigger};
use craft::ui::menu::Menu;
use egui::{Response, Ui};

use crate::app::{GlyphCraftApp, document_menu};

/// The open fonts and projects, the active font with a check mark.
fn open_fonts(app: &GlyphCraftApp) -> Vec<Node> {
    let open = document_menu::open_documents(&app.session);
    open.into_iter().map(|font| Node::Item(Item::new(font.command, document_menu::drawn(&app.tongue, &font.label)).check(font.active))).collect()
}

/// Whether the font's name has a menu to open.
pub fn has_rows(app: &GlyphCraftApp) -> bool {
    app.session.documents().len() + app.session.projects().len() > 1
}

/// Shows the menu under `opener` while `open`, which a click on `opener` changes. A row that runs fires its command.
///
/// Search closes it too, so the open state is ours, and craft then leaves it to us: a menu with an `open` binding does
/// not act on its opener's click.
pub fn show(ui: &mut Ui, name: &str, opener: &Response, open: &mut bool, app: &GlyphCraftApp) {
    if opener.clicked() {
        *open = !*open;
    }
    if *open && !craft::ui::runtime::keys::escape_places(ui.ctx()).is_empty() {
        *open = false;
    }
    let _ = Menu::new(name.to_string()).open(Bind::bound(open)).opened_by(opener, Trigger::Click).show(ui, |ui, _| {
        context::rows(ui, &open_fonts(app));
    });
}
