//! Close and Close Tab, while a page lies over the place that has the keys: they close the page, and the font stays open.

use craft::ui::runtime::commands::{CommandRef, FireSource};

use super::lent;
use crate::app::GlyphCraftApp;
use crate::dialogs::windows;

/// Closes the page over the place that has the keys, when `command` is Close or Close Tab by key or from a menu. `false`
/// where no page lies.
pub fn closes_page(app: &mut GlyphCraftApp, command: &CommandRef, source: FireSource) -> bool {
    if !windows::is_close(command) || !matches!(source, FireSource::Key | FireSource::Menu) {
        return false;
    }
    let closed = lent(app, |places, app| {
        let second = places.on_second && places.second.is_some();
        places.with(app, second, |made, cx| made.close_page(cx)).unwrap_or(false)
    });
    if closed && let Some(ctx) = &app.window {
        ctx.request_repaint();
    }
    closed
}
