//! The Select All Layers tool in a headless session (M3.28): which layers of the edited glyph take the tool's edits
//! ([`reached`]), and what the status line says about the ones an edit left alone ([`skipped_message`]).

use glyphcraft_engine::cmd::all_layers::{LayerMatch, layers};
use glyphcraft_engine::interp::labels::layer_title;
use glyphcraft_engine::model::Font;
use serde_json::{Value, json};

use crate::target::{EditTarget, active_layer, edited_glyph};

/// Most skipped layers the status line names.
const MAX_NAMED: usize = 5;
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
/// `results`; `None` when it skipped none.
pub fn skipped_message(reply: &Value) -> Option<String> {
    let steps = reply.get("results").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let entries = std::iter::once(reply).chain(steps).filter_map(|r| r.get("skipped")?.as_array()).flatten().take(MAX_READ);
    let mut reasons: Vec<&str> = Vec::new();
    for reason in entries.filter_map(|e| e.get("reason")?.as_str()) {
        if !reasons.contains(&reason) {
            reasons.push(reason);
        }
    }
    if reasons.is_empty() {
        return None;
    }
    let more = reasons.len().saturating_sub(MAX_NAMED);
    reasons.truncate(MAX_NAMED);
    let more = if more > 0 { format!("; {more} more") } else { String::new() };
    Some(format!("Layers left alone: {}{more}", reasons.join("; ")))
}
