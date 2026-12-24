//! Hand: a drag moves the view.

use egui::{CursorIcon, Key, Pos2, Ui};

use super::tool::{Button, Phase, Pointer, Tool, ToolDef};
use super::{Canvas, EditWords};
use crate::places::PlaceCx;
use crate::places::kit::Icon;

pub const DEF: ToolDef = ToolDef {
    id: "hand",
    buttons: &[Button {
        id: "hand",
        icon: Icon::Hand,
        key: Key::H,
        name: |ui| craft::ui::runtime::env::Env::of(ui).words::<EditWords>().hand.as_str().to_string(),
    }],
    make: || Box::new(Hand::default()),
};

/// The Hand tool.
#[derive(Default)]
struct Hand {
    /// Where the pointer was last.
    at: Option<Pos2>,
}

impl Tool for Hand {
    fn pointer(&mut self, _: &Ui, pointer: &Pointer, canvas: &mut Canvas, _: &mut PlaceCx<'_>) {
        if let Some(at) = self.at.filter(|_| matches!(pointer.phase, Phase::Drag | Phase::Drop)) {
            canvas.eye.pull(pointer.at - at);
        }
        self.at = Some(pointer.at);
    }

    fn cursor(&self, pointer: &Pointer, _: &Canvas) -> CursorIcon {
        if pointer.phase == Phase::Drag { CursorIcon::Grabbing } else { CursorIcon::Grab }
    }
}
