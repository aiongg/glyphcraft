//! The keys one holds or presses while a tool of the rail works, as the tools' code reads them (`crates/tools/src`): the
//! group Tools of the Keyboard Shortcuts dialog. They can be read there, not changed.

use craft::menu::shortcuts::FixedRow;
use craft::ui::runtime::env::{Env, Label};
use egui::Ui;

use super::frame::rail::SLOTS;
use super::tool::{Button, button};
use crate::places::kit::controls::shortcut;

craft::ui::words! {
    /// What the keys do.
    pub struct ToolKeyWords {
        /// The group, before the name of each tool.
        tools: "glyphcraftToolKeys.tools" = "Tools";
        add: "glyphcraftToolKeys.add" = "Add or remove";
        nodes_only: "glyphcraftToolKeys.nodesOnly" = "Nodes only";
        nudge: "glyphcraftToolKeys.move" = "Move";
        large_step: "glyphcraftToolKeys.largeStep" = "Move by the large step";
        largest_step: "glyphcraftToolKeys.largestStep" = "Move by the largest step";
        next_node: "glyphcraftToolKeys.nextNode" = "Next node";
        clean: "glyphcraftToolKeys.clean" = "Only the glyphs";
        view: "glyphcraftToolKeys.view" = "Move the view";
        in_proportion: "glyphcraftToolKeys.inProportion" = "In proportion";
        eighth_turns: "glyphcraftToolKeys.eighthTurns" = "Steps of 45°";
        quarter_turns: "glyphcraftToolKeys.quarterTurns" = "Steps of 90°";
        in_line: "glyphcraftToolKeys.inLine" = "In line, 45°";
        one_handle: "glyphcraftToolKeys.oneHandle" = "One handle";
        handle_length: "glyphcraftToolKeys.handleLength" = "Handle length";
        move_node: "glyphcraftToolKeys.moveNode" = "Move the node";
        last_node: "glyphcraftToolKeys.lastNode" = "Remove the last node";
        end_path: "glyphcraftToolKeys.endPath" = "End the path";
        corner: "glyphcraftToolKeys.corner" = "Corner";
        loose: "glyphcraftToolKeys.loose" = "Loose curve";
        line_curve: "glyphcraftToolKeys.lineCurve" = "Line then curve";
        curve_line: "glyphcraftToolKeys.curveLine" = "Curve then line";
        one_side: "glyphcraftToolKeys.oneSide" = "One side";
        whole_path: "glyphcraftToolKeys.wholePath" = "Whole stroke";
        /// The stroke moves to one side of its nodes.
        to_a_side: "glyphcraftToolKeys.toASide" = "Stroke position";
        square: "glyphcraftToolKeys.square" = "Square";
        circle: "glyphcraftToolKeys.circle" = "Circle";
        from_center: "glyphcraftToolKeys.fromCenter" = "From the center";
        no_snapping: "glyphcraftToolKeys.noSnapping" = "No snapping";
        every_master: "glyphcraftToolKeys.everyMaster" = "Every master";
        remove_segment: "glyphcraftToolKeys.removeSegment" = "Remove a segment";
        straight: "glyphcraftToolKeys.straight" = "Horizontal or vertical";
        select: "glyphcraftToolKeys.select" = "Select";
        remove_line: "glyphcraftToolKeys.removeLine" = "Remove the line";
        away: "glyphcraftToolKeys.away" = "Zoom out";
        /// The hand does it, not a key.
        drag: "glyphcraftToolKeys.drag" = "Drag";
    }
}

/// The Control key where the Mac has another one for commands.
const CONTROL: &str = "Control";
/// Goes with a drag.
const SPACE_DRAG: &str = "Space Drag";

