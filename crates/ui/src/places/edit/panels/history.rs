//! The panel History (card H1): the steps back.

use egui::Ui;

use super::super::Edit;
use super::super::frame::bodies;
use super::super::frame::panels::{Body, PanelDef, Stands};
use crate::places::PlaceCx;

pub const DEF: PanelDef = PanelDef::new("edit.history", |w| &w.edit_history, |w| &w.edit_history_for, "panel-history", Stands::Dock, Body::Own(show));

/// What the panel keeps from pass to pass.
#[derive(Default)]
pub struct State {}

fn show(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    bodies::history(edit, ui, cx);
}
