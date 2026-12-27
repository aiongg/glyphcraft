//! Menus of a part: the one at a right click and the one under an icon button. A menu is its rows, each a
//! [`menu_row`] that answers `true` when it is picked, with a [`menu_line`] between groups.

use craft::theme::Srgba;
use craft::ui::buttons::IconButton;
use craft::ui::contract::{Props as _, Show as _, ShowContainer as _, Trigger};
use craft::ui::display::Divider;
use craft::ui::menu::{Menu, MenuItem};
use egui::{Color32, Response, Ui};

use crate::icons;

/// The menu at a right click on `on`. `salt` tells the menus of the rows of a list apart.
pub fn context_menu(ui: &mut Ui, on: &Response, name: &str, mut rows: impl FnMut(&mut Ui)) {
    let _ = Menu::context(name.to_owned(), on).id_salt(on.id).show(ui, |ui, _| rows(ui));
}

/// An icon button that opens a menu under it; `tip` names it.
pub fn menu_button(ui: &mut Ui, icon: &str, tip: &str, enabled: bool, mut rows: impl FnMut(&mut Ui)) {
    let button = IconButton::new(icons::id(icon)).tooltip(tip.to_owned()).enabled(enabled).id_salt(tip.to_owned()).show(ui);
    let _ = Menu::new(tip.to_owned()).opened_by(&button, Trigger::Click).show(ui, |ui, _| rows(ui));
}

/// A row of a menu; `true` when it was picked.
pub fn menu_row(ui: &mut Ui, label: &str, enabled: bool) -> bool {
    MenuItem::new(label.to_owned()).enabled(enabled).show(ui).ran
}

/// A row with a check mark; `None` is the dash for some of several. `true` when it was picked.
pub fn menu_check(ui: &mut Ui, label: &str, on: Option<bool>) -> bool {
    let row = MenuItem::new(label.to_owned());
    let row = match on {
        Some(on) => row.check(on),
        None => row.mixed(),
    };
    row.show(ui).ran
}

/// A row with a color before its name, and a check mark over the color when `on`. `true` when it was picked.
pub fn menu_color(ui: &mut Ui, label: &str, colour: Color32, on: bool) -> bool {
    let [r, g, b, _] = colour.to_array().map(|part| f32::from(part) / 255.0);
    MenuItem::new(label.to_owned()).swatch(Srgba::rgb(r, g, b)).check(on).show(ui).ran
}

/// A row that opens the menu of the rows `add` draws.
pub fn submenu(ui: &mut Ui, label: &str, mut add: impl FnMut(&mut Ui)) {
    let _ = Menu::submenu_row(ui, label.to_owned(), |ui, _| add(ui));
}

pub fn menu_line(ui: &mut Ui) {
    Divider::horizontal().show(ui);
}
