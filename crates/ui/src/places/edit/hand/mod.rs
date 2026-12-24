//! Hand and Zoom: a drag moves the view, a click comes nearer or goes away. Their bar has the zoom and what to fit.

use craft::ui::runtime::env::Env;
use egui::{CursorIcon, Key, Pos2, Ui};

use super::eye::{Eye, ZOOM};
use super::lay::Line;
use super::tool::{Button, Phase, Pointer, Tool, ToolDef};
use super::{Canvas, EditWords, bar, letter_area};
use crate::places::PlaceCx;
use crate::places::kit::controls::shortcut;
use crate::places::kit::panel::{IconButton, Number};
use crate::places::kit::{Hint, Icon};
use crate::places::shared::turned;

craft::ui::words! {
    pub struct ZoomBarWords {
        zoom_out: "glyphcraftZoomBar.zoomOut" = "Zoom Out";
        zoom: "glyphcraftZoomBar.zoom" = "Zoom level";
        zoom_in: "glyphcraftZoomBar.zoomIn" = "Zoom In";
        fit_glyph: "glyphcraftZoomBar.fitGlyph" = "Fit Glyph";
        fit_line: "glyphcraftZoomBar.fitLine" = "Fit Line";
        fit_all: "glyphcraftZoomBar.fitAll" = "Fit All Lines";
        /// What Alt does to a click with Zoom, in the line at the bottom.
        key_away: "glyphcraftZoomBar.keyAway" = "zoom out";
    }
}

/// What a click with Zoom does to the size, and one with Alt.
const NEARER: f64 = 1.4;
const AWAY: f64 = 0.7;
/// What the two buttons do to it.
const STEPS: [f64; 2] = [0.8, 1.25];
const FIELD: f32 = 84.0;

pub const DEF: ToolDef = ToolDef {
    id: "hand",
    buttons: &[
        Button::new("hand", Icon::Hand, Key::H, |ui| Env::of(ui).words::<EditWords>().hand.as_str().to_string()),
        Button::new("zoom", Icon::Zoom, Key::Z, |ui| Env::of(ui).words::<EditWords>().zoom.as_str().to_string()),
    ],
    make: || Box::new(Hand::default()),
};

/// The Hand tool and the Zoom tool.
#[derive(Default)]
struct Hand {
    /// Where the pointer was last.
    at: Option<Pos2>,
    zooms: bool,
}

impl Tool for Hand {
    fn take(&mut self, button: &'static str, _: &mut Canvas, _: &mut PlaceCx<'_>) {
        self.zooms = button == "zoom";
    }

    fn pointer(&mut self, _: &Ui, pointer: &Pointer, canvas: &mut Canvas, _: &mut PlaceCx<'_>) {
        // The second click of a double one comes as that, and zooms again.
        if self.zooms && matches!(pointer.phase, Phase::Click | Phase::Double) {
            canvas.eye.grow(if pointer.mods.alt { AWAY } else { NEARER }, pointer.at);
        }
        if let Some(at) = self.at.filter(|_| matches!(pointer.phase, Phase::Drag | Phase::Drop)) {
            canvas.eye.pull(pointer.at - at);
        }
        self.at = Some(pointer.at);
    }

    fn options(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<ZoomBarWords>();
        let about = canvas.zoom_at();
        let before = canvas.eye;
        let [out, near] = STEPS;
        if bar::icon(ui, IconButton::new(Icon::ZoomOut, words.zoom_out.as_str()).key("Ctrl \u{2212}")) {
            canvas.eye.grow(out, about);
        }
        let now = canvas.eye.zoom * 100.0;
        let field = Number::new(words.zoom.as_str(), Some(now)).unit("%").decimals(0).range(*ZOOM.start() * 100.0..=*ZOOM.end() * 100.0);
        let turn = bar::number(ui, field.common(&[25.0, 50.0, 100.0, 200.0, 400.0]), FIELD);
        if let Some(to) = turn.and_then(|turn| turned::value(ui, cx.slot.with("zoom of the bar"), now, turn)) {
            canvas.eye.grow(to / now, about);
        }
        if bar::icon(ui, IconButton::new(Icon::Zoom, words.zoom_in.as_str()).key("Ctrl +")) {
            canvas.eye.grow(near, about);
        }
        bar::line(ui);
        let [glyph, line, all] = fits(canvas);
        for (sign, name, key, eye) in [
            (Icon::FitGlyph, words.fit_glyph.as_str(), "Ctrl 0", glyph),
            (Icon::FitLine, words.fit_line.as_str(), "", line),
            (Icon::FitAll, words.fit_all.as_str(), "", all),
        ] {
            if bar::icon(ui, IconButton::new(sign, name).key(key).off(eye.is_none()))
                && let Some(eye) = eye
            {
                canvas.eye = eye;
            }
        }
        if canvas.eye != before {
            ui.ctx().request_repaint();
        }
    }

    fn keys(&self, ui: &Ui, _: &Canvas, _: &PlaceCx<'_>) -> Vec<Hint> {
        if !self.zooms {
            return Vec::new();
        }
        vec![Hint::new(shortcut(ui.ctx(), "Alt"), Env::of(ui).words::<ZoomBarWords>().key_away.as_str())]
    }

    fn cursor(&self, pointer: &Pointer, _: &Canvas) -> CursorIcon {
        match pointer.phase {
            Phase::Drag => CursorIcon::Grabbing,
            _ if self.zooms && pointer.mods.alt => CursorIcon::ZoomOut,
            _ if self.zooms => CursorIcon::ZoomIn,
            _ => CursorIcon::Grab,
        }
    }
}

/// The views in which the held letter, the line one works in and all lines fill the paper.
fn fits(canvas: &Canvas) -> [Option<Eye>; 3] {
    let lines = &canvas.laid.lines;
    let held = canvas.held();
    let glyph = held.and_then(|(line, letter)| canvas.filled(letter_area(line, letter), f64::INFINITY));
    let used = held.map(|(line, _)| line).or_else(|| lines.iter().find(|line| Some(line.text) == canvas.in_use())).or_else(|| lines.first());
    let line = used.and_then(|line| canvas.filled(line.area(), f64::INFINITY));
    let all = lines.iter().map(Line::area).reduce(|a, b| a.union(b)).and_then(|area| canvas.filled(area, 1.0));
    [glyph, line, all]
}
