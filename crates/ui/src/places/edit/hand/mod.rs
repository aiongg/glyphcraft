//! Hand and Zoom: a drag moves the view, a click comes nearer or goes away.

use craft::ui::runtime::env::Env;
use egui::{CursorIcon, Key, Pos2, Ui};

use super::tool::{Button, Phase, Pointer, Tool, ToolDef};
use super::{Canvas, EditWords};
use crate::places::PlaceCx;
use crate::places::kit::Icon;

/// What a click with Zoom does to the size, and one with Alt.
const NEARER: f64 = 1.4;
const AWAY: f64 = 0.7;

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

    fn cursor(&self, pointer: &Pointer, _: &Canvas) -> CursorIcon {
        match pointer.phase {
            Phase::Drag => CursorIcon::Grabbing,
            _ if self.zooms && pointer.mods.alt => CursorIcon::ZoomOut,
            _ if self.zooms => CursorIcon::ZoomIn,
            _ => CursorIcon::Grab,
        }
    }
}
