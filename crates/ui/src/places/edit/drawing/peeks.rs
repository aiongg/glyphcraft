//! What one can have on the paper with the letter, and changing every weight together, with their keys.

use craft::ui::runtime::env::Env;
use egui::{Key, Ui};
use serde_json::json;

use super::{Draw, DrawWords};
use crate::app::catalog::SELECT_TOOL;
use crate::places::edit::layers::Layers;
use crate::places::{PlaceCx, Press};

const SELECT: &str = "select";
/// The Select tool that moves the points of every weight.
const SELECT_EVERY: &str = "selectAllLayers";

/// What one can have on the paper with the letter, each by a key. All but the stems are rows of Layers.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Peek {
    Stems,
    Related,
    Weights,
    Saved,
}

const PEEKS: [Peek; 4] = [Peek::Stems, Peek::Related, Peek::Weights, Peek::Saved];

impl Peek {
    fn key(self) -> Key {
        match self {
            Peek::Stems => Key::M,
            Peek::Related => Key::B,
            Peek::Weights => Key::W,
            Peek::Saved => Key::U,
        }
    }
}

/// Whether `tool` selects.
pub fn selects(tool: &str) -> bool {
    [SELECT, SELECT_EVERY, "lasso"].contains(&tool)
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
    /// Turns `peek` on or off, or says why there is nothing to show.
    fn peek(&mut self, ui: &Ui, peek: Peek, layers: &mut Layers, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<DrawWords>();
        let (shown, nothing) = match peek {
            Peek::Stems => {
                self.stems = !self.stems;
                return;
            }
            Peek::Related => (layers.switch_related(ui, cx), &words.no_related),
            Peek::Weights => (layers.switch_styles(ui, cx), &words.no_styles),
            Peek::Saved => (layers.switch_saved(ui, cx), &words.same_as_saved),
        };
        if !shown {
            cx.say(nothing.as_str());
        }
    }

    /// `true` when `key` is one of them.
    pub(super) fn bar_key(&mut self, ui: &Ui, key: Key, layers: &mut Layers, cx: &mut PlaceCx<'_>) -> bool {
        if let Some(peek) = PEEKS.into_iter().find(|p| p.key() == key) {
            self.peek(ui, peek, layers, cx);
            return true;
        }
        false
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
