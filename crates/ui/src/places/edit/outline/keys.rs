//! What the line at the bottom says of the held keys of a drawing tool, as the tool's code reads them
//! (`crates/tools/src`). While something is open that Escape ends, such as a path that was begun, the keys for that come
//! first.

use craft::ui::runtime::env::Env;
use egui::Ui;

use crate::places::kit::Hint;
use crate::places::kit::controls::shortcut;

craft::ui::words! {
    /// What the held keys do, and the keys that end what is open.
    pub struct ToolKeyWords {
        add: "glyphcraftToolKeys.add" = "add or remove";
        nodes_only: "glyphcraftToolKeys.nodesOnly" = "nodes only";
        in_proportion: "glyphcraftToolKeys.inProportion" = "in proportion";
        /// Convert Node: a handle that is pulled out.
        eighth_turns: "glyphcraftToolKeys.eighthTurns" = "steps of 45°";
        quarter_turns: "glyphcraftToolKeys.quarterTurns" = "steps of 90°";
        /// The Pen: the node in line with the last one or at 45°, only the handle ahead, that handle without its angle, and
        /// the node with its handles.
        in_line: "glyphcraftToolKeys.inLine" = "in line, 45°";
        one_handle: "glyphcraftToolKeys.oneHandle" = "one handle";
        handle_length: "glyphcraftToolKeys.handleLength" = "handle length";
        drag_space: "glyphcraftToolKeys.dragSpace" = "Drag + Space";
        move_node: "glyphcraftToolKeys.moveNode" = "move the node";
        corner: "glyphcraftToolKeys.corner" = "corner";
        /// Rapid: a node between a straight line and a curve.
        tangent: "glyphcraftToolKeys.tangent" = "line to curve";
        /// Spiro: a point with a looser transition, and points with a curve on one side only.
        looser: "glyphcraftToolKeys.looser" = "looser curve";
        curve_line: "glyphcraftToolKeys.curveLine" = "curve, then line";
        line_curve: "glyphcraftToolKeys.lineCurve" = "line, then curve";
        /// Thickness: the edge under the pointer alone, the whole path, and the path to one side of its nodes.
        one_side: "glyphcraftToolKeys.oneSide" = "one side";
        whole_path: "glyphcraftToolKeys.wholePath" = "whole path";
        to_a_side: "glyphcraftToolKeys.toASide" = "to one side";
        square: "glyphcraftToolKeys.square" = "square";
        circle: "glyphcraftToolKeys.circle" = "circle";
        from_center: "glyphcraftToolKeys.fromCenter" = "from the center";
        no_snapping: "glyphcraftToolKeys.noSnapping" = "no snapping";
        every_weight: "glyphcraftToolKeys.everyWeight" = "every weight";
        /// The Eraser takes a segment out and leaves the path open there.
        open_path: "glyphcraftToolKeys.openPath" = "remove a segment";
        straight: "glyphcraftToolKeys.straight" = "horizontal, vertical";
        select: "glyphcraftToolKeys.select" = "Select";
        /// The keys that end what is open.
        end_path: "glyphcraftToolKeys.endPath" = "end the path";
        last_node: "glyphcraftToolKeys.lastNode" = "remove the last node";
        remove_line: "glyphcraftToolKeys.removeLine" = "remove the line";
        deselect: "glyphcraftToolKeys.deselect" = "deselect";
    }
}

/// The keys of the tool behind `button`; `None` where the canvas selects with it, and the keys are those of Select.
/// `open`: something stands on the canvas that Escape ends before it puts the tool down
/// (`glyphcraft_tools::Toolbox::open`).
pub fn of(ui: &Ui, button: &str, open: bool) -> Option<Vec<Hint>> {
    let words = Env::of(ui).words::<ToolKeyWords>();
    let hint = |keys: &str, does: &str| Hint::new(shortcut(ui.ctx(), keys), does);
    let (held, ends) = match button {
        "lasso" => (vec![hint("Shift", words.add.as_str()), hint("Alt", words.nodes_only.as_str())], vec![]),
        "scale" => (vec![hint("Shift", words.in_proportion.as_str())], vec![]),
        "rotate" => (vec![hint("Shift", words.quarter_turns.as_str())], vec![]),
        "convert" => (vec![hint("Shift", words.eighth_turns.as_str())], vec![]),
        "pen" => (
            vec![
                hint("Shift", words.in_line.as_str()),
                hint("Alt", words.one_handle.as_str()),
                hint("Ctrl", words.handle_length.as_str()),
                Hint::new(words.drag_space.as_str(), words.move_node.as_str()),
            ],
            vec![Hint::new("Backspace", words.last_node.as_str()), Hint::new("Esc", words.end_path.as_str())],
        ),
        "rapid" => (
            vec![hint("Alt", words.corner.as_str()), hint("Ctrl Alt", words.tangent.as_str())],
            vec![
                Hint::new("Backspace", words.last_node.as_str()),
                Hint::new("Enter", words.end_path.as_str()),
                Hint::new("Esc", words.end_path.as_str()),
            ],
        ),
        "spiro" => (
            vec![
                hint("Shift", words.looser.as_str()),
                hint("Alt", words.corner.as_str()),
                hint("Ctrl", words.curve_line.as_str()),
                hint("Ctrl Shift", words.line_curve.as_str()),
            ],
            vec![
                Hint::new("Backspace", words.last_node.as_str()),
                Hint::new("Enter", words.end_path.as_str()),
                Hint::new("Esc", words.end_path.as_str()),
            ],
        ),
        "thickness" => (
            vec![hint("Alt", words.one_side.as_str()), hint("Shift", words.whole_path.as_str()), hint("Shift Alt", words.to_a_side.as_str())],
            vec![Hint::new("Esc", words.deselect.as_str())],
        ),
        "shapes" | "oval" => {
            let even = if button == "oval" { &words.circle } else { &words.square };
            // Snapping goes by the Control key, on a Mac too.
            let control = Hint::new("Ctrl", words.no_snapping.as_str());
            (vec![hint("Shift", even.as_str()), hint("Alt", words.from_center.as_str()), control], vec![])
        }
        "knife" => (vec![hint("Alt", words.every_weight.as_str())], vec![]),
        "eraser" => (vec![hint("Alt", words.open_path.as_str())], vec![]),
        "measure" => {
            (vec![hint("Shift", words.straight.as_str()), hint("Ctrl", words.select.as_str())], vec![Hint::new("Esc", words.remove_line.as_str())])
        }
        // Hint for TrueType. PostScript hints take the arrows, as the nodes do under Select.
        "note" | "hint" => (vec![hint("Shift", words.add.as_str())], vec![]),
        "interpolate" => (vec![hint("Shift", words.add.as_str())], vec![Hint::new("Esc", words.deselect.as_str())]),
        // Neither reads a held key.
        "pencil" | "pixel" => (vec![], vec![]),
        _ => return None,
    };
    Some(if open { ends.into_iter().chain(held).collect() } else { held })
}
