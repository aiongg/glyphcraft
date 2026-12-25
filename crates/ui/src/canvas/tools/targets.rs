//! The targets a command run from a menu or a key gets from the canvas's selection.

use craft::ui::runtime::commands::CommandRef;
pub use glyphcraft_editing::selection::{
    LayerParam, layer_param, selected_extra_nodes, selected_paths, selected_segments, selection_targets, takes_param,
};
use glyphcraft_tools::Selection;
use serde_json::{Map, Value, json};

use crate::app::GlyphCraftApp;

/// `command` with its targets filled from the selection, when it takes targets and was given no parameters.
pub fn with_targets(app: &mut GlyphCraftApp, command: CommandRef) -> CommandRef {
    let empty = command.params.is_null() || command.params.as_object().is_some_and(Map::is_empty);
    let Some(spec) = glyphcraft_engine::find_command(&command.id) else { return command };
    let hinting = command.id.starts_with("hint.ps.") || command.id.starts_with("hint.tt.");
    if !empty || (spec.targets.is_empty() && !hinting) {
        return command;
    }
    super::apply::sync(app);
    // Between two masters the selection belongs to a drawing that doesn't show: a command for all masters takes the glyph.
    let between = app.between().is_some();
    let image = !between && takes_param(spec, "image?: bool") && crate::canvas::images::is_selected(app);
    let marks = crate::canvas::hinting::ps_marks(&mut app.session, &app.view);
    let Ok(font) = app.session.font() else { return command };
    let Some(mut scene) = super::scene(font, app.session.glyph_data().ok().as_deref(), &app.view, app.view.selected().focus.as_ref()) else {
        return command;
    };
    scene.ps_hints = marks;
    let nothing = Selection::new();
    let selection = if between { &nothing } else { &app.view.selected().selection };
    if let Some(params) = crate::canvas::hinting::targets(&scene, selection, &app.view.hinting, &command.id) {
        return CommandRef::with_params(command.id, params);
    }
    if spec.targets.is_empty() {
        return command;
    }
    let mut targets = selection_targets(&scene, selection, spec);
    // What the item needs beyond the lists; a selection that does not fit leaves them, and the item refuses.
    let _ = crate::app::item_targets::complete(&scene, selection, spec.id, &mut targets);
    // The selected placed image is the target of the commands that take it (`canvas::images`).
    if image {
        targets.insert("image".into(), json!(true));
    }
    CommandRef::with_params(command.id, Value::Object(targets))
}
