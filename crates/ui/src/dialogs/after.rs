//! When a dialog opens without `dialog.open`: from a command's menu item, and as the question a command's result asks.
//!
//! A command the person fires (menu item, shortcut) with no parameters opens its dialog instead of running
//! ([`fired`]). A follow-up question ([`DialogSpec::after`]) opens after the person's run of its command (in `drain`,
//! or from the OK of a run-on-OK dialog) when the result calls for it ([`after_run`]); a run an `engine.execute`
//! request asks for opens none.

use craft::ui::runtime::commands::CommandRef;
use serde_json::{Map, Value};

use super::spec::DialogSpec;
use crate::app::menu_alternates::DIALOG_ROWS;
use crate::app::{GlyphCraftApp, Msg};

/// The follow-up dialog that `command`, run with `request` and returning `result`, asks, with the parameters to open
/// it with.
pub fn after(command: &str, request: &Value, result: &Value) -> Option<(DialogSpec, Map<String, Value>)> {
    super::SPECS.iter().flat_map(|specs| specs.iter()).find_map(|d| {
        let after = d.after.filter(|a| a.command == command)?;
        (after.params)(request, result).map(|given| (*d, given))
    })
}

/// Opens the question the run of `command` asks, unless a dialog is open. A dialog that cannot open leaves its
/// reason in the status line.
pub fn after_run(app: &mut GlyphCraftApp, command: &str, request: &Value, result: &Value) {
    crate::shell::components::after_run(app, command, result);
    crate::shell::font_info::after_run(app, command, result);
    super::layers::after_run(app, command, result);
    super::import_outlines::after_run(app, command, result);
    crate::shell::font_audit::after_run(app, command, request, result);
    if app.dialogs.open.is_some() {
        return;
    }
    if let Some((spec, given)) = after(command, request, result)
        && let Err(e) = super::form::open(app, &spec, &given)
    {
        app.status = e;
    }
}

/// A command the person fired: one that has a dialog and no parameters opens the dialog on `targets` (what the
/// selection gives the command; empty lets the dialog read the selection) and returns true; any other returns false
/// and runs.
pub fn fired(app: &mut GlyphCraftApp, id: &str, params: &Value, targets: &Map<String, Value>) -> bool {
    // The picker reads its glyph, layer and nodes from the targets when the selection gave them.
    let picker_params = if targets.is_empty() { params.clone() } else { Value::Object(targets.clone()) };
    if super::glyph_picker::fired(app, id, &picker_params) {
        return true;
    }
    if super::export::export_all_fired(app, id, params) {
        return true;
    }
    let empty = params.is_null() || params.as_object().is_some_and(Map::is_empty);
    if empty && (super::macros::fired(app, id) || super::font_questions::fired(app, id)) {
        return true;
    }
    let Some(spec) = empty.then(|| super::for_command(id)).flatten() else {
        // A command whose dialog is a window of its own is asked for by that window's command.
        let window = DIALOG_ROWS.iter().find(|(command, _)| empty && *command == id);
        app.sent.extend(window.map(|(_, dialog)| Msg::Shell(CommandRef::new(*dialog))));
        return window.is_some();
    };
    if let Err(e) = super::form::open(app, &spec, targets) {
        app.status = e;
    }
    true
}
