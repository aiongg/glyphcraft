//! What one can have on the paper with the letter, and changing every weight together: their buttons in the options row,
//! and their keys.

use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Key, Ui, vec2};
use serde_json::json;

use super::pane::choose_picture;
use super::{Draw, DrawWords};
use crate::app::catalog::SELECT_TOOL;
use crate::places::kit::{self, Icon};
use crate::places::tokens::{Look, gap, size};
use crate::places::{PlaceCx, Press};

const SELECT: &str = "select";
/// The Select tool that moves the points of every weight.
const SELECT_EVERY: &str = "selectAllLayers";

/// What one can have on the paper with the letter, each by a button and a key.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Peek {
    Stems,
    Related,
    Weights,
    Saved,
    Picture,
}

const PEEKS: [Peek; 5] = [Peek::Stems, Peek::Related, Peek::Weights, Peek::Saved, Peek::Picture];

impl Peek {
    fn icon(self) -> Icon {
        match self {
            Peek::Stems => Icon::Stems,
            Peek::Related => Icon::Behind,
            Peek::Weights => Icon::Weights,
            Peek::Saved => Icon::Opened,
            Peek::Picture => Icon::Picture,
        }
    }

    fn key(self) -> Key {
        match self {
            Peek::Stems => Key::M,
            Peek::Related => Key::B,
            Peek::Weights => Key::W,
            Peek::Saved => Key::U,
            Peek::Picture => Key::I,
        }
    }

    fn name(self, words: &DrawWords) -> &str {
        match self {
            Peek::Stems => words.stems.as_str(),
            Peek::Related => words.behind.as_str(),
            Peek::Weights => words.weights.as_str(),
            Peek::Saved => words.was_saved.as_str(),
            Peek::Picture => words.under.as_str(),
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

/// The layer the canvas edits, and whether it has a picture.
fn edited(cx: &mut PlaceCx<'_>) -> Option<(String, bool)> {
    let glyph = cx.old_window().models.canvas.glyph.as_ref()?;
    Some((glyph.layer.id.clone(), glyph.layer.info.image.is_some()))
}

/// Whether more than one weight is drawn, so that a change can go to all of them.
fn several(cx: &PlaceCx<'_>) -> bool {
    cx.view.doc.weights.iter().filter(|w| w.drawn.is_some()).count() > 1
}

/// Changes go to every weight together, or to the one that is held.
pub(in crate::places) fn change_every(cx: &mut PlaceCx<'_>) {
    let view = &cx.old_window().view;
    let (every, tool) = (!view.display.match_when_editing, view.tool);
    cx.run("edit.toggleMatchWhenEditing", json!({ "on": every }));
    if selects(tool) {
        cx.run(SELECT_TOOL, json!({ "tool": select_tool(every) }));
    }
}

impl Draw {
    /// Whether `peek` is on. The picture is on while the letter has one and it shows.
    fn shows(&self, peek: Peek, cx: &mut PlaceCx<'_>) -> bool {
        match peek {
            Peek::Stems => self.stems,
            Peek::Related => self.behind.letter.is_some(),
            Peek::Weights => self.behind.weights,
            Peek::Saved => self.behind.saved,
            Peek::Picture => self.behind.picture && edited(cx).is_some_and(|(_, image)| image),
        }
    }

    /// Turns `peek` on or off, or says why there is nothing to show.
    fn peek(&mut self, peek: Peek, cx: &mut PlaceCx<'_>, words: &DrawWords) {
        match peek {
            Peek::Stems => self.stems = !self.stems,
            Peek::Related => {
                self.behind.letter = if self.behind.letter.is_some() { None } else { Self::kin(cx).first().cloned() };
                if self.behind.letter.is_none() && Self::kin(cx).is_empty() {
                    cx.say(words.no_related.as_str());
                }
            }
            Peek::Weights => self.behind.weights = !self.behind.weights,
            Peek::Saved => {
                let held = Arc::clone(&cx.focus.glyph);
                let now = cx.view.doc.font.glyph(&held).cloned();
                let was = cx.saved_font().and_then(|saved| saved.glyph(&held).cloned());
                let differs = now.zip(was).is_some_and(|(now, was)| !Arc::ptr_eq(&now, &was));
                self.behind.saved = differs && !self.behind.saved;
                if !differs {
                    cx.say(words.same_as_saved.as_str());
                }
            }
            Peek::Picture => match edited(cx) {
                Some((_, true)) => self.behind.picture = !self.behind.picture,
                Some((layer, false)) => choose_picture(cx, &layer),
                None => {}
            },
        }
    }

    /// The keys of the row. `true` when `key` is one of them.
    pub(super) fn bar_key(&mut self, ui: &Ui, key: Key, cx: &mut PlaceCx<'_>) -> bool {
        if let Some(peek) = PEEKS.into_iter().find(|p| p.key() == key) {
            self.peek(peek, cx, &Env::of(ui).words::<DrawWords>());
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

    /// What one can have on the paper with the letter, and changing every weight together.
    pub fn peeks(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<DrawWords>();
        for peek in PEEKS {
            let on = self.shows(peek, cx);
            if kit::icon_button(ui, peek.icon(), peek.name(&words), peek.key().name(), Some(on), true).clicked() {
                self.peek(peek, cx, &words);
            }
        }
        if several(cx) {
            parting(ui, Look::of(ui));
            let every = cx.old_window().view.display.match_when_editing;
            if kit::icon_button(ui, Icon::Chain, words.every.as_str(), "Ctrl Shift E", Some(every), true).clicked() {
                change_every(cx);
            }
        }
    }
}

/// The line between two groups of buttons.
fn parting(ui: &mut Ui, look: &Look) {
    let rect = ui.allocate_space(vec2(2.0 * gap::M + 1.0, size::control())).1;
    ui.painter().vline(rect.center().x, rect.y_range(), look.rule());
}
