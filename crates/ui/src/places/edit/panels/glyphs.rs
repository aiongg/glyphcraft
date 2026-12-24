//! The panel Glyphs (card G1): finds glyphs and puts them into the text.

use egui::Ui;

use super::super::Edit;
use super::super::frame::bodies;
use super::super::frame::panels::{Body, PanelDef, Stands};
use crate::places::PlaceCx;
use crate::shell::dock::PanelId;

pub const DEF: PanelDef = PanelDef::new("edit.letters", |w| &w.edit_letters, |w| &w.edit_letters_for, "view-grid", Stands::Left, Body::Own(show))
    .replaces(&[PanelId::Sidebar]);

/// What the panel keeps from pass to pass.
#[derive(Default)]
pub struct State {}

fn show(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    bodies::letters(edit, ui, cx);
}
