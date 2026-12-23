//! Menu rows of a command that needs a word from the person: one row per word in place of the command's own row.
//!
//! | Command | Rows |
//! |---|---|
//! | `path.scaleToSameSize` | Same Width, Same Height |
//! | `path.setServantNode` | the submenu Set Servant Node: the directions a node follows its neighbours in, and none |
//!
//! A row fires the command with its word; [`fill`] adds the targets of the selection. The rows are greyed out together
//! (`item_targets`).

use craft::menu::Row;
use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::CommandSpec;
use serde_json::{Map, Value, json};

use super::{GlyphCraftApp, item_targets};

struct Variants {
    command: &'static str,
    /// The parameter that takes the word.
    param: &'static str,
    /// The rows sit in a submenu named after the command.
    submenu: bool,
    /// Each word with its row's label.
    rows: &'static [(&'static str, &'static str)],
}

const VARIANTS: &[Variants] = &[
    Variants { command: "path.scaleToSameSize", param: "dimension", submenu: false, rows: &[("width", "Same Width"), ("height", "Same Height")] },
    Variants {
        command: "path.setServantNode",
        param: "axis",
        submenu: true,
        rows: &[("x", "Follow Horizontally"), ("y", "Follow Vertically"), ("both", "Follow in Both Directions"), ("none", "Do Not Follow")],
    },
];

fn of(id: &str) -> Option<&'static Variants> {
    VARIANTS.iter().find(|v| v.command == id)
}

/// The rows that take the place of `row`, with its state; `None` when it keeps its own.
pub fn rows(row: &Row) -> Option<Vec<Row>> {
    let v = of(&row.command.id)?;
    let mut path = row.path.clone();
    if v.submenu {
        path.push(row.label.clone());
    }
    let one = |&(word, label): &(&str, &str)| {
        let mut params = Map::new();
        params.insert(v.param.into(), json!(word));
        Row { path: path.clone(), command: CommandRef::with_params(v.command, Value::Object(params)), label: label.into(), ..row.clone() }
    };
    Some(v.rows.iter().map(one).collect())
}

/// `command` with the selection's targets when it is a row of this module: it gives the word and nothing else. Fired
/// without its word (a shortcut), or on a selection that does not fit, it refuses. Any other command stays as it is.
pub fn fill(app: &mut GlyphCraftApp, command: CommandRef) -> Result<CommandRef, String> {
    let Some((v, spec)) = of(&command.id).zip(glyphcraft_engine::find_command(&command.id)) else { return Ok(command) };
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

/// Why the person's run of `spec` without targets does not start, with the command's label in front.
pub fn refused(app: &mut GlyphCraftApp, spec: &CommandSpec) -> Option<String> {
    crate::canvas::tools::apply::sync(app);
    let at = if app.targets_chosen() && !app.font_view_shows() { super::context_menu::scene_of(app) } else { None };
    item_targets::refusal(app, at.as_ref(), spec.id).map(|why| format!("{}: {why}", spec.label.trim_end_matches('…')))
}
