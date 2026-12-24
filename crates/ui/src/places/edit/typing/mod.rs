//! Text: typing in any text, and starting another one.

use egui::{Key, Ui};

use super::tool::{Button, Pointer, Tool, ToolDef};
use super::{Canvas, EditWords};
use crate::places::PlaceCx;
use crate::places::kit::Icon;

pub const DEF: ToolDef = ToolDef {
    id: "typing",
    buttons: &[Button {
        id: "text",
        icon: Icon::Type,
        key: Key::T,
        name: |ui| craft::ui::runtime::env::Env::of(ui).words::<EditWords>().text.as_str().to_string(),
    }],
    make: || Box::new(Typing),
};

/// The Text tool.
struct Typing;

impl Tool for Typing {
    fn pointer(&mut self, _: &Ui, _: &Pointer, _: &mut Canvas, _: &mut PlaceCx<'_>) {}
}
