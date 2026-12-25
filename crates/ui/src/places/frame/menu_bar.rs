//! The menu bar: every menu of the app in a row of its own at the very top of the window, over the row of the places.
//!
//! It is craft's bar (`craft::menu::MenuBarUi`) over the tree of `app::catalog`, as the window with panels has it: F10
//! puts the keyboard on its first title, and titles that do not fit go into "…", or all of them into one "Menu". Alt does
//! nothing here: one holds it while drawing, and the next key is a tool's. On the Mac the menus are at the top of the
//! screen (`app::native_menu`), and the window has no such row.

use craft::ui::contract::Pad;
use craft::ui::menu::bar;
use craft::ui::runtime::focus::{self, FocusTarget};
use craft::ui::shell::TitleBar;
use egui::{Rect, Ui};

use super::Places;
use crate::app::GlyphCraftApp;
use crate::app::menu_drawn::{self, BarKeys};
use crate::dialogs::windows;
use crate::places::tokens::size;
use crate::places::used;

/// The passes after a menu closed in which the keyboard may still come back to its title.
const RETURNS: u8 = 5;

/// Whether the window draws the menus itself.
pub fn drawn(app: &GlyphCraftApp) -> bool {
    app.native_menu.is_none()
}

/// The height the row takes from the window.
pub fn height(app: &GlyphCraftApp) -> f32 {
    if drawn(app) { size::menus() } else { 0.0 }
}

/// Draws the row, the window's title bar where [`drawn`].
pub fn show(ui: &mut Ui, places: &mut Places, app: &mut GlyphCraftApp) {
    hand_back(ui, places);
    // While a dialog waits or one searches, the keys are theirs.
    let keys = if places.search.open || windows::modal_open(ui.ctx()) { BarKeys::None } else { BarKeys::NoAlt };
    let (mut opened, mut titles) = (false, Rect::NOTHING);
    let tree = &*app;
    let _ = TitleBar::new().edge_pad(Pad::None).show_fitted(
        ui,
        |ui, _| {
            let shown = menu_drawn::show(ui, tree, keys);
            opened |= shown.opened;
            titles = shown.titles;
        },
        |_, _| {},
    );
    used::menu_bar(ui.ctx(), titles);
    if opened {
        places.menus_open(app);
    }
}

/// Once a menu has closed, what had the keyboard before F10 led to the bar has it again, else the place. Craft
/// leaves it on the menu's title, where a letter would open the next menu.
fn hand_back(ui: &Ui, places: &mut Places) {
    let ctx = ui.ctx();
    if bar::is_open(ctx) {
        places.menu_closed = Some(0);
        return;
    }
    let Some(passes) = places.menu_closed else { return };
    // Going from one menu to the next closes the first; the second is open a pass later.
    if passes > 0 && bar::is_focused(ctx) {
        if !focus::give_back_bar(ctx) {
            let _ = focus::request(ctx, FocusTarget::Id(places.active().id.with("canvas")));
        }
        places.menu_closed = None;
        return;
    }
    places.menu_closed = (passes < RETURNS).then_some(passes + 1);
    ctx.request_repaint();
}
