//! The panel Preview (card V1): the text small, inverted, blurred.

use egui::Ui;

use super::super::Edit;
use super::super::frame::panels::{Body, PanelDef, Stands};
use crate::places::PlaceCx;
use crate::shell::dock::PanelId;

pub const DEF: PanelDef = PanelDef::new("edit.preview", |w| &w.edit_preview, |w| &w.edit_preview_for, "preview", Stands::Dock, Body::Own(show))
    .replaces(&[PanelId::TextPreview])
    .menu(super::super::preview::rows, super::super::preview::picked);

/// What the panel keeps from pass to pass.
#[derive(Default)]
pub struct State {}

fn show(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    super::super::preview::show(edit, ui, cx);
}
