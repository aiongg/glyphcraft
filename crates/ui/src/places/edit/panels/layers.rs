//! The panel Layers (cards L1 to L7): drawings, versions and the background of the glyph.

use egui::Ui;

use super::super::Edit;
use super::super::frame::bodies;
use super::super::frame::panels::{Body, PanelDef, Stands};
use super::super::layers;
use crate::places::PlaceCx;
use crate::shell::dock::PanelId;

pub const DEF: PanelDef = PanelDef::new("edit.layers", |w| &w.edit_layers, |w| &w.edit_layers_for, "shapes", Stands::Right, Body::Own(show))
    .replaces(&[PanelId::Layers, PanelId::ShapeOrder, PanelId::ReferenceFont])
    .menu(layers::menu_rows, layers::menu_picked);

/// What the panel keeps from pass to pass.
#[derive(Default)]
pub struct State {}

fn show(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    bodies::layers(edit, ui, cx);
}
