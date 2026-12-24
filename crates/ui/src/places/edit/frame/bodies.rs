//! What the panels of Edit show that are its own. Each fills the room it gets, at any width from 168 points, whatever
//! tool is on and with nothing held.

use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{ScrollArea, Ui, Vec2};
use serde_json::Value;

use super::super::Edit;
use super::super::tool::{TOOLS, Tool};
use super::EditPanelWords;
use crate::places::kit;
use crate::places::tokens::gap;
use crate::places::{Place, PlaceCx, def, inset};

/// The font's letters. A press puts one on the canvas, by the tool that is on.
pub fn letters(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    let held = Arc::clone(&cx.focus.glyph);
    let note = edit.letter_note();
    if let Some(name) = edit.letters.show(ui, &cx.view, cx.ink, &held, note) {
        edit.tool(|tool, canvas| tool.pick(&name, canvas, cx));
    }
}

/// The pairs, which are Kern's whatever tool is on.
pub fn pairs(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    let Edit { tools, canvas, .. } = edit;
    if let Some(kern) = kern(tools) {
        kern.left(ui, canvas, cx);
    }
}

/// Every pair with the kerning of the held one, also Kern's.
pub fn kerning_preview(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    let Edit { tools, canvas, .. } = edit;
    if let Some(kern) = kern(tools) {
        kern.sheet(ui, canvas, cx);
    }
}

fn kern(tools: &mut [Box<dyn Tool>]) -> Option<&mut Box<dyn Tool>> {
    let at = TOOLS.iter().position(|tool| tool.id == super::super::kern::DEF.id)?;
    tools.get_mut(at)
}

/// The held letter's drawings and what stands behind it.
pub fn layers(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    super::super::layers::show(ui, &mut edit.canvas, cx);
}

/// What is wrong in the font, by the place that repairs it.
pub fn checks(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    edit.checks.show(ui, cx, false);
}

/// The styles, heights and axes of the font.
pub fn styles(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    edit.styles.show(ui, cx);
}

/// What the features of the font do in the text at hand.
pub fn features(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    let Edit { features, canvas, .. } = edit;
    features.show(ui, canvas, cx);
}

/// The page of the tool that is on.
pub fn properties(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        edit.right(ui, cx);
        ui.add_space(gap::L);
    });
}

/// A panel whose content is a place: the button that goes there.
pub fn opens(ui: &mut Ui, place: &'static str, cx: &mut PlaceCx<'_>) {
    let words = Env::of(ui).words::<EditPanelWords>();
    let Some(title) = def(place).map(|def| (def.title)(ui)) else { return };
    inset(ui, gap::L, |ui| {
        ui.add_space(gap::L);
        if kit::button(ui, &words.go_to.as_str().replace("{place}", &title), true, true).clicked() {
            cx.go(place, Value::Null);
        }
    });
}
