//! Kern: the gap between any two letters, in the weight of its line.

use egui::{Key, Ui};

use super::tool::{Button, Pointer, Tool, ToolDef};
use super::{Canvas, EditWords};
use crate::places::PlaceCx;
use crate::places::kit::Icon;

pub const DEF: ToolDef = ToolDef {
    id: "kern",
    buttons: &[Button {
        id: "kern",
        icon: Icon::Kerning,
        key: Key::K,
        name: |ui| craft::ui::runtime::env::Env::of(ui).words::<EditWords>().kern.as_str().to_string(),
    }],
    make: || Box::new(Kern),
};

/// The Kern tool.
struct Kern;

impl Tool for Kern {
    fn pointer(&mut self, _: &Ui, _: &Pointer, _: &mut Canvas, _: &mut PlaceCx<'_>) {}
}
