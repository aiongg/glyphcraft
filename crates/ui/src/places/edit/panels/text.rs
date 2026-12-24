//! The panel Text (card X1): words and sample texts for the canvas.

use egui::Ui;

use super::super::Edit;
use super::super::frame::panels::{Body, PanelDef, Stands};
use crate::places::PlaceCx;

pub const DEF: PanelDef = PanelDef::new("edit.text", |w| &w.edit_text, |w| &w.edit_text_for, "tool-type", Stands::Dock, Body::Own(show))
    .menu(super::super::words::menu_rows, super::super::words::picked);

/// What the panel keeps from pass to pass.
#[derive(Default)]
pub struct State {}

fn show(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    super::super::words::show(edit, ui, cx);
}
