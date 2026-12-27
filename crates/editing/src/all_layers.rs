//! The Select All Layers tool in a headless session (M3.28): which layers of the edited glyph take the tool's edits
//! ([`reached`]), and what the status line says about the ones an edit left alone ([`skipped_message`]).

use glyphcraft_engine::cmd::all_layers::{LayerMatch, layers};
use glyphcraft_engine::interp::labels::layer_title;
use glyphcraft_engine::model::Font;
use serde_json::{Value, json};

use crate::target::{EditTarget, active_layer, edited_glyph};

/// Most reasons the status line names.
const MAX_NAMED: usize = 5;
/// Most layers it names for one reason.
const MAX_TOGETHER: usize = 2;
/// Most entries read from the replies of one edit.
const MAX_READ: usize = 1000;

/// The layers the tool's edits reach, as the state's `layers`: `{matched: [id], skipped: [{layer, reason}]}`. `skipped`
/// holds the master and intermediate layers left alone because they are drawn differently. `None` when no glyph is
/// edited.
pub fn reached(font: &Font, edit: &EditTarget) -> Option<Value> {
    let glyph = font.glyph(edited_glyph(font, edit)?)?;
    let edited = active_layer(font, edit)?;
    let (mut matched, mut skipped) = (Vec::new(), Vec::new());
    for (layer, state) in layers(font, glyph, edited, edit.side) {
        match state {
            LayerMatch::Matched => matched.push(json!(layer.id)),
            LayerMatch::LeftAlone { reason, named: true } => {
                skipped.push(json!({"layer": layer.id, "reason": format!("{}: {reason}", layer_title(font, layer))}));
            }
            LayerMatch::Edited | LayerMatch::LeftAlone { .. } => {}
        }
    }
    Some(json!({"matched": matched, "skipped": skipped}))
}

/// The status message for the layers an edit's `reply` lists in `skipped`, in the reply itself or in a batch's
/// `results`; `None` when it skipped none. Layers left alone for the same reason are named together.
pub fn skipped_message(reply: &Value) -> Option<String> {
    let steps = reply.get("results").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let entries = std::iter::once(reply).chain(steps).filter_map(|r| r.get("skipped")?.as_array()).flatten().take(MAX_READ);
    let mut reasons: Vec<(&str, Vec<&str>)> = Vec::new();
    for reason in entries.filter_map(|e| e.get("reason")?.as_str()) {
        let (layer, why) = reason.split_once(": ").unwrap_or(("", reason));
        match reasons.iter_mut().find(|(known, _)| *known == why) {
            Some((_, layers)) if layers.contains(&layer) => {}
            Some((_, layers)) => layers.push(layer),
            None => reasons.push((why, vec![layer])),
        }
    }
    if reasons.is_empty() {
        return None;
    }
    let more = reasons.len().saturating_sub(MAX_NAMED);
    let said: Vec<String> = reasons.iter().take(MAX_NAMED).map(|(why, layers)| together(why, layers)).collect();
    let more = if more > 0 { format!("; {more} more") } else { String::new() };
    Some(format!("Layers left alone: {}{more}", said.join("; ")))
}

/// Layers and why they were left alone: "Light, Bold and 3 more: why".
fn together(why: &str, layers: &[&str]) -> String {
    let named: Vec<&str> = layers.iter().copied().filter(|layer| !layer.is_empty()).take(MAX_TOGETHER).collect();
    match (named.split_last(), layers.len().saturating_sub(named.len())) {
        (None, _) => why.to_owned(),
        (Some((last, [])), 0) => format!("{last}: {why}"),
        (Some((last, first)), 0) => format!("{} and {last}: {why}", first.join(", ")),
        (Some(_), more) => format!("{} and {more} more: {why}", named.join(", ")),
    }
}
