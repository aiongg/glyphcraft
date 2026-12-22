//! External Preview in the window: the UI's frame hook that runs `glyphcraft_host::external_preview` with the line the
//! window's Edit View shows.

use std::time::Duration;

use glyphcraft_host::external_preview::{ExternalPreview, Line, Tab};
use glyphcraft_ui::app::models::preview::shown_line;
use serde_json::Map;

/// External Preview as the UI's frame hook: the page shows the active document's Edit View line.
pub struct Hook(pub ExternalPreview);

impl glyphcraft_ui::app::preview_host::FrameHook for Hook {
    fn frame(&mut self, app: &mut glyphcraft_ui::GlyphCraftApp) -> Option<Duration> {
        let view = &app.view;
        self.0.sync(&mut app.session, |session| {
            let mut line = Map::new();
            shown_line(session, view).unwrap_or_default().add_to(&mut line);
            session.active().map(|d| Tab { document: d.id, title: d.title.clone(), line: Line(line) })
        })
    }
}
