//! The keys that are no commands, for the Keyboard Shortcuts dialog, where they can be read and not changed: what one holds
//! or presses while a tool of the rail works (the group Tools, [`keys`]), and the plain keys of the screens (a group for
//! each, [`SCREENS`]). They are written as the code of the tools (`crates/tools/src`) and of the places (`Place::key`,
//! `Tool::key`) reads them; a key that changes there changes here.

use craft::menu::shortcuts::FixedRow;
use craft::ui::runtime::env::{Env, Label};
use egui::Ui;

use super::edit::frame::rail::SLOTS;
use super::edit::panels::compare;
use super::edit::tool::{Button, button};
use super::kit::controls::{key_names, shortcut};
use super::{edit, features, glyphs, proof, release, start, weights};
use crate::app::tongue::Tongue;
use crate::shell::dock::PanelWords;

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
        last_node: "glyphcraftToolKeys.lastNode" = "Delete the last node";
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
        straight: "glyphcraftToolKeys.straight" = "Horizontal or vertical";
        select: "glyphcraftToolKeys.select" = "Select";
        remove_line: "glyphcraftToolKeys.removeLine" = "Delete the line";
        away: "glyphcraftToolKeys.away" = "Zoom out";
        /// The hand does it, not a key.
        drag: "glyphcraftToolKeys.drag" = "Drag";
        new_line: "glyphcraftToolKeys.newLine" = "New line";
        /// The pair at the caret, in a line read from left to right.
        kern_closer: "glyphcraftToolKeys.kernCloser" = "Kerning: closer";
        kern_wider: "glyphcraftToolKeys.kernWider" = "Kerning: wider";
        kern_more: "glyphcraftToolKeys.kernMore" = "Kerning, larger step";
        done: "glyphcraftToolKeys.done" = "Done";
        duplicate_line: "glyphcraftToolKeys.duplicateLine" = "Duplicate the line";
        /// With the Select tool: a line has to be selected.
        duplicate_selected: "glyphcraftToolKeys.duplicateSelected" = "Duplicate the selected line";
    }
}

craft::ui::words! {
    /// What the keys of the screens do.
    pub struct ScreenKeyWords {
        find: "glyphcraftScreenKeys.find" = "Find";
        related: "glyphcraftScreenKeys.related" = "Related glyph behind";
        masters_behind: "glyphcraftScreenKeys.mastersBehind" = "Other masters behind";
        saved_behind: "glyphcraftScreenKeys.savedBehind" = "Saved version behind";
        jump: "glyphcraftScreenKeys.jump" = "Go to the glyph";
        letter: "glyphcraftScreenKeys.letter" = "Letter";
        open_or_add: "glyphcraftScreenKeys.openOrAdd" = "Open, add or edit the cell";
        several: "glyphcraftScreenKeys.several" = "Select several";
        add_glyphs: "glyphcraftScreenKeys.addGlyphs" = "Add glyphs";
        rename: "glyphcraftScreenKeys.rename" = "Rename";
        choose: "glyphcraftScreenKeys.choose" = "Select a font";
        open: "glyphcraftScreenKeys.open" = "Open";
        new_font: "glyphcraftScreenKeys.newFont" = "New font";
        open_file: "glyphcraftScreenKeys.openFile" = "Open a file";
        kern: "glyphcraftScreenKeys.kern" = "Closer or wider";
        large_step: "glyphcraftScreenKeys.largeStep" = "Larger step";
        next_pair: "glyphcraftScreenKeys.nextPair" = "Next pair";
        check_next: "glyphcraftScreenKeys.checkNext" = "Check and Next Pair";
        /// It takes the place of that glyph of the pair.
        second_member: "glyphcraftScreenKeys.secondMember" = "Next group member, second glyph";
        first_member: "glyphcraftScreenKeys.firstMember" = "Next group member, first glyph";
        no_kerning: "glyphcraftScreenKeys.noKerning" = "No kerning";
        type_value: "glyphcraftScreenKeys.typeValue" = "Type the value";
        type_pair: "glyphcraftScreenKeys.typePair" = "Type a pair";
        groups: "glyphcraftScreenKeys.groups" = "All groups";
        collisions: "glyphcraftScreenKeys.collisions" = "Collisions";
        move_side: "glyphcraftScreenKeys.moveSide" = "Move the side";
        other_side: "glyphcraftScreenKeys.otherSide" = "Other side";
        next_glyph: "glyphcraftScreenKeys.nextGlyph" = "Next glyph";
        every_master: "glyphcraftScreenKeys.everyMaster" = "Every master";
        next_row: "glyphcraftScreenKeys.nextRow" = "Next master or instance";
        master_or_glyph: "glyphcraftScreenKeys.masterOrGlyph" = "Next master or glyph";
        next_repair: "glyphcraftScreenKeys.nextRepair" = "Next problem";
        draw: "glyphcraftScreenKeys.draw" = "Draw";
        next_feature: "glyphcraftScreenKeys.nextFeature" = "Next feature or rule";
        to_rules: "glyphcraftScreenKeys.toRules" = "To the rules";
        to_features: "glyphcraftScreenKeys.toFeatures" = "Back to the features";
        new_rule: "glyphcraftScreenKeys.newRule" = "New rule";
        code: "glyphcraftScreenKeys.code" = "Code";
        type_text: "glyphcraftScreenKeys.typeText" = "Type a text";
        add_feature: "glyphcraftScreenKeys.addFeature" = "Add a feature";
        order: "glyphcraftScreenKeys.order" = "Earlier or later";
        change_rule: "glyphcraftScreenKeys.changeRule" = "Edit or keep the rule";
        remove_rule: "glyphcraftScreenKeys.removeRule" = "Delete the rule";
        next_page: "glyphcraftScreenKeys.nextPage" = "Next page";
        write_files: "glyphcraftScreenKeys.writeFiles" = "Export the files";
        next_difference: "glyphcraftScreenKeys.nextDifference" = "Next difference";
        only_other: "glyphcraftScreenKeys.onlyOther" = "Only the other font";
        take: "glyphcraftScreenKeys.take" = "Use the other version";
        open_difference: "glyphcraftScreenKeys.openDifference" = "Open what differs";
    }
}