type Row = (&'static str, fn(&ToolKeyWords) -> &Label);

/// The keys of the tool behind the button `id`; none where it reads none, or where its keys are commands of their own.
fn keys(id: &str) -> &'static [Row] {
    match id {
        "select" => &[
            ("\u{2190} \u{2192} \u{2191} \u{2193}", |w| &w.nudge),
            ("Shift \u{2190} \u{2192} \u{2191} \u{2193}", |w| &w.large_step),
            ("Ctrl \u{2190} \u{2192} \u{2191} \u{2193}", |w| &w.largest_step),
            ("Shift", |w| &w.add),
            ("Tab", |w| &w.next_node),
            ("Space", |w| &w.clean),
            (SPACE_DRAG, |w| &w.view),
        ],
        "lasso" => &[("Shift", |w| &w.add), ("Alt", |w| &w.nodes_only)],
        "convert" => &[("Shift", |w| &w.eighth_turns)],
        "pen" => &[
            ("Shift", |w| &w.in_line),
            ("Alt", |w| &w.one_handle),
            ("Ctrl", |w| &w.handle_length),
            (SPACE_DRAG, |w| &w.move_node),
            ("Backspace", |w| &w.last_node),
            ("Esc", |w| &w.end_path),
        ],
        "rapid" => &[
            ("Alt", |w| &w.corner),
            ("Ctrl Alt", |w| &w.line_curve),
            ("Backspace", |w| &w.last_node),
            ("Enter", |w| &w.end_path),
            ("Esc", |w| &w.end_path),
        ],
        "spiro" => &[
            ("Shift", |w| &w.loose),
            ("Alt", |w| &w.corner),
            ("Ctrl", |w| &w.curve_line),
            ("Ctrl Shift", |w| &w.line_curve),
            ("Backspace", |w| &w.last_node),
            ("Enter", |w| &w.end_path),
            ("Esc", |w| &w.end_path),
        ],
        "thickness" => &[("Alt", |w| &w.one_side), ("Shift", |w| &w.whole_path), ("Shift Alt", |w| &w.to_a_side)],
        "shapes" => &[("Shift", |w| &w.square), ("Alt", |w| &w.from_center), (CONTROL, |w| &w.no_snapping)],
        "oval" => &[("Shift", |w| &w.circle), ("Alt", |w| &w.from_center), (CONTROL, |w| &w.no_snapping)],
        "knife" => &[("Alt", |w| &w.every_master)],
        "eraser" => &[("Alt", |w| &w.remove_segment)],
        "rotate" => &[("Shift", |w| &w.quarter_turns)],
        "scale" => &[("Shift", |w| &w.in_proportion)],
        "measure" => &[("Shift", |w| &w.straight), (CONTROL, |w| &w.no_snapping), ("Ctrl", |w| &w.select), ("Esc", |w| &w.remove_line)],
        "note" | "hint" | "interpolate" => &[("Shift", |w| &w.add)],
        "zoom" => &[("Alt", |w| &w.away)],
        _ => &[],
    }
}

/// Whether the tool behind the button `id` draws and has keys to look up.
pub fn has(id: &str) -> bool {
    id != "select" && !keys(id).is_empty()
}

/// The rows of the dialog: the keys that choose a tool, then a heading for each tool with what its keys do. The tool
/// `first` stands before everything.
pub fn rows(ui: &Ui, first: Option<&str>) -> Vec<FixedRow> {
    let words = Env::of(ui).words::<ToolKeyWords>();
    let all: Vec<&'static Button> = SLOTS.iter().flat_map(|slot| slot.tools).filter_map(|id| button(id)).map(|(_, button)| button).collect();
    let of = |tool: &Button| -> Vec<FixedRow> {
        let group = format!("{} \u{203a} {}", words.tools.as_str(), (tool.name)(ui));
        let written = |at: &str| match at {
            CONTROL if ui.ctx().os() != egui::os::OperatingSystem::Mac => "Ctrl".to_string(),
            CONTROL => CONTROL.to_string(),
            SPACE_DRAG => format!("Space {}", words.drag.as_str()),
            _ => shortcut(ui.ctx(), at),
        };
        keys(tool.id).iter().map(|(at, does)| FixedRow::new(group.clone(), does(&words).as_str(), written(at))).collect()
    };
    let is_first = |tool: &&&Button| Some(tool.id) == first;
    let letters = all.iter().filter(|tool| tool.key.is_some());
    let mut out: Vec<FixedRow> = all.iter().filter(is_first).flat_map(|tool| of(tool)).collect();
    out.extend(letters.map(|tool| FixedRow::new(words.tools.as_str(), (tool.name)(ui), shortcut(ui.ctx(), &tool.keys()))));
    out.extend(all.iter().filter(|tool| !is_first(tool)).flat_map(|tool| of(tool)));
    out
}
