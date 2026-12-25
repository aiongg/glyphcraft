//! What one can have on the paper with the letter, and changing every weight together.

use egui::{Key, Ui};
use serde_json::json;

use super::Draw;
use crate::app::catalog::SELECT_TOOL;
use crate::places::edit::layers::{Layers, Peek};
use crate::places::{PlaceCx, Press};

const SELECT: &str = "select";
/// The Select tool that moves the points of every weight.
const SELECT_EVERY: &str = "selectAllLayers";

/// Whether `tool` selects.
pub fn selects(tool: &str) -> bool {
    [SELECT, SELECT_EVERY, "lasso"].contains(&tool)
}

/// Whether `tool` is Select, for one weight or for all.
pub fn is_select(tool: &str) -> bool {
    [SELECT, SELECT_EVERY].contains(&tool)
}

/// The Select tool to use while a change goes to every weight, or to one.
pub fn select_tool(every: bool) -> &'static str {
    if every { SELECT_EVERY } else { SELECT }
}

/// Whether more than one weight is drawn, so that a change can go to all of them.
pub fn several(cx: &PlaceCx<'_>) -> bool {
    cx.view.doc.weights.iter().filter(|w| w.drawn.is_some()).count() > 1
}

/// Changes go to every weight together, or to the one that is held.
pub fn change_every(cx: &mut PlaceCx<'_>) {
    let view = &cx.old_window().view;
    let (every, tool) = (!view.display.match_when_editing, view.tool);
    cx.run("edit.toggleMatchWhenEditing", json!({ "on": every }));
    if selects(tool) {
        cx.run(SELECT_TOOL, json!({ "tool": select_tool(every) }));
    }
}

impl Draw {
    /// M shows the stems, and the keys of [`Peek`] what stands behind the glyph. `true` when `key` is one of them.
    pub(super) fn bar_key(&mut self, ui: &Ui, key: Key, layers: &mut Layers) -> bool {
        if key == Key::M {
            self.stems = !self.stems;
            return true;
        }
        let Some(peek) = Peek::of_key(key) else { return false };
        layers.want(peek);
        ui.ctx().request_repaint();
        true
    }

    /// Cmd+Shift+E, Ctrl+Shift+E off the Mac: a change goes to every weight, or to one.
    pub(super) fn every_key(&self, press: Press, cx: &mut PlaceCx<'_>) -> bool {
        let takes = press.key == Key::E && press.mods.command && press.mods.shift && !press.mods.alt && !press.repeat && several(cx);
        if takes {
            change_every(cx);
        }
        takes
    }
}
