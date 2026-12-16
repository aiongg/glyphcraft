//! Lock Outline: what the pointer tools may not do while the outline is locked (`view.lockOutline`).
//!
//! The tools' answer loses the actions that edit paths, nodes or components. Commands run by name (menus, the control
//! channel, agents) do not pass here and still edit the outline.

use glyphcraft_tools::{Action, Output};
use serde_json::Value;

/// The message when Lock Outline refuses an edit.
pub const LOCKED: &str = "Lock Outline is on: the outline cannot be edited with the pointer or keys";

/// Most levels of `command.batch` inside one another that [`edits_outline`] looks into; a deeper step counts as an
/// outline edit.
const MAX_BATCH_DEPTH: usize = 8;

/// Command id prefixes that always edit the outline.
const OUTLINE_COMMANDS: &[&str] = &["path.", "nodes.", "tunni.", "smartComponent.", "filter."];

/// Command id prefixes that never do: the tools' selection, view and dialog commands, and the guides, anchors,
/// annotations and metrics that stay editable.
const FREE_COMMANDS: &[&str] = &[
    "tool.",
    "editView.",
    "view.",
    "dialog.",
    "selection.select",
    "selection.set",
    "guide.",
    "anchor.",
    "annotation.",
    "glyph.",
    "transform.setOrigin",
];

/// Parameters whose presence makes any other command an outline edit.
const OUTLINE_TARGETS: &[&str] = &["points", "shapes", "paths", "segments", "components", "component"];

/// `out` without its outline edits, and whether any were dropped.
pub fn without_outline_edits(mut out: Output) -> (Output, bool) {
    let before = out.actions.len();
    out.actions.retain(|a| match a {
        Action::Preview { invocation } | Action::Run { invocation } => !edits_outline(&invocation.id, &invocation.params, 0),
        _ => true,
    });
    let dropped = out.actions.len() != before;
    (out, dropped)
}

/// Whether running `id` with `params` changes paths, nodes or components, as far as Lock Outline is concerned.
pub fn edits_outline(id: &str, params: &Value, depth: usize) -> bool {
    if id == "command.batch" {
        if depth >= MAX_BATCH_DEPTH {
            return true;
        }
        let Some(steps) = params.get("steps").and_then(Value::as_array) else { return false };
        return steps.iter().any(|step| {
            let command = step.get("command").and_then(Value::as_str).unwrap_or_default();
            edits_outline(command, step.get("params").unwrap_or(&Value::Null), depth + 1)
        });
    }
    if OUTLINE_COMMANDS.iter().any(|p| id.starts_with(p)) {
        return true;
    }
    if FREE_COMMANDS.iter().any(|p| id.starts_with(p)) {
        return false;
    }
    OUTLINE_TARGETS.iter().any(|key| match params.get(*key) {
        None | Some(Value::Null) => false,
        Some(Value::Array(list)) => !list.is_empty(),
        Some(_) => true,
    })
}
