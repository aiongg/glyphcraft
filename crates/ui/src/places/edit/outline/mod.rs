//! Select, Pen, Pencil, shapes and Measure: the held letter open on today's canvas, inside its text (`docs/ui-canvas.md` › Drawing).

use egui::{Key, Ui};

use super::tool::{Button, Pointer, Tool, ToolDef};
use super::{Canvas, EditWords};
use crate::places::PlaceCx;
use crate::places::kit::Icon;

pub const DEF: ToolDef = ToolDef {
    id: "outline",
    buttons: &[
        Button {
            id: "select",
            icon: Icon::Select,
            key: Key::V,
            name: |ui| craft::ui::runtime::env::Env::of(ui).words::<EditWords>().select.as_str().to_string(),
        },
        Button {
            id: "pen",
            icon: Icon::Pen,
            key: Key::P,
            name: |ui| craft::ui::runtime::env::Env::of(ui).words::<EditWords>().pen.as_str().to_string(),
        },
        Button {
            id: "pencil",
            icon: Icon::Pencil,
            key: Key::N,
            name: |ui| craft::ui::runtime::env::Env::of(ui).words::<EditWords>().pencil.as_str().to_string(),
        },
        Button {
            id: "shapes",
            icon: Icon::Shapes,
            key: Key::O,
            name: |ui| craft::ui::runtime::env::Env::of(ui).words::<EditWords>().shapes.as_str().to_string(),
        },
        Button {
            id: "measure",
            icon: Icon::Ruler,
            key: Key::R,
            name: |ui| craft::ui::runtime::env::Env::of(ui).words::<EditWords>().measure.as_str().to_string(),
        },
    ],
    make: || Box::new(Outline),
};

/// The drawing tools.
struct Outline;

impl Tool for Outline {
    fn pointer(&mut self, _: &Ui, _: &Pointer, _: &mut Canvas, _: &mut PlaceCx<'_>) {}
}
