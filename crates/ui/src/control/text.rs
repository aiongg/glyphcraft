//! `ui.text`: typing as the keyboard does. The open dialog's text field that has the keyboard takes the text first,
//! then any other text field that has it (queued on its window); else, in text mode, the edit view's text takes it at
//! the cursor, in place of the selection. In the window with places the place that has the keys gets it.

use serde_json::{Value, json};

use super::Method;
use crate::app::GlyphCraftApp;

/// Most characters one request types.
const MAX_CHARS: usize = 4096;

pub const METHODS: &[(&str, Method)] = &[("ui.text", text)];

/// `{text}` → `{field: true}` when a dialog field or a focused text field took it, `{place: true}`
/// when it went to the window with places, `{typed: false, dialog: true}` when a dialog with no field holds the
/// window, else `{typed: bool}` (false outside text mode).
fn text(app: &mut GlyphCraftApp, params: &Value) -> Result<Value, String> {
    const M: &str = "ui.text";
    let text = params.get("text").and_then(Value::as_str).ok_or_else(|| format!("{M}: `text` is required"))?;
    if text.chars().nth(MAX_CHARS).is_some() {
        return Err(format!("{M}: `text` holds at most {MAX_CHARS} characters"));
    }
    // The question about unsaved changes is a modal with no text field: nothing behind it is typed into.
    if app.closing.is_open() {
        return Ok(json!({"typed": false, "closePrompt": true}));
    }
    if app.dialogs.open.is_some() {
        // What is typed into the person's dialog would become theirs once they leave the field.
        crate::dialogs::form::mine(app).map_err(|e| format!("{M}: {e}"))?;
        let reply = super::dialogs::text(app, params).map_err(|e| format!("{M}: {e}"))?;
        if reply.get("field").and_then(Value::as_bool) == Some(true) {
            return Ok(reply);
        }
    }
    if let Some(host) = app.control.window.clone().filter(craft::ui::runtime::windows::WindowHost::typing) {
        let window = host.key_window();
        host.inject_text(window, text);
        app.control.queue(1, window);
        return Ok(json!({"field": true}));
    }
    // A dialog that waits for an answer holds the window: nothing behind it is typed into.
    if app.dialogs.modal || app.dialogs.open.is_some() {
        return Ok(json!({"typed": false, "dialog": true}));
    }
    if !crate::canvas::text::text_mode(&app.view) {
        // A place that types reads the characters of its window.
        if app.places.is_some()
            && let Some(host) = app.control.window.clone()
        {
            host.inject_text(egui::ViewportId::ROOT, text);
            app.control.queue(1, egui::ViewportId::ROOT);
            return Ok(json!({"place": true}));
        }
        return Ok(json!({"typed": false}));
    }
    app.drain();
    let result = crate::canvas::text::input::type_chars(app, text);
    app.drain();
    result.map(|()| json!({"typed": true})).map_err(|e| format!("{M}: {e}"))
}
