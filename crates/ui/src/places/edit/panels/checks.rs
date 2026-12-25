//! The panel Checks (card C1): errors and repairs. What it shows is [`crate::places::edit::checks`].

use craft::ui::runtime::env::Env;
use egui::Ui;

use super::super::Edit;
use super::super::checks::ChecksWords;
use super::super::frame::panels::{Body, PanelDef, Stands};
use crate::places::PlaceCx;
use crate::places::kit::panel::MenuRow;
use crate::shell::dock::PanelId;

pub const DEF: PanelDef = PanelDef::new("edit.checks", |w| &w.edit_checks, |w| &w.edit_checks_for, "checks", Stands::Dock, Body::Own(show))
    .replaces(&[PanelId::FontAudit])
    .menu(rows, picked)
    .dot(dot);

/// What the panel keeps from pass to pass is kept with the checks, in `Edit::checks`.
#[derive(Default)]
pub struct State {}

fn show(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    edit.checks.show(ui, cx, false);
}

fn dot(edit: &mut Edit, ui: &Ui, cx: &mut PlaceCx<'_>) -> Option<String> {
    edit.checks.dot(&Env::of(ui).words::<ChecksWords>(), ui.ctx(), cx)
}

fn rows(edit: &Edit, ui: &Ui) -> Vec<MenuRow> {
    edit.checks.menu(&Env::of(ui).words::<ChecksWords>())
}

fn picked(edit: &mut Edit, row: &'static str, cx: &mut PlaceCx<'_>) {
    edit.checks.picked(row, cx);
}
