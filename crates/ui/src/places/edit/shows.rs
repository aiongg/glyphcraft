//! The eye in the options row: what shows on the canvas. Each switch is a command of the View menu, whose row has the same
//! name while Edit's window shows.

use craft::ui::contract::{Bind, ShowContainer as _};
use craft::ui::popover::Popover;
use craft::ui::runtime::env::{Env, Label};
use egui::{Key, Modifiers, Ui, vec2};
use glyphcraft_engine::view_state::switch_key;
use serde_json::json;

use crate::places::PlaceCx;
use crate::places::kit::{self, Icon};

craft::ui::words! {
    /// What shows on the canvas.
    pub struct ShowWords {
        title: "glyphcraftEditShows.title" = "Show on canvas";
        points: "glyphcraftEditShows.points" = "Points";
        indexes: "glyphcraftEditShows.indexes" = "Point numbers";
        guides: "glyphcraftEditShows.guides" = "Guides";
        anchors: "glyphcraftEditShows.anchors" = "Mark places";
        /// Every mark that can stand at the chosen mark place.
        all_marks: "glyphcraftEditShows.allMarks" = "All marks there";
        hints: "glyphcraftEditShows.hints" = "Hints";
        /// The comb on the curves.
        curvature: "glyphcraftEditShows.curvature" = "Curvature";
        /// The lines between the handles of a curve.
        tension_lines: "glyphcraftEditShows.tensionLines" = "Tension lines";
        /// The tension of a curve in percent.
        tension: "glyphcraftEditShows.tension" = "Tension";
        /// Places near what is dragged at which it would stand well.
        suggestions: "glyphcraftEditShows.suggestions" = "Suggestions";
        notes: "glyphcraftEditShows.notes" = "Notes";
        heights: "glyphcraftEditShows.heights" = "Height lines";
        /// The command that fits the held letter, and after that all texts, into the canvas.
        zoom_letter: "glyphcraftEditShows.zoomLetter" = "Zoom to letter";
        /// The sides and the width under the letter.
        numbers: "glyphcraftEditShows.numbers" = "Sides and width";
    }
}

/// A row: its name, the commands it switches together, and whether their row in the menu has that name.
struct Shown {
    name: fn(&ShowWords) -> &Label,
    commands: &'static [&'static str],
    menu: bool,
}

const fn shown(name: fn(&ShowWords) -> &Label, commands: &'static [&'static str]) -> Shown {
    Shown { name, commands, menu: true }
}

const ROWS: &[Shown] = &[
    // In the menu it stands under Nodes, beside the points of the background.
    Shown { name: |w| &w.points, commands: &["view.showNodesInForeground"], menu: false },
    shown(|w| &w.indexes, &["view.showIndexes"]),
    shown(|w| &w.guides, &["view.showGuides"]),
    shown(|w| &w.anchors, &["view.showAnchors"]),
    shown(|w| &w.all_marks, &["view.showMarkCloud"]),
    shown(|w| &w.heights, &["view.showMetrics"]),
    shown(|w| &w.numbers, &["view.showInfo"]),
    shown(|w| &w.hints, &["view.showHints"]),
    shown(|w| &w.curvature, &["view.showCurvature"]),
    shown(|w| &w.tension, &["view.showCurveTension"]),
    shown(|w| &w.tension_lines, &["view.showTunniLines"]),
    // Each has a row of its own in the menu.
    Shown {
        name: |w| &w.suggestions,
        commands: &["view.suggestHandles", "view.suggestLines", "view.suggestDistance", "view.suggestStems"],
        menu: false,
    },
    shown(|w| &w.notes, &["view.showAnnotations"]),
];

/// Rows of the menus that do nothing in the window with places: the tabs of the window with panels, and switches nothing
/// there reads. Their commands run all the same.
pub const IDLE_ROWS: &[&str] = &[
    "view.showMetricsNames",
    "view.showDetailsAcrossGlyphs",
    "view.setSpacingCutOff",
    "view.setPreferredSuffix",
    "view.newTab",
    "view.closeTab",
    "view.closeOtherTabs",
    "view.showNextTab",
    "view.showPreviousTab",
];

/// The name of the row of `command` in the menu, when it is one of these.
pub fn menu_name(words: &ShowWords, command: &str) -> Option<String> {
    if command == "view.zoomToActiveLayer" {
        return Some(words.zoom_letter.as_str().to_string());
    }
    let row = ROWS.iter().find(|row| row.menu && row.commands.contains(&command))?;
    Some((row.name)(words).as_str().to_string())
}

/// The width of the switches.
const WIDTH: f32 = 200.0;

/// The button and, while `open`, its switches, which stay until one presses elsewhere, Escape or the key of a tool.
pub fn eye(ui: &mut Ui, open: &mut bool, cx: &mut PlaceCx<'_>) {
    let words = Env::of(ui).words::<ShowWords>();
    let button = kit::icon_button(ui, Icon::Seen, words.title.as_str(), "", Some(*open), true);
    if button.clicked() {
        *open = !*open;
    }
    // The keyboard may be the canvas's, where the popover hears no Escape: it is taken here, before the canvas shows.
    if *open && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        *open = false;
    }
    if !*open {
        return;
    }
    let switches = *cx.old_window().session.view_switches();
    let is_on = |command: &&str| switch_key(command).and_then(|key| switches.get(key)).unwrap_or(false);
    let pressed = Popover::new(words.title.clone(), Bind::bound(open)).opened_by(&button).show(ui, |ui, _| {
        ui.set_width(WIDTH);
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let mut pressed = None;
        for row in ROWS {
            let on = row.commands.iter().any(is_on);
            if kit::switch(ui, (row.name)(&words).as_str(), on) {
                pressed = Some((row, !on));
            }
        }
        pressed
    });
    if let Some((row, on)) = pressed.inner.flatten() {
        for command in row.commands {
            // The numbers of points have five kinds, which turn together when none is named.
            let params = if *command == "view.showIndexes" { json!({}) } else { json!({ "on": on }) };
            cx.run(command, params);
        }
    }
}
