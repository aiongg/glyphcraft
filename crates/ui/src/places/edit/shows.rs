//! The eye in the options bar: what shows on the canvas. Each check is a command of the View menu, whose row has the same
//! name while Edit's window shows.

use craft::ui::runtime::env::{Env, Label};
use egui::Ui;
use serde_json::json;

use super::bar::shown;
use crate::places::PlaceCx;
use crate::places::kit::Icon;
use crate::places::kit::panel::{IconButton, check, popover};
use crate::places::tokens::{Look, part};

craft::ui::words! {
    /// What shows on the canvas.
    pub struct ShowWords {
        title: "glyphcraftEditShows.title" = "Show on Canvas";
        points: "glyphcraftEditShows.points" = "Nodes";
        /// An arrowhead on every segment, in the direction of its path.
        direction: "glyphcraftEditShows.direction" = "Path direction";
        indexes: "glyphcraftEditShows.indexes" = "Node numbers";
        guides: "glyphcraftEditShows.guides" = "Guides";
        rulers: "glyphcraftEditShows.rulers" = "Rulers";
        anchors: "glyphcraftEditShows.anchors" = "Anchors";
        /// Every mark that can stand at the chosen anchor.
        all_marks: "glyphcraftEditShows.allMarks" = "Mark cloud";
        hints: "glyphcraftEditShows.hints" = "Hints";
        /// The comb on the curves.
        curvature: "glyphcraftEditShows.curvature" = "Curvature";
        /// The lines between the handles of a curve.
        tension_lines: "glyphcraftEditShows.tensionLines" = "Tension lines";
        /// The tension of a curve in percent.
        tension: "glyphcraftEditShows.tension" = "Tension";
        fill: "glyphcraftEditShows.fill" = "Fill";
        notes: "glyphcraftEditShows.notes" = "Notes";
        heights: "glyphcraftEditShows.heights" = "Height lines";
        alignment_zones: "glyphcraftEditShows.alignmentZones" = "Alignment zones";
        /// The command that fits the held letter, and after that all texts, into the canvas.
        zoom_letter: "glyphcraftEditShows.zoomLetter" = "Zoom to glyph";
        /// The sides and the width under the letter.
        numbers: "glyphcraftEditShows.numbers" = "Sides and width";
    }
}

/// A name and the command that switches it.
struct Named {
    name: fn(&ShowWords) -> &Label,
    command: &'static str,
}

const fn named(name: fn(&ShowWords) -> &Label, command: &'static str) -> Named {
    Named { name, command }
}

/// The checks, group by group. In the menu the first one stands under Nodes, beside the points of the background, and has a
/// name of its own.
const POINTS: Named = named(|w| &w.points, "view.showNodesInForeground");
const GROUPS: [&[Named]; 3] = [
    &[POINTS, named(|w| &w.direction, "view.showPathDirection"), named(|w| &w.indexes, "view.showIndexes")],
    &[
        named(|w| &w.anchors, "view.showAnchors"),
        named(|w| &w.all_marks, "view.showMarkCloud"),
        named(|w| &w.guides, "view.showGuides"),
        named(|w| &w.rulers, "view.showRulers"),
        named(|w| &w.heights, "view.showMetrics"),
        named(|w| &w.alignment_zones, "view.showAlignmentZones"),
        named(|w| &w.hints, "view.showHints"),
        named(|w| &w.notes, "view.showAnnotations"),
    ],
    &[named(|w| &w.curvature, "view.showCurvature"), named(|w| &w.tension_lines, "view.showTunniLines"), named(|w| &w.fill, "view.fillPreview")],
];

/// What only the menu has.
const MENU: [Named; 2] = [named(|w| &w.numbers, "view.showInfo"), named(|w| &w.tension, "view.showCurveTension")];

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
    let row = GROUPS.into_iter().flatten().chain(&MENU).find(|row| row.command == command && command != POINTS.command)?;
    Some((row.name)(words).as_str().to_string())
}

/// The width of the checks.
const WIDTH: f32 = 190.0;

/// The button and its checks, which stay open until one presses elsewhere or Escape.
pub fn eye(ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    let words = Env::of(ui).words::<ShowWords>();
    let button = IconButton::new(Icon::Seen, words.title.as_str()).flies().next(ui, part::icon());
    let pressed = popover(ui, &button, words.title.as_str(), WIDTH, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut pressed = None;
        for (nth, group) in GROUPS.into_iter().enumerate() {
            if nth > 0 {
                let rect = ui.allocate_space(egui::vec2(ui.available_width(), part::M)).1;
                ui.painter().hline(rect.x_range(), rect.center().y, Look::of(ui).rule());
            }
            for row in group {
                pressed = check(ui, (row.name)(&words).as_str(), Some(shown(cx, row.command)), false).map(|on| (row.command, on)).or(pressed);
            }
        }
        pressed
    });
    if let Some((command, on)) = pressed.flatten() {
        // The numbers of points have five kinds, which turn together when none is named.
        cx.run(command, if command == "view.showIndexes" { json!({}) } else { json!({ "on": on }) });
    }
}
