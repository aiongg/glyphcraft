//! `snapToGrid: false`: a command that edits a drawing by hand puts points where they are asked for instead of on the
//! grid of the font. The grid itself, a setting of the font, stays as it is.
//!
//! The commands in [`TAKES`] understand it. While such a command runs, [`super::common::grid`] gives 0, which every
//! command reads as "no rounding". What the engine does after the command, such as automatic alignment, has the grid
//! of the font again, and so has every step inside it that is not in the list.

use std::cell::Cell;

use serde_json::{Value, json};

use crate::{EngineError, Result};

/// The name of the parameter.
pub const PARAM: &str = "snapToGrid";

/// The commands that move, add or reshape what a hand edits in one drawing. Clean-up commands, filters and imports
/// are not here: they work over many glyphs, and `path.roundCoordinates` is about the grid itself.
const TAKES: &[&str] = &[
    "anchor.add",
    "anchor.setPosition",
    "component.move",
    "component.setTransform",
    "edit.delete",
    "edit.deleteInAllMasters",
    "edit.paste",
    "fitCurve.applyStep",
    "fitCurve.balanceHandles",
    "fitCurve.decrease",
    "fitCurve.increase",
    "fitCurve.setHandleLength",
    "guide.add",
    "guide.addGlobal",
    "guide.movePowerGuide",
    "guide.setProperties",
    "path.addEllipse",
    "path.addNodesAtLine",
    "path.addPath",
    "path.addRectangle",
    "path.alignNodesToExtremes",
    "path.alignSelection",
    "path.alignSelectionInAllMasters",
    "path.closeOpenPaths",
    "path.closeOpenPathsInAllMasters",
    "path.connectNodes",
    "path.connectNodesInAllMasters",
    "path.convertNodes",
    "path.convertSegmentToCurve",
    "path.convertSegmentToCurveInAllMasters",
    "path.cutWithLine",
    "path.cutWithLineInAllMasters",
    "path.deleteAndBreak",
    "path.deleteAndBreakInAllMasters",
    "path.erase",
    "path.harmonizeHandles",
    "path.harmonizeNodes",
    "path.insertNode",
    "path.insertNodeAt",
    "path.insertNodeInAllMasters",
    "path.makeArc",
    "path.makeParallel",
    "path.openAtLine",
    "path.openCorner",
    "path.openCornerInAllMasters",
    "path.reconnectNodes",
    "path.reconnectNodesInAllMasters",
    "path.removeOverlap",
    "path.reshapeSegment",
    "path.scaleToSameSize",
    "path.setCorner",
    "path.setCurveTension",
    "path.setNodes",
    "path.slideNode",
    "path.spacePoints",
    "path.toggleNodeType",
    "path.toggleNodeTypeInAllMasters",
    "path.toggleNodeTypeKeepingOutline",
    "path.transformations",
    "selection.move",
    "selection.setBoxSize",
    "selection.setHandleVector",
    "selection.setPosition",
    "transform.again",
    "transform.alignBottom",
    "transform.alignCenterHorizontal",
    "transform.alignCenterVertical",
    "transform.alignLeft",
    "transform.alignRight",
    "transform.alignTop",
    "transform.booleanExclude",
    "transform.booleanIntersect",
    "transform.booleanSubtract",
    "transform.booleanUnion",
    "transform.distribute",
    "transform.each",
    "transform.mirrorHorizontal",
    "transform.mirrorVertical",
    "transform.reverseScale",
    "transform.rotateClockwise",
    "transform.rotateCounterclockwise",
    "transform.scale",
    "transform.slantDown",
    "transform.slantLeft",
    "transform.slantRight",
    "transform.slantUp",
];

/// Whether the command `id` understands `snapToGrid`.
pub fn takes(id: &str) -> bool {
    TAKES.binary_search(&id).is_ok()
}

thread_local! {
    static OFF: Cell<bool> = const { Cell::new(false) };
}

/// Puts back what held before, also when the command panics.
struct Restore(bool);

impl Drop for Restore {
    fn drop(&mut self) {
        OFF.with(|off| off.set(self.0));
    }
}

/// Whether the command that runs now leaves the grid of the font aside.
pub(crate) fn off() -> bool {
    OFF.with(Cell::get)
}

/// Runs the command `id`. A step without the parameter does as the command it is a step of.
pub(crate) fn run(id: &str, params: &Value, command: impl FnOnce() -> Result<Value>) -> Result<Value> {
    let off = takes(id)
        && match params.get(PARAM) {
            None | Some(Value::Null) => off(),
            Some(Value::Bool(snap)) => !snap,
            Some(_) => return Err(EngineError::BadParams { command: id.into(), message: format!("`{PARAM}` must be true or false") }),
        };
    let _restore = Restore(OFF.with(|now| now.replace(off)));
    command()
}

/// Adds the parameter to the keys and the schema of a detailed listing.
pub(crate) fn describe(id: &str, keys: &mut Vec<Value>, schema: &mut Value) {
    if !takes(id) {
        return;
    }
    keys.push(json!({"name": PARAM, "optional": true, "type": "bool", "default": "true"}));
    if let Some(properties) = schema.get_mut("properties").and_then(Value::as_object_mut) {
        let what = "false leaves the points where they are put instead of rounding them to the grid of the font";
        properties.insert(PARAM.into(), json!({"type": "boolean", "description": what}));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_sorted_and_names_commands_that_exist() {
        assert!(TAKES.is_sorted());
        for id in TAKES {
            assert!(crate::cmd::registry::lookup(id).is_ok(), "{id}");
        }
    }
}
