//! The new window: places (Glyphs, Draw, Space, Kern …) in one frame (`docs/ui-places.md`).
//!
//! | Module | Holds |
//! |---|---|
//! | [`tokens`] | every colour, distance and size |
//! | [`theme`] | the same values as a craft theme, for craft's fields, menus and dialogs |
//! | [`kit`] | the controls places are made of |
//! | [`shared`] | the font as places read it, lines of letters, their drawing, the list of letters |
//! | [`frame`] | the window around the places: top bar, panes, row of weights, keys, search, setups |
//! | one folder per place | what that place shows and does |
//!
//! A place is a value that implements [`Place`]. The window makes one per slot, so two of a kind can stand side by
//! side: everything a place remembers is in that value, nothing in a global. It reads the font and acts through the
//! [`PlaceCx`] it is handed, and it is known to the window by its [`PlaceDef`] in [`PLACES`].

pub mod commands;
pub mod draw;
pub mod features;
pub mod frame;
pub mod glyphs;
pub mod kern;
pub mod kit;
pub mod later;
pub mod proof;
pub mod release;
pub mod shared;
pub mod space;
pub mod start;
pub mod theme;
pub mod tokens;
pub mod weights;

use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use egui::{Id, Key, Modifiers, Rect, Ui};
use serde_json::Value;

use crate::app::{GlyphCraftApp, Msg, Preview};
use kit::Hint;
use shared::doc::Facts;
use shared::ink::Ink;
use shared::store::View;

/// The places, in the order of the bar.
pub const PLACES: &[PlaceDef] = &[start::DEF, glyphs::DEF, draw::DEF, space::DEF, kern::DEF, features::DEF, weights::DEF, proof::DEF, release::DEF];

/// What the window knows of a place before it is made.
pub struct PlaceDef {
    /// Its name in saved setups and on the control channel; never shown.
    pub id: &'static str,
    /// Its name in the bar.
    pub title: fn(&Ui) -> String,
    /// The plain key that goes there.
    pub key: Option<Key>,
    /// Places with the same group stand on one band in the bar.
    pub group: Option<&'static str>,
    /// Whether a font shows it, unless the person says otherwise.
    pub shows: fn(&Facts) -> bool,
    pub make: fn() -> Box<dyn Place>,
}

/// The definition of the place `id`.
pub fn def(id: &str) -> Option<&'static PlaceDef> {
    PLACES.iter().find(|d| d.id == id)
}

/// What a place has beside its middle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parts {
    /// The row under the top bar.
    pub options: bool,
    pub left: bool,
    pub right: bool,
    /// The row of weights.
    pub weights: bool,
}

impl Parts {
    pub const ALL: Parts = Parts { options: true, left: true, right: true, weights: true };
    pub const NONE: Parts = Parts { options: false, left: false, right: false, weights: false };
}

/// A key pressed while no field has the keyboard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Press {
    pub key: Key,
    pub mods: Modifiers,
    pub repeat: bool,
}

/// A place: one instance per slot of the window. Every method has a default, so a place says only what it has.
pub trait Place {
    /// What it shows now. A part that is off takes no room.
    fn parts(&self, cx: &PlaceCx<'_>) -> Parts {
        let _ = cx;
        Parts::ALL
    }

    /// The controls of the options row, laid out from the left.
    fn options(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let _ = (ui, cx);
    }

    /// The left pane, laid out downwards.
    fn left(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let _ = (ui, cx);
    }

    /// The middle: the whole of `ui.max_rect()` is the place's to paint. `canvas` is the response of that area, which
    /// holds the keyboard; put controls on top of it with ids of their own.
    fn middle(&mut self, ui: &mut Ui, canvas: &egui::Response, cx: &mut PlaceCx<'_>);

    /// The right pane, laid out downwards, inside a scroll area. Sections go through [`PlaceCx::section`].
    fn right(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let _ = (ui, cx);
    }

    /// What the row of weights writes beside a weight's name. `view` is the font at that weight.
    fn weight_note(&self, view: &View, cx: &PlaceCx<'_>) -> String {
        let _ = (view, cx);
        String::new()
    }

    /// The keys that work here, for the line at the bottom.
    fn keys(&self, ui: &Ui, cx: &PlaceCx<'_>) -> Vec<Hint> {
        let _ = (ui, cx);
        Vec::new()
    }

    /// A key was pressed. `true` when it was for this place; the window's own keys come after.
    fn key(&mut self, ui: &Ui, press: Press, cx: &mut PlaceCx<'_>) -> bool {
        let _ = (ui, press, cx);
        false
    }

    /// The window opens the place at a thing: a letter, or a value only this place understands (`PlaceCx::open`).
    fn open(&mut self, at: &Value, cx: &mut PlaceCx<'_>) {
        let _ = (at, cx);
    }

    /// Everything around the letters goes away while this is true.
    fn clean(&self) -> bool {
        false
    }

    /// Ends what is under way (a drag, a run of arrow presses) before something else changes the font.
    fn settle(&mut self, cx: &mut PlaceCx<'_>) {
        let _ = cx;
    }

    /// What a saved setup keeps of this instance, and taking it back. The value may come from an older version: what
    /// cannot be read is left alone.
    fn save(&self) -> Value {
        Value::Null
    }
    fn restore(&mut self, state: &Value) {
        let _ = state;
    }

    /// The place shows parts of the old window, which read the app's view models.
    fn uses_old_models(&self) -> bool {
        false
    }
}

/// What linked places share: the letter and the weight.
#[derive(Clone, Debug, PartialEq)]
pub struct Focus {
    pub glyph: Arc<str>,
    /// The place in the row of weights.
    pub weight: usize,
}

/// What a place asks of the window.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// Show the place `place` in this slot, at `at` ([`Place::open`]).
    Go {
        place: &'static str,
        at: Value,
    },
    /// Say something for a moment.
    Say(String),
    /// Run a command the way a menu does.
    Fire(CommandRef),
    Fold {
        section: &'static str,
        folded: bool,
    },
}

