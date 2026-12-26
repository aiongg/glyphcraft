//! Menu rows of a command that needs a word from the person: one row per word in place of the command's own row
//! (`glyphcraft_engine::menu_tables::VARIANTS`).
//!
//! | Command | Rows |
//! |---|---|
//! | `path.scaleToSameSize` | Same Width, Same Height |
//! | `path.setServantNode` | the submenu Set Servant Node: the directions a node follows its neighbours in, and none |
//! | `transform.rotateClockwise`, `transform.rotateCounterclockwise` | Rotate 180°, Rotate 90° Clockwise and Counterclockwise |
//!
//! A row fires the command with its word; [`fill`] adds the targets of the selection. The rows are greyed out together
//! (`item_targets`). The turns and flips of the menu go about the same origin as those of
//! the panel Transform and the options bars (`TransformSettings::origin_param`), and Transform Again runs the last of them, or of the
//! panel's, by its own name ([`turned`]).

use craft::menu::Row;
use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::CommandSpec;
use glyphcraft_engine::cmd::transform::{NO_TURN, last_turn};
use glyphcraft_engine::menu_tables::variants;
use glyphcraft_engine::shortcuts::{key_params, only_key_params};
use serde_json::{Map, Value, json};

use super::{GlyphCraftApp, item_targets};
use crate::shell::palette::OriginMode;

const AGAIN: &str = "transform.again";

/// The rows that take the place of `row`, with its state; `None` when it keeps its own.
pub fn rows(row: &Row) -> Option<Vec<Row>> {
    let v = variants(&row.command.id)?;
    let mut path = row.path.clone();
    if v.submenu {
        path.push(row.label.clone());
    }
    let one = |&(word, label): &(&str, &str)| {
        let mut one = row.clone();
        one.path = path.clone();
        one.command = CommandRef::with_params(v.command, v.params(word));
        one.label = label.into();
        one
    };
    Some(v.rows.iter().map(one).collect())
}

/// `command` with the selection's targets when it is a row of this module: it gives the word and nothing else. Fired
/// without its word (a shortcut), or on a selection that does not fit, it refuses. A step of Fit Curve gets the targets too; its
/// key without a number is the one of the first step. Any other command stays as it is.
pub fn fill(app: &mut GlyphCraftApp, mut command: CommandRef) -> Result<CommandRef, String> {
    if command.params.as_object().is_none_or(Map::is_empty)
        && let Some(params) = key_params(&command.id)
    {
        command.params = params;
    }
    if only_key_params(&command.id, &command.params) {
        let spec = glyphcraft_engine::find_command(&command.id);
        return match spec.and_then(|spec| refused(app, spec)) {
            Some(why) => Err(why),
            None => Ok(app.with_targets(command)),
        };
    }
    if let Some(command) = turned(app, &command)? {
        return Ok(command);
    }
    let Some((v, spec)) = variants(&command.id).zip(glyphcraft_engine::find_command(&command.id)) else { return Ok(command) };
    let given = command.params.as_object().cloned().unwrap_or_default();
    if given.keys().any(|key| key != v.param) {
        return Ok(command);
    }
    if let Some(why) = refused(app, spec) {
        return Err(why);
    }
    if !given.contains_key(v.param) {
        let labels: Vec<&str> = v.rows.iter().map(|(_, label)| *label).collect();
        return Err(format!("{}: choose one in the {} menu: {}", spec.label, spec.menu.join(" › "), labels.join(", ")));
    }
    let targeted = app.with_targets(CommandRef::new(v.command));
    let mut params = targeted.params.as_object().cloned().unwrap_or_default();
    params.extend(given);
    Ok(CommandRef::with_params(v.command, Value::Object(params)))
}

/// What a flip, a turn or Transform Again of the menu runs, with its targets. `None` for any other command, for one that
/// names its targets or its origin, and for a turn without its angle.
fn turned(app: &mut GlyphCraftApp, command: &CommandRef) -> Result<Option<CommandRef>, String> {
    let mut told = command.params.as_object().cloned().unwrap_or_default();
    let id = match command.id.as_str() {
        AGAIN if told.is_empty() => {
            let (id, last) = last_turn(&app.session).ok_or(NO_TURN)?;
            told = last;
            id
        }
        id @ ("transform.mirrorHorizontal" | "transform.mirrorVertical") if told.is_empty() => id,
        id @ ("transform.rotateClockwise" | "transform.rotateCounterclockwise") if told.keys().eq(["angle"]) => id,
        _ => return Ok(None),
    };
    if !app.targets_chosen() {
        return Err(super::select_glyph_first(&command.id));
    }
    // Corners that are put on a path flip where they stand.
    let corners = app.models.palette.transform.corners.as_ref().filter(|_| id.starts_with("transform.mirror"));
    if let Some(corners) = corners {
        return Ok(Some(CommandRef::with_params(id, corners.with(json!({})))));
    }
    if command.id != AGAIN {
        let origin = &app.view.palette.transform;
        // Whole glyphs chosen in Glyphs turn each about its own center: a point placed in one drawing means nothing to them,
        // and nothing shows it there.
        let placed = origin.mode == OriginMode::Reference && app.font_view_shows();
        told.insert("origin".into(), if placed { json!({"mode": "box", "boxPoint": "center"}) } else { origin.origin_param() });
    }
    let mut targeted = app.with_targets(CommandRef::new(id));
    // Glyphs of several layers are a batch, a step for each layer.
    match targeted.params.get_mut("steps").and_then(Value::as_array_mut) {
        Some(steps) => steps.iter_mut().filter_map(|step| step.get_mut("params")?.as_object_mut()).for_each(|params| params.extend(told.clone())),
        None => match &mut targeted.params {
            Value::Object(params) => params.extend(told),
            params => *params = Value::Object(told),
        },
    }
    Ok(Some(targeted))
}

/// Why the person's run of `spec` without targets does not start, with the command's label in front.
pub fn refused(app: &mut GlyphCraftApp, spec: &CommandSpec) -> Option<String> {
    crate::canvas::tools::apply::sync(app);
    let at = if app.targets_chosen() && !app.font_view_shows() { super::context_menu::scene_of(app) } else { None };
    item_targets::refusal(app, at.as_ref(), spec.id).map(|why| format!("{}: {why}", spec.label.trim_end_matches('…')))
}
