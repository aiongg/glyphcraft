//! The long texts a person typed that their font did not take: a parameter value in Font Info
//! ([`param_value`](crate::panels::font_info::param_value)) and a TrueType program ([`crate::dialogs::tt`]). They are no part
//! of the font and stay until they are put right or dropped by hand, and no longer than the font they were typed for: they go
//! when it is closed or taken back to its file.

use super::GlyphCraftApp;
use crate::panels::font_info::param_value;

/// The commands that take a font back to its file, or to a kept version of it.
const REVERTS: [&str; 2] = ["file.revertToSaved", "file.revertTo"];

/// `command` ran on the active font.
pub fn after_run(app: &mut GlyphCraftApp, command: &str) {
    let Some(doc) = app.session.active().map(|doc| doc.id).filter(|_| REVERTS.contains(&command)) else { return };
    if let Some(ctx) = &app.window {
        param_value::retain_refused(ctx, |other| other != doc);
    }
    app.tt.revert(doc);
}

/// Drops the texts of the fonts that are closed. Call it in every pass.
pub fn closed(app: &GlyphCraftApp) {
    let open: Vec<u64> = app.session.documents().iter().map(|doc| doc.id).collect();
    if let Some(ctx) = &app.window {
        // 0 stands for rows that are of no open font.
        param_value::retain_refused(ctx, |doc| doc == 0 || open.contains(&doc));
    }
    app.tt.retain(|doc| open.contains(&doc));
}
