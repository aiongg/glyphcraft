//! What a tool is. A tool acts on every letter or gap of every text, in the weight of its line; choosing another one
//! changes neither the texts nor the view (`docs/ui-canvas.md`).

use std::ops::Range;
use std::sync::Arc;

use craft::keymap::Chord;
use egui::{CursorIcon, Key, Modifiers, Painter, Pos2, Ui};
use glyphcraft_engine::DocState;
use serde_json::Value;

use super::Canvas;
use super::hit::Hit;
use super::texts::TextId;
use crate::places::kit::Icon;
use crate::places::properties::Thing;
use crate::places::shared::ink::Ink;
use crate::places::tokens::Look;
use crate::places::{PlaceCx, Press};

/// The tools, in the order of the rail. A new one is a folder here and a line in this list.
pub const TOOLS: &[ToolDef] = &[super::outline::DEF, super::typing::DEF, super::space::DEF, super::kern::DEF, super::hand::DEF];

/// What the canvas knows of a tool before it is made.
pub struct ToolDef {
    /// Its name in what is kept; never shown.
    pub id: &'static str,
    /// Its buttons on the rail. Several when one tool does related things with the same panes, as for drawing.
    pub buttons: &'static [Button],
    pub make: fn() -> Box<dyn Tool>,
}

/// A button of the rail, or a row of the menu of one ([`super::frame::rail::SLOTS`]).
pub struct Button {
    /// Its name in commands (`canvas.tool`); no two are alike.
    pub id: &'static str,
    pub icon: Icon,
    /// The key that chooses it, alone or with Shift, in every tool that does not type.
    pub key: Option<Key>,
    pub shift: bool,
    /// Other tools have that key for themselves: it chooses this one only where they leave it.
    pub late: bool,
    pub name: fn(&Ui) -> String,
}

impl Button {
    pub const fn new(id: &'static str, icon: Icon, key: Key, name: fn(&Ui) -> String) -> Button {
        Button { id, icon, key: Some(key), shift: false, late: false, name }
    }

    /// One without a key.
    pub const fn keyless(id: &'static str, icon: Icon, name: fn(&Ui) -> String) -> Button {
        Button { id, icon, key: None, shift: false, late: false, name }
    }

    /// Its key goes with Shift.
    pub const fn shifted(self) -> Button {
        Button { shift: true, late: true, ..self }
    }

    pub const fn late(self) -> Button {
        Button { late: true, ..self }
    }

    /// Its key as [`crate::places::kit::controls::shortcut`] takes it; empty without one.
    pub fn keys(&self) -> String {
        let name = self.key.map(Key::name).unwrap_or_default();
        if self.shift { format!("Shift {name}") } else { name.to_string() }
    }

    fn takes(&self, press: Press) -> bool {
        Some(press.key) == self.key && press.mods == if self.shift { Modifiers::SHIFT } else { Modifiers::NONE }
    }
}

/// The button that a key chooses.
pub fn keyed(press: Press) -> Option<&'static Button> {
    TOOLS.iter().flat_map(|tool| tool.buttons).find(|b| b.takes(press))
}

/// The tool behind a button, and the button.
pub fn button(id: &str) -> Option<(&'static ToolDef, &'static Button)> {
    TOOLS.iter().find_map(|tool| tool.buttons.iter().find(|b| b.id == id).map(|b| (tool, b)))
}

/// What the pointer does. After a press comes either a click, twice when it is a double one, or drags and a drop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// It moves, or rests, with no button down.
    Hover,
    /// The button goes down.
    Press,
    /// It moves with the button down, far enough to be no click.
    Drag,
    /// The button comes up after a drag.
    Drop,
    Click,
    Double,
}

/// An event of the pointer over the canvas. Moving and zooming the view never arrives here, nor what the pointer does over
/// something that stands on the canvas, such as a field.
#[derive(Clone, Debug)]
pub struct Pointer {
    pub phase: Phase,
    /// Where it is on the screen, and where the button went down.
    pub at: Pos2,
    pub from: Pos2,
    pub mods: Modifiers,
    /// What it is on; while the button is down what it was pressed on.
    pub hit: Option<Hit>,
}

/// A tool: one instance per canvas. Its state is its own; the texts, the view and the held letter are the canvas's.
///
/// `canvas.laid` is an [`std::rc::Rc`]: clone it to read lines while the canvas is changed.
pub trait Tool {
    /// One of its buttons was chosen, also when another of them was on. Take hold of something so that keys work at once.
    fn take(&mut self, button: &'static str, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let _ = (button, canvas, cx);
    }

    /// Another tool was chosen: end what is under way.
    fn leave(&mut self, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let _ = (canvas, cx);
    }

    /// Every pass while the tool is on, before anything is painted: a run of key presses that ends by time ends here.
    fn pass(&mut self, ui: &Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let _ = (ui, canvas, cx);
    }

    /// What the tool works on, for Properties, where that is no glyph and nothing of its drawing: a line, a side, a pair.
    fn thing(&self, canvas: &Canvas) -> Option<Thing> {
        let _ = canvas;
        None
    }

    /// The letters side by side that are selected, by their items, for a tool that selects such.
    fn letters(&self, canvas: &Canvas) -> Option<(TextId, Range<usize>)> {
        let _ = canvas;
        None
    }

    /// Whether what it selects is letters side by side ([`Tool::letters`]).
    fn takes_letters(&self) -> bool {
        false
    }

