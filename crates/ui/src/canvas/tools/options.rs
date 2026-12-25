//! `tool.options`: what the options bar sets for the tools of the canvas ([`ToolOptions`]).

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::cmd::off_grid as grid;
use glyphcraft_tools::ToolOptions;
use serde_json::{Value, json};

use crate::app::GlyphCraftApp;
use crate::shell::commands::{Module, UiCommand};

pub const SET: &str = "tool.options";

pub const MODULE: Module = Module {
    commands: &[UiCommand {
        id: SET,
        label: "Tool Options",
        menu: &[],
        shortcut: None,
        params: "{convert?: smooth|corner, keepShape?: bool, cut?: shape|open|nodes, eraser?: 1 to 1000 font units, eraserSquare?: bool, hint?: horizontal|vertical|ghost, quadratic?: bool | null, rapid?: curve|corner|tangent, spiro?: smooth|loose|corner|curveLine|lineCurve, asStroke?: bool, stroke?: font units, pencilStroke?: font units, smoothing?: 0 to 100, wholeStroke?: bool, edges?: both|left|right, measure?: line|stems|sides, measureHeight?: font units, shapeWidth?: font units, shapeHeight?: font units, shapeRadius?: font units, pixelRound?: bool, snap?: bool, snapGrid?: bool, transformCopy?: bool} what a click with Convert Node makes and whether it leaves the handles, what the Knife does where it crosses a path, the Eraser's size and shape, the PostScript hint that the Hint tool sets, the curves that are drawn (null: as the glyph has them), the nodes that Rapid Pen and Spiro Pen add, whether the pens draw a stroke and how thick, the thickness and the smoothing of the Pencil, what Stroke Thickness changes, what Measure does and at which height, the size of a shape that a click makes and the corner radius of a rectangle, whether the Pixel tool puts round pixels, whether points snap to other points and lines, whether they are rounded to the grid of the font, which itself stays as it is, and whether Rotate and Scale transform a copy; what is not given stays",
    }],
    run,
};

fn run(app: &mut GlyphCraftApp, command: &CommandRef) -> Result<(), String> {
    app.tools.options = changed(app.tools.options, &command.params).map_err(|e| format!("{SET}: {e}"))?;
    Ok(())
}

/// Has `command` leave the grid of the font aside while Snap to Grid is off. A command on a list of glyphs keeps to the
/// grid: it is no work of the hand on what one sees. So does what the parameters say themselves.
pub fn off_grid(app: &GlyphCraftApp, id: &str, params: &mut Value) {
    if !app.tools.options.snap_grid {
        leave_grid(id, params);
    }
}

fn leave_grid(id: &str, params: &mut Value) {
    let Some(given) = params.as_object_mut() else { return };
    if id == "command.batch" {
        for step in given.get_mut("steps").and_then(Value::as_array_mut).into_iter().flatten() {
            let Some(step) = step.as_object_mut() else { continue };
            let Some(id) = step.get("command").and_then(Value::as_str).map(str::to_string) else { continue };
            leave_grid(&id, step.entry("params").or_insert_with(|| json!({})));
        }
        return;
    }
    let list = given.get("glyphs").is_some_and(|glyphs| !glyphs.is_null());
    if grid::takes(id) && !list {
        given.entry(grid::PARAM).or_insert(Value::Bool(false));
    }
}

/// `now` with the values of `params`. A name it does not know is an error.
fn changed(now: ToolOptions, params: &Value) -> Result<ToolOptions, String> {
    let given = match params {
        Value::Null => return Ok(now),
        Value::Object(given) => given,
        _ => return Err("the parameters must be an object".into()),
    };
    let mut all = serde_json::to_value(now).map_err(|e| e.to_string())?;
    let Some(fields) = all.as_object_mut() else { return Ok(now) };
    for (key, value) in given {
        let field = fields.get_mut(key).ok_or_else(|| format!("unknown option `{key}`"))?;
        *field = value.clone();
    }
    serde_json::from_value(all).map(ToolOptions::checked).map_err(|e| e.to_string())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use glyphcraft_tools::options::Cut;

    use super::*;

    #[test]
    fn a_choice_changes_alone_and_nonsense_changes_nothing() {
        let now = changed(ToolOptions::default(), &json!({"cut": "nodes"})).unwrap();
        assert_eq!(now, ToolOptions { cut: Cut::Nodes, ..ToolOptions::default() });
        let now = changed(now, &json!({"eraser": 1e9, "eraserSquare": true})).unwrap();
        assert_eq!((now.cut, now.eraser, now.eraser_square), (Cut::Nodes, *ToolOptions::ERASER.end(), true));
        for bad in [json!({"cut": "all"}), json!({"size": 3}), json!([1])] {
            assert!(changed(now, &bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn only_what_a_hand_edits_in_one_drawing_leaves_the_grid() {
        let after = |id: &str, mut params: Value| {
            leave_grid(id, &mut params);
            params
        };
        assert_eq!(after("selection.move", json!({"glyph": "n"})), json!({"glyph": "n", "snapToGrid": false}));
        for (id, params) in [
            ("selection.move", json!({"glyph": "n", "snapToGrid": true})),
            ("path.removeOverlap", json!({"glyphs": ["n", "o"]})),
            ("path.roundCoordinates", json!({"glyph": "n"})),
        ] {
            assert_eq!(after(id, params.clone()), params, "{id}");
        }
        let steps = json!({"steps": [{"command": "selection.move", "params": {"dx": 1}}, {"command": "path.reverseContours", "params": {}}]});
        let steps = after("command.batch", steps);
        assert_eq!(steps["steps"][0]["params"], json!({"dx": 1, "snapToGrid": false}));
        assert_eq!(steps["steps"][1]["params"], json!({}));
    }
}
