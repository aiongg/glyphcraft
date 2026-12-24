//! What the panels of Edit show that are its own. Each fills the room it gets, at any width from 168 points, whatever
//! tool is on and with nothing held.

use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{ScrollArea, Ui, Vec2};
use serde_json::{Value, json};

use super::super::Edit;
use super::super::tool::TOOLS;
use super::EditPanelWords;
use super::panels::PanelDef;
use crate::places::kit;
use crate::places::tokens::{Look, font, gap, size};
use crate::places::{Place, PlaceCx, def, inset};
use crate::shell::dock::PanelWords;

/// Most steps the history lists in each direction.
const STEPS: usize = 200;

/// The font's letters. A press puts one on the canvas, by the tool that is on.
pub fn letters(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    let held = Arc::clone(&cx.focus.glyph);
    if let Some(name) = edit.letters.show(ui, &cx.view, cx.ink, &held, None) {
        edit.tool(|tool, canvas| tool.bring(&name, canvas, cx));
    }
}

/// The pairs, which are Kern's whatever tool is on.
pub fn pairs(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    let Some(at) = TOOLS.iter().position(|tool| tool.id == super::super::kern::DEF.id) else { return };
    let Edit { tools, canvas, .. } = edit;
    if let Some(kern) = tools.get_mut(at) {
        kern.left(ui, canvas, cx);
    }
}

/// The held letter's drawings and what stands behind it.
pub fn layers(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    super::super::layers::show(ui, &mut edit.canvas, cx);
}

/// The page of the tool that is on.
pub fn properties(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        edit.right(ui, cx);
        ui.add_space(gap::L);
    });
}

/// The undo steps of the font, the newest first; a press goes back behind the step above it, or forward to it.
pub fn history(_: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    let words = Env::of(ui).words::<EditPanelWords>();
    let (undo, redo) = match cx.old_window().session.active() {
        Some(doc) => {
            let labels = |steps: &[glyphcraft_engine::HistoryEntry]| -> Vec<Arc<str>> {
                steps.iter().rev().take(STEPS).map(|step| Arc::clone(&step.label)).collect()
            };
            (labels(&doc.history.undo), labels(&doc.history.redo))
        }
        None => return,
    };
    let mut go: Option<(&'static str, usize)> = None;
    ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        inset(ui, gap::S, |ui| {
            ui.add_space(gap::S);
            // `redo` comes with the next one first; the one furthest ahead stands at the top.
            for (n, label) in redo.iter().enumerate().rev() {
                if ui.push_id(("redo", n), |ui| kit::row(ui, None, label, words.undone.as_str(), false).clicked()).inner {
                    go = Some(("edit.redo", n + 1));
                }
            }
            for (n, label) in undo.iter().enumerate() {
                if ui.push_id(("undo", n), |ui| kit::row(ui, None, label, "", n == 0).clicked()).inner && n > 0 {
                    go = Some(("edit.undo", n));
                }
            }
            let opened = ui.push_id("opened", |ui| kit::row(ui, None, words.opened.as_str(), "", undo.is_empty()).clicked()).inner;
            if opened && !undo.is_empty() {
                go = Some(("edit.undo", undo.len()));
            }
            ui.add_space(gap::L);
        });
    });
    if let Some((id, steps)) = go {
        cx.run(id, json!({ "steps": steps }));
    }
}

/// A panel whose content is a place: what it is for, and the button that goes there.
pub fn opens(ui: &mut Ui, panel: &PanelDef, place: &'static str, cx: &mut PlaceCx<'_>) {
    let words = Env::of(ui).words::<EditPanelWords>();
    let Some(title) = def(place).map(|def| (def.title)(ui)) else { return };
    inset(ui, gap::L, |ui| {
        ui.add_space(gap::L);
        let look = Look::of(ui);
        let galley = ui.painter().layout(
            (panel.purpose)(&Env::of(ui).words::<PanelWords>()).as_str().to_string(),
            font(size::TEXT),
            look.quiet,
            ui.available_width().max(40.0),
        );
        let rect = ui.allocate_exact_size(galley.size(), egui::Sense::hover()).0;
        ui.painter().galley(rect.min, galley, look.quiet);
        ui.add_space(gap::M);
        if kit::button(ui, &words.go_to.as_str().replace("{place}", &title), true, true).clicked() {
            cx.go(place, Value::Null);
        }
    });
}