    /// The pointer did something.
    fn pointer(&mut self, ui: &Ui, pointer: &Pointer, canvas: &mut Canvas, cx: &mut PlaceCx<'_>);

    /// The pointer's shape there.
    fn cursor(&self, pointer: &Pointer, canvas: &Canvas) -> CursorIcon {
        let _ = (pointer, canvas);
        CursorIcon::Default
    }

    /// A key was pressed. `true` when it was for this tool; the keys that choose tools and the window's come after. The
    /// keys of the rail never come here, and with Cmd or Ctrl only what no menu has.
    fn key(&mut self, ui: &Ui, press: Press, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) -> bool {
        let _ = (ui, press, canvas, cx);
        false
    }

    /// As [`Tool::key`] for a panel of this tool that has the keyboard. It is asked before the rail, whatever tool is on.
    fn panel_key(&mut self, ui: &Ui, press: Press, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) -> bool {
        let _ = (ui, press, canvas, cx);
        false
    }

    /// Letters type: every key without Cmd or Ctrl comes to [`Tool::key`], also those of the rail and of the window, and
    /// what they write to [`Tool::typed`].
    fn types(&self) -> bool {
        false
    }

    /// As [`crate::places::Place::claims`] and [`crate::places::Place::select_all`].
    fn claims(&self) -> &'static [Chord] {
        &[]
    }
    fn close_page(&mut self) -> bool {
        false
    }
    fn select_all(&mut self, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) -> bool {
        let _ = (canvas, cx);
        false
    }

    /// Text was written, by keys, an input method or a paste.
    fn typed(&mut self, text: &str, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let _ = (text, canvas, cx);
    }

    /// The button that is on, when something else than the rail changed it, such as Escape or a menu.
    fn button(&self) -> Option<&'static str> {
        None
    }

    /// Copy or Cut, for a tool that types: what goes to the clipboard.
    fn copy(&mut self, cut: bool, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) -> Option<String> {
        let _ = (cut, canvas, cx);
        None
    }

    /// Copy, Cut, Paste or Delete (`id`), for a tool that holds something else than a drawing or a text
    /// ([`crate::places::Place::edit_held`]).
    fn edit_held(&mut self, id: &str, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) -> bool {
        let _ = (id, canvas, cx);
        false
    }

    /// The held letter shows on today's canvas with its points instead of filled ([`super::outline`]).
    fn draws(&self) -> bool {
        false
    }

    /// What has the keyboard while the letter is drawn, beside the paper.
    fn board(&self) -> Option<egui::Id> {
        None
    }

    /// Paints between the height lines and the letters.
    fn under(&self, painter: &Painter, look: &Look, canvas: &Canvas) {
        let _ = (painter, look, canvas);
    }

    /// Paints letters behind those of the texts, over what [`Tool::under`] painted.
    fn behind(&self, painter: &Painter, look: &Look, ink: &Ink, canvas: &Canvas) {
        let _ = (painter, look, ink, canvas);
    }

    /// Paints over the letters and puts controls there: numbers, handles, a field. Ids start from `cx.slot`.
    fn over(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let _ = (ui, canvas, cx);
    }

    /// Whether the thickness of the strokes shows, for a tool that can show it.
    fn stems(&mut self) -> Option<&mut bool> {
        None
    }

    /// Its part of the options bar, from the left ([`super::bar`]).
    fn options(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let _ = (ui, canvas, cx);
    }

    /// The left pane. `false` for the list of letters, which is the canvas's; a press there comes to [`Tool::pick`].
    fn left(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) -> bool {
        let _ = (ui, canvas, cx);
        false
    }

    /// The Kerning tool itself: its panel and the form of a pair are there whatever tool is on.
    fn kern(&mut self) -> Option<&mut super::kern::Kern> {
        None
    }

    /// Its page of the right pane, inside a scroll area. Sections go through [`PlaceCx::section`].
    fn right(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let _ = (ui, canvas, cx);
    }

    /// The letter `name` was chosen outside the texts: in the list, by search or by another place. Hold it where a text has
    /// it, else offer a text with it.
    fn bring(&mut self, name: &Arc<str>, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        if !canvas.go(name, cx) {
            canvas.offer_letter(name, cx);
        }
    }

    /// The person pressed the letter `name` in the list of letters. One rule for all tools, the same as typing: the caret
    /// takes it, else it takes the place of the held letter, and with nothing selected it begins a new line.
    fn pick(&mut self, name: &Arc<str>, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let _ = canvas.pick(name, cx);
    }

    /// What the row of weights draws: as for a place.
    fn weight_letters(&self, canvas: &Canvas) -> Option<Vec<Arc<str>>> {
        let _ = canvas;
        None
    }

    /// The change that was open is an undo step now: forget it. The canvas sends no more of the drag that made it.
    fn settle(&mut self) {}

    /// As for a place: what is chosen or typed for the font before is let go of.
    fn another_font(&mut self) {}

    /// The answer to a command given to [`PlaceCx::ask`].
    fn answer(&mut self, tag: &'static str, out: &Result<Value, String>, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let _ = (tag, out, canvas, cx);
    }

    /// The place was opened at a thing of this tool (`places.go` with `tool`, `side`, `pair`).
    fn open(&mut self, at: &Value, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let _ = (at, canvas, cx);
    }

    /// As for a place: how the tool looks, its work that this computer keeps, and what it noted about the font.
    fn save(&self) -> Value {
        Value::Null
    }
    fn restore(&mut self, state: &Value) {
        let _ = state;
    }
    fn work(&self) -> Vec<(&'static str, Value)> {
        Vec::new()
    }
    fn take_work(&mut self, part: &str, value: &Value) {
        let _ = (part, value);
    }
    fn notes(&mut self, doc: &DocState) -> Vec<(&'static str, Value)> {
        let _ = doc;
        Vec::new()
    }
}
