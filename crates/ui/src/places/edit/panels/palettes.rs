//! The panel Palettes (card C2): the colors of a color font.

use egui::Ui;

use super::super::Edit;
use super::super::frame::panels::{Body, PanelDef, Stands};
use crate::places::PlaceCx;

pub const DEF: PanelDef = PanelDef::new("edit.palettes", |w| &w.edit_palettes, |w| &w.edit_palettes_for, "swatches", Stands::Dock, Body::Own(show));

/// What the panel keeps from pass to pass.
#[derive(Default)]
pub struct State {}

fn show(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    let _ = (edit, ui, cx);
}
