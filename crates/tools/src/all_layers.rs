//! The Select All Layers tool (`Shift+V` in the Select group): the Select tool, with its edits made on every layer of
//! the glyph that has the edited layer's shapes and node types.
//!
//! The pointer works on the edited layer: its objects are what a press or a marquee finds, and the selection holds its
//! addresses, which name the same points on the other layers. This module turns each command the Select tool and the
//! Edit View keys ask for into its form for all layers ([`in_all_layers`]); the engine finds the layers that match and
//! reports the ones it left alone in `skipped`.
//!
//! | The Select tool's edit | In this tool |
//! |---|---|
//! | move, copy (`Alt`-drag), nudge, reshape a segment, delete | the same offset or edit on every matching layer (`matchLayers`) |
//! | toggle a node's type, convert a line to a curve, delete and break | the command "in All Masters" |
//! | guides, annotations, PostScript hints, smart handles, renaming an anchor | the edited layer only |
//! | an open end dropped on another one | moves; it is not joined, since the ends need not meet on the other layers |
//! | bounding-box knobs, Tunni lines, sliding | not in this tool: each layer would need a measure of its own |
//!
//! The background, and a layer that is no source of the glyph (a backup), match no other layer: there the tool edits
//! the one layer, as Select does.

use glyphcraft_model::LayerSide;
use serde_json::{Value, json};

use crate::output::{Action, Invocation, Output};
use crate::scene::Scene;

/// The tool's id.
pub const ID: &str = "selectAllLayers";

/// The target lists that mean the same on every matching layer.
const SHARED_LISTS: [&str; 5] = ["points", "segments", "shapes", "anchors", "segment"];

/// Whether edits of the scene's layer reach other layers.
pub fn reaches_others(scene: &Scene) -> bool {
    scene.side == LayerSide::Foreground && scene.layer.is_source_layer()
}

/// `out` with each command in its form for all layers.
pub(crate) fn output_in_all_layers(scene: &Scene, mut out: Output) -> Output {
    if !reaches_others(scene) {
        return out;
    }
    for action in &mut out.actions {
        if let Action::Preview { invocation } | Action::Run { invocation } = action {
            let id = std::mem::take(&mut invocation.id);
            *invocation = in_all_layers(Invocation::new(id, invocation.params.take()));
        }
    }
    out
}

/// `inv` as the command that makes the same edit on every matching layer; `inv` itself when it has no such form or
/// names nothing the layers share.
pub fn in_all_layers(mut inv: Invocation) -> Invocation {
    if inv.id == "command.batch" {
        if let Some(steps) = inv.params.get_mut("steps").and_then(Value::as_array_mut) {
            for step in steps {
                step_in_all_layers(step);
            }
        }
        return inv;
    }
    let Some(params) = inv.params.as_object_mut() else { return inv };
    if !SHARED_LISTS.iter().any(|key| params.get(*key).and_then(Value::as_array).is_some_and(|list| !list.is_empty())) {
        return inv;
    }
    let id = match inv.id.as_str() {
        "selection.move" | "edit.delete" | "path.reshapeSegment" | "path.convertNodes" | "path.toggleSuperSmooth" => {
            params.insert("matchLayers".into(), json!(true));
            return inv;
        }
        "path.toggleNodeType" => "path.toggleNodeTypeInAllMasters",
        "path.toggleNodeTypeKeepingOutline" => {
            params.insert("keepOutline".into(), json!(true));
            "path.toggleNodeTypeInAllMasters"
        }
        "path.convertSegmentToCurve" => "path.convertSegmentToCurveInAllMasters",
        "path.deleteAndBreak" => "path.deleteAndBreakInAllMasters",
        _ => return inv,
    };
    inv.id = id.into();
    inv
}

/// A `{command, params}` step of a batch. The tool's batches hold no batches.
fn step_in_all_layers(step: &mut Value) {
    let Some(id) = step.get("command").and_then(Value::as_str).filter(|id| *id != "command.batch").map(str::to_string) else { return };
    let params = step.get_mut("params").map(Value::take).unwrap_or_default();
    let inv = in_all_layers(Invocation::new(id, params));
    *step = json!({"command": inv.id, "params": inv.params});
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
#[path = "all_layers_tests.rs"]
mod tests;
