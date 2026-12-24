//! Print, while the place that has the keys has a page of its own to print, as Proof has. Everywhere else the Print dialog
//! opens with the chart of the font.

use craft::ui::runtime::commands::{CommandRef, FireSource};

use super::lent;
use crate::app::GlyphCraftApp;
use crate::dialogs::print;

/// Has the place that has the keys print what it shows, when `command` is Print by key or from a menu. `false` where the
/// place has nothing of its own to print.
pub fn prints_page(app: &mut GlyphCraftApp, command: &CommandRef, source: FireSource) -> bool {
    if command.id != print::ID || !command.params.is_null() || !matches!(source, FireSource::Key | FireSource::Menu) {
        return false;
    }
    let prints = lent(app, |places, app| {
        let second = places.on_second && places.second.is_some();
        places.with(app, second, |made, _| made.print_page()).unwrap_or(false)
    });
    if prints && let Some(ctx) = &app.window {
        ctx.request_repaint();
    }
    prints
}
