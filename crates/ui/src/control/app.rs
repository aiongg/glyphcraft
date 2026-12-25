//! Methods about the app's own state.

use serde_json::{Value, json};

use super::Method;
use crate::app::GlyphCraftApp;

pub const METHODS: &[(&str, Method)] = &[("app.state", state)];

/// `{}` → `{documents, active, tool, status, unsaved}`.
fn state(app: &mut GlyphCraftApp, _: &Value) -> Result<Value, String> {
    let status = super::status(app);
    Ok(json!({
        "documents": app.session.documents().len(),
        "active": app.session.active().map(|d| d.title.clone()),
        "tool": app.view.tool,
        "status": status,
        "unsaved": app.has_unsaved_changes(),
    }))
}