/// The Control key where the Mac has another one for commands.
const CONTROL: &str = "Control";
/// Goes with a drag.
const SPACE_DRAG: &str = "Space Drag";
const ALT_DRAG: &str = "Alt Drag";

/// Any letter, which is typed.
const LETTER: &str = "Letter";

type Row = (&'static str, fn(&ToolKeyWords) -> &Label);
type ScreenRow = (&'static str, fn(&ScreenKeyWords) -> &Label);

/// The keys of a screen, or of a tool of Edit that works as one.
struct Screen {
    name: fn(&Ui) -> String,
    keys: &'static [ScreenRow],
}

/// The name of the tool behind the button `id`.
fn tool_name(ui: &Ui, id: &str) -> String {
    button(id).map(|(_, button)| (button.name)(ui)).unwrap_or_default()
}

/// Marks and Batch Edit are not here: Marks names its keys itself, and Batch Edit reads none.
const SCREENS: &[Screen] = &[
    Screen { name: edit::DEF.title, keys: &[("/", |w| &w.find), ("B", |w| &w.related), ("W", |w| &w.masters_behind), ("U", |w| &w.saved_behind)] },
    Screen {
        name: glyphs::DEF.title,
        keys: &[
            (LETTER, |w| &w.jump),
            ("/", |w| &w.find),
            ("Enter", |w| &w.open_or_add),
            ("Shift", |w| &w.several),
            ("+", |w| &w.add_glyphs),
            ("F2", |w| &w.rename),
        ],
    },
    Screen {
        name: start::DEF.title,
        keys: &[("\u{2191} \u{2193}", |w| &w.choose), ("Enter", |w| &w.open), ("N", |w| &w.new_font), ("O", |w| &w.open_file)],
    },
    Screen {
        name: |ui| tool_name(ui, "kern"),
        keys: &[
            ("\u{2190} \u{2192}", |w| &w.kern),
            ("Shift \u{2190} \u{2192}", |w| &w.large_step),
            ("\u{2191} \u{2193}", |w| &w.next_pair),
            ("Tab", |w| &w.second_member),
            ("Shift Tab", |w| &w.first_member),
            ("Del", |w| &w.no_kerning),
            ("=", |w| &w.type_value),
            ("Enter", |w| &w.check_next),
            ("/", |w| &w.type_pair),
            ("G", |w| &w.groups),
            ("A", |w| &w.collisions),
        ],
    },
    Screen {
        name: |ui| tool_name(ui, "space"),
        keys: &[
            ("\u{2190} \u{2192}", |w| &w.move_side),
            ("Shift \u{2190} \u{2192}", |w| &w.large_step),
            ("\u{2191} \u{2193}", |w| &w.other_side),
            ("Tab", |w| &w.next_glyph),
            ("=", |w| &w.type_value),
            (ALT_DRAG, |w| &w.every_master),
        ],
    },
    Screen {
        name: weights::DEF.title,
        keys: &[
            ("\u{2191} \u{2193}", |w| &w.next_row),
            ("\u{2190} \u{2192} \u{2191} \u{2193}", |w| &w.master_or_glyph),
            ("A", |w| &w.every_master),
            ("Tab", |w| &w.next_repair),
            ("D", |w| &w.draw),
        ],
    },
    Screen {
        name: features::DEF.title,
        keys: &[
            ("\u{2191} \u{2193}", |w| &w.next_feature),
            ("\u{2192}", |w| &w.to_rules),
            ("Esc", |w| &w.to_features),
            ("N", |w| &w.new_rule),
            ("C", |w| &w.code),
            ("T", |w| &w.type_text),
            ("A", |w| &w.add_feature),
            ("/", |w| &w.find),
            ("F2", |w| &w.rename),
            ("Alt \u{2191} \u{2193}", |w| &w.order),
            ("Enter", |w| &w.change_rule),
            ("Del", |w| &w.remove_rule),
        ],
    },
    Screen { name: proof::DEF.title, keys: &[("T", |w| &w.type_text), ("\u{2191} \u{2193}", |w| &w.next_page)] },
    Screen { name: release::DEF.title, keys: &[("Enter", |w| &w.write_files)] },
    Screen {
        name: |ui| (compare::DEF.name)(&Env::of(ui).words::<PanelWords>()).as_str().to_string(),
        keys: &[("\u{2191} \u{2193}", |w| &w.next_difference), ("Space", |w| &w.only_other), ("T", |w| &w.take), ("Enter", |w| &w.open_difference)],
    },
];

/// The keys of the tool behind the button `id`; none where it reads none, or where its keys are commands of their own.
fn keys(id: &str) -> &'static [Row] {
    match id {
        "select" => &[
            ("\u{2190} \u{2192} \u{2191} \u{2193}", |w| &w.nudge),
            ("Shift \u{2190} \u{2192} \u{2191} \u{2193}", |w| &w.large_step),
            ("Ctrl \u{2190} \u{2192} \u{2191} \u{2193}", |w| &w.largest_step),
            ("Shift", |w| &w.add),
            ("Tab", |w| &w.next_node),
            ("Ctrl D", |w| &w.duplicate_selected),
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
        "eraser" => &[("Shift", |w| &w.straight)],
        "rotate" => &[("Shift", |w| &w.quarter_turns)],
        "scale" => &[("Shift", |w| &w.in_proportion)],
        "measure" => &[("Shift", |w| &w.straight), (CONTROL, |w| &w.no_snapping), ("Ctrl", |w| &w.select), ("Esc", |w| &w.remove_line)],
        "note" => &[("Shift", |w| &w.add), ("Enter", |w| &w.new_line), ("Ctrl Enter", |w| &w.done)],
        "text" => &[
            ("Enter", |w| &w.new_line),
            ("Ctrl D", |w| &w.duplicate_line),
            ("Alt \u{2190}", |w| &w.kern_closer),
            ("Alt \u{2192}", |w| &w.kern_wider),
            ("Shift Alt \u{2190} \u{2192}", |w| &w.kern_more),
            ("Esc", |w| &w.select),
        ],
        "hint" | "interpolate" => &[("Shift", |w| &w.add)],
        "zoom" => &[("Alt", |w| &w.away)],
        _ => &[],
    }
}

/// Whether the tool behind the button `id` draws and has keys to look up.
pub fn has(id: &str) -> bool {
    !["select", "text"].contains(&id) && !keys(id).is_empty()
}

/// The rows of the dialog: the keys that choose a tool, a heading for each tool with what its keys do, then one for each
/// screen. The tool `first` stands before everything.
pub fn rows(ui: &Ui, first: Option<&str>) -> Vec<FixedRow> {
    let words = Env::of(ui).words::<ToolKeyWords>();
    let screens = Env::of(ui).words::<ScreenKeyWords>();
    let t = Tongue::of(ui);
    let written = |at: &str| match at {
        CONTROL if ui.ctx().os() != egui::os::OperatingSystem::Mac => key_names(&t, "Ctrl"),
        CONTROL => key_names(&t, CONTROL),
        SPACE_DRAG => format!("{} {}", key_names(&t, "Space"), words.drag.as_str()),
        ALT_DRAG => format!("{} {}", shortcut(ui.ctx(), "Alt"), words.drag.as_str()),
        LETTER => screens.letter.as_str().to_string(),
        _ => shortcut(ui.ctx(), at),
    };
    let all: Vec<&'static Button> = SLOTS.iter().flat_map(|slot| slot.tools).filter_map(|id| button(id)).map(|(_, button)| button).collect();
    let of = |tool: &Button| -> Vec<FixedRow> {
        let group = format!("{} \u{203a} {}", words.tools.as_str(), (tool.name)(ui));
        keys(tool.id).iter().map(|(at, does)| FixedRow::new(group.clone(), does(&words).as_str(), written(at))).collect()
    };
    let is_first = |tool: &&&Button| Some(tool.id) == first;
    let letters = all.iter().filter(|tool| tool.key.is_some());
    let mut out: Vec<FixedRow> = all.iter().filter(is_first).flat_map(|tool| of(tool)).collect();
    out.extend(letters.map(|tool| FixedRow::new(words.tools.as_str(), (tool.name)(ui), shortcut(ui.ctx(), &tool.keys()))));
    out.extend(all.iter().filter(|tool| !is_first(tool)).flat_map(|tool| of(tool)));
    for screen in SCREENS {
        let group = (screen.name)(ui);
        out.extend(screen.keys.iter().map(|(at, does)| FixedRow::new(group.clone(), does(&screens).as_str(), written(at))));
    }
    out
}