/// What a place is handed: the font at the held weight, what it shares with other places, and the ways to act.
pub struct PlaceCx<'a> {
    /// The place's id, and the id of the slot it stands in: ids of its controls start from it.
    pub place: &'static str,
    pub slot: Id,
    /// The font at the held weight. `view.doc` has the weights, the order of the letters and what the font has.
    pub view: View,
    pub focus: &'a mut Focus,
    pub ink: &'a Ink,
    /// Whether no other place has the keyboard's attention.
    pub active: bool,
    asks: &'a mut Vec<Ask>,
    folded: &'a dyn Fn(&str) -> bool,
    app: &'a mut GlyphCraftApp,
}

impl PlaceCx<'_> {
    /// Runs an engine command as one undo step.
    pub fn run(&mut self, id: &str, params: Value) {
        self.app.sent.push(Msg::run(id, params));
    }

    /// Runs `command`, made elsewhere, as one undo step.
    pub fn edit(&mut self, command: CommandRef) {
        self.app.sent.push(Msg::Run(command));
    }

    /// Fires `command` the way a menu does: it takes its targets from the selection and may open its dialog.
    pub fn fire(&mut self, command: CommandRef) {
        self.asks.push(Ask::Fire(command));
    }

    /// Begins a change that is shown while it is made: any number of [`PlaceCx::preview`], then [`PlaceCx::commit`] or
    /// [`PlaceCx::cancel`]. Each preview starts from the font as it was at the beginning, so it states the whole change.
    pub fn begin(&mut self, label: &str) {
        self.app.sent.push(Msg::Preview(Preview::Begin(label.to_string())));
    }
    pub fn preview(&mut self, command: CommandRef) {
        self.app.sent.push(Msg::Preview(Preview::Update(command)));
    }
    pub fn commit(&mut self) {
        self.app.sent.push(Msg::Preview(Preview::Commit));
    }
    pub fn cancel(&mut self) {
        self.app.sent.push(Msg::Preview(Preview::Cancel));
    }

    /// Seconds since the window opened.
    pub fn now(&self) -> f64 {
        self.app.window.as_ref().map_or(0.0, |ctx| ctx.input(|i| i.time))
    }

    /// Goes to another place in this slot, at a thing that place understands.
    pub fn go(&mut self, place: &'static str, at: Value) {
        self.asks.push(Ask::Go { place, at });
    }

    /// Says something at the bottom of the window for a moment.
    pub fn say(&mut self, words: impl Into<String>) {
        self.asks.push(Ask::Say(words.into()));
    }

    /// Holds the letter `name`, if the font has it.
    pub fn hold(&mut self, name: &str) {
        if self.view.doc.font.glyph(name).is_some() {
            self.focus.glyph = name.into();
        }
    }

    /// A section of a pane with its title, which folds it. `held` writes the title in the accent. `add` draws the
    /// section while it is open.
    pub fn section(&mut self, ui: &mut Ui, id: &'static str, head: &str, count: Option<usize>, held: bool, add: impl FnOnce(&mut Ui, &mut Self)) {
        let folded = (self.folded)(id);
        ui.push_id(id, |ui| {
            inset(ui, tokens::gap::L, |ui| {
                ui.add_space(tokens::gap::M + 2.0);
                if kit::title(ui, head, count, folded, held) {
                    self.asks.push(Ask::Fold { section: id, folded: !folded });
                }
                if !folded {
                    ui.add_space(tokens::gap::S);
                    add(ui, self);
                }
            });
        });
    }

    /// Shows one of today's panels over the whole of `ui`. Give it a room of its own (`kit::part`), not a flow of
    /// controls. Its commands, view model and fields work as in the window it comes from.
    pub fn old_panel(&mut self, ui: &mut Ui, panel: crate::shell::dock::PanelId) {
        frame::panels::lend(ui, self.app, panel);
    }

    /// The whole app, for places that show parts of the old window (Draw, Glyphs). A new place does without it: what
    /// it lacks belongs into this type.
    pub fn old_window(&mut self) -> &mut GlyphCraftApp {
        self.app
    }
}

/// Lays `add` out between two margins of `side` points, over the width that is left.
pub fn inset<R>(ui: &mut Ui, side: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let room = ui.available_rect_before_wrap();
    let rect = Rect::from_min_max(egui::pos2(room.left() + side, room.top()), egui::pos2(room.right() - side, room.bottom()));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::top_down(egui::Align::Min)));
    child.spacing_mut().item_spacing = egui::Vec2::ZERO;
    let out = add(&mut child);
    let used = child.min_rect().height();
    ui.allocate_space(egui::vec2(room.width(), used));
    out
}

#[cfg(test)]
mod panels_tests;
#[cfg(test)]
mod tests;
