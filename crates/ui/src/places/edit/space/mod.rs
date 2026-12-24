//! Space: the sides of every letter, in the weight of its line.

use egui::{Key, Ui};

use super::tool::{Button, Pointer, Tool, ToolDef};
use super::{Canvas, EditWords};
use crate::places::PlaceCx;
use crate::places::kit::Icon;

pub const DEF: ToolDef = ToolDef {
    id: "space",
    buttons: &[Button {
        id: "space",
        icon: Icon::Sides,
        key: Key::S,
        name: |ui| craft::ui::runtime::env::Env::of(ui).words::<EditWords>().space.as_str().to_string(),
    }],
    make: || Box::new(Space),
};

/// The Space tool.
struct Space;

impl Tool for Space {
    fn pointer(&mut self, _: &Ui, _: &Pointer, _: &mut Canvas, _: &mut PlaceCx<'_>) {}
}
