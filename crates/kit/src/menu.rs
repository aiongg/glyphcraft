//! Menus of a part: the one at a right click and the one under an icon button. A menu is its rows, each a
//! [`menu_row`] that answers `true` when it is picked, with a [`menu_line`] between groups.

use craft::ui::contract::{Props as _, Show as _, ShowContainer as _, Trigger};
use craft::ui::display::Divider;
use craft::ui::menu::{Menu, MenuItem};
use egui::{Response, Ui};

use crate::controls::icon_control;

/// The menu at a right click on `on`. `salt` tells the menus of the rows of a list apart.
pub fn context_menu(ui: &mut Ui, on: &Response, name: &str, mut rows: impl FnMut(&mut Ui)) {
    let _ = Menu::context(name.to_owned(), on).id_salt(on.id).show(ui, |ui, _| rows(ui));
}

/// An icon button that opens a menu under it; `tip` names it.
pub fn menu_button(ui: &mut Ui, icon: &str, tip: &str, enabled: bool, mut rows: impl FnMut(&mut Ui)) {
    let button = icon_control(ui, icon, tip, enabled);
    let _ = Menu::new(tip.to_owned()).opened_by(&button, Trigger::Click).show(ui, |ui, _| rows(ui));
}

/// A row of a menu; `true` when it was picked.
pub fn menu_row(ui: &mut Ui, label: &str, enabled: bool) -> bool {
    MenuItem::new(label.to_owned()).enabled(enabled).show(ui).ran
}

pub fn menu_line(ui: &mut Ui) {
    Divider::horizontal().show(ui);
}
