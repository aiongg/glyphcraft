//! The panel Checks (card C1): errors and repairs.

use egui::Ui;

use super::super::Edit;
use super::super::frame::bodies;
use super::super::frame::panels::{Body, PanelDef, Stands};
use crate::places::PlaceCx;
use crate::shell::dock::PanelId;

pub const DEF: PanelDef =
    PanelDef::new("edit.checks", |w| &w.edit_checks, |w| &w.edit_checks_for, "checks", Stands::Dock, Body::Own(show)).replaces(&[PanelId::FontAudit]);

/// What the panel keeps from pass to pass.
#[derive(Default)]
pub struct State {}

fn show(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    bodies::checks(edit, ui, cx);
}
