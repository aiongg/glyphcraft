//! The panel Kerning (cards K1 to K3): pairs, groups, collisions. What it shows is the Kerning tool's ([`kern::panel`]),
//! whatever tool is on.

use egui::Ui;

use super::super::frame::bodies;
use super::super::frame::panels::{Body, PanelDef, Stands};
use super::super::{Edit, kern};
use crate::places::PlaceCx;
use crate::shell::dock::PanelId;

pub const DEF: PanelDef = PanelDef::new("edit.pairs", |w| &w.edit_pairs, |w| &w.edit_pairs_for, "kerning", Stands::Left, Body::Own(show))
    .with("kern")
    .replaces(&[PanelId::KerningWindow, PanelId::KerningPairsPreview, PanelId::KerningGroupsEditor])
    .menu(|_, ui| kern::panel::rows(ui), picked);

/// What the panel keeps from pass to pass: the tool has it.
#[derive(Default)]
pub struct State {}

fn show(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    let Edit { tools, canvas, .. } = edit;
    if let Some(kern) = bodies::kern(tools) {
        kern.panel(ui, canvas, cx);
    }
    edit.hold_listed_pair(cx);
}

fn picked(edit: &mut Edit, row: &'static str, _: &mut PlaceCx<'_>) {
    if let Some(kern) = bodies::kern(&mut edit.tools) {
        kern.pick_row(row);
    }
}
