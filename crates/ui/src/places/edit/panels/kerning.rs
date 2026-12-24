//! The panel Kerning (cards K1 to K3): pairs, groups, collisions.

use egui::Ui;

use super::super::Edit;
use super::super::frame::bodies;
use super::super::frame::panels::{Body, PanelDef, Stands};
use crate::places::PlaceCx;
use crate::shell::dock::PanelId;

pub const DEF: PanelDef = PanelDef::new("edit.pairs", |w| &w.edit_pairs, |w| &w.edit_pairs_for, "kerning", Stands::Left, Body::Own(show))
    .with("kern")
    .replaces(&[PanelId::KerningWindow, PanelId::KerningPairsPreview, PanelId::KerningGroupsEditor]);

/// What the panel keeps from pass to pass.
#[derive(Default)]
pub struct State {}

fn show(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    bodies::pairs(edit, ui, cx);
}
