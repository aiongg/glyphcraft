//! The new window: places (Glyphs, Edit, Marks, Weights …) in one frame (`docs/ui-places.md`).
//!
//! | Module | Holds |
//! |---|---|
//! | [`tokens`] | the names of every colour, distance and size, and GlyphCraft's own values |
//! | [`theme`] | those values as a theme of the family |
//! | [`looks`] | the colours any theme gives the places |
//! | [`kit`] | the controls places are made of |
//! | [`properties`] | the values of what is selected, with a form for each kind of thing, for every place |
//! | [`shared`] | the font as places read it, lines of letters, their drawing, the list of letters |
//! | [`frame`] | the window around the places: top bar, panes, row of weights, keys, search, setups |
//! | [`info`] | Font Info |
//! | [`follow`] | what follows a command, carried out with its reply |
//! | one folder per place | what that place shows and does |
//!
//! A place is a value that implements [`Place`]. The window makes one per slot, so two of a kind can stand side by
//! side: everything a place remembers is in that value, nothing in a global. It reads the font and acts through the
//! [`PlaceCx`] it is handed, and it is known to the window by its [`PlaceDef`] in [`PLACES`].

pub mod change;
pub mod commands;
pub mod compare;
pub mod doors;
pub mod edit;
pub mod features;
pub mod follow;
pub mod frame;
pub mod glyphs;
pub mod held_keys;
pub mod info;
pub mod kit;
pub mod later;
pub mod looks;
pub mod make;
pub mod marks;
pub mod moved;
pub mod proof;
pub mod properties;
pub mod release;
pub mod shared;
pub mod start;
pub mod theme;
pub mod tokens;
pub mod used;
pub mod weights;

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use craft::host::PickRequest;
use craft::keymap::Chord;
use craft::ui::runtime::commands::CommandRef;
use egui::{Id, Key, Modifiers, Rect, Ui};
use glyphcraft_engine::DocState;
use glyphcraft_engine::font_changes::FontChange;
use glyphcraft_engine::interp_cache::SessionInterpExt as _;
use glyphcraft_engine::settings::UserSettings;
use glyphcraft_tools::{Selection, ViewChange};
use glyphcraft_window::{Action, State};
use serde_json::{Value, json};

use crate::app::{GlyphCraftApp, Msg, Preview, ViewMsg};
use crate::control::OWN;
use crate::shell::line_work::LinesNow;
use edit::asked::{LineRow, Wish};
use edit::checks::noted::Noted;
use edit::checks::repairs::{Pressed, Repairs};
use edit::kern::groups::Regrouped;
use follow::{Made, Then};
use shared::doc::Doc;
use shared::ink::Ink;
use shared::languages::Chosen;
use shared::line::Cluster;
use shared::pan::{Move, Off};
use shared::rows::Rows;
use shared::stand::Stand;
use shared::store::View;
use shared::weights::Weight;

/// The places, in the order of the bar.
pub const PLACES: &[PlaceDef] = &[start::DEF, glyphs::DEF, edit::DEF, marks::DEF, features::DEF, weights::DEF, proof::DEF, release::DEF];

/// What the window knows of a place before it is made.
pub struct PlaceDef {
    /// Its name in saved setups and on the control channel; never shown.
    pub id: &'static str,
    /// Its name in the bar.
    pub title: fn(&Ui) -> String,
    /// The plain key that goes there.
    pub key: Option<Key>,
    /// Whether it stands in the bar and in Search. One that does not is the work of a panel of Edit (`Body::Opens`). No
    /// place depends on what the font has: one without letters is where the first is drawn, and what is empty says so itself.
    pub shows: bool,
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
    /// The character it typed.
    pub text: Option<char>,
    /// It came in the window of a panel: nothing in the main window heard it, whatever has the keyboard there.
    pub handed: bool,
    /// With `handed`: a control in that window had the keyboard, and may have a use for the key.
    pub control: bool,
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

    /// Told in every pass, before the middle is drawn: whether the right pane shows. In a narrow window an open one may not.
    fn right_shows(&mut self, shows: bool) {
        let _ = shows;
    }

    /// The least width of a right pane that is one panel: it has the whole height, scrolls by itself and can have a bottom
    /// row ([`kit::panel::body_and_foot`]). `None` for a pane the window scrolls.
    fn right_panel(&self) -> Option<f32> {
        None
    }

    /// Shows the panel `id` of the window's dock, for the place that has one ([`edit::frame`]).
    fn panel(&mut self, id: &str, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let _ = (id, ui, cx);
    }

    /// Every field of the window was drawn in this pass. A press ends the typing in a field as that is drawn, for what the
    /// place holds then: what a press changes there waits for this call while a field has the keyboard.
    fn after(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        let _ = (ui, cx);
    }

    /// Shows the three dots with the menu of the panel `id` in the row of its tab, for the place that has the dock.
    fn panel_head(&mut self, id: &'static str, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let _ = (id, ui, cx);
    }

    /// Why the icon of the panel `id` has a dot, for the place that has the dock ([`edit::frame::panels::PanelDef::dot`]).
    fn panel_dot(&mut self, id: &str, ui: &Ui, cx: &mut PlaceCx<'_>) -> Option<String> {
        let _ = (id, ui, cx);
        None
    }

    /// The tool that is on, by its button, where a place has tools the dock follows.
    fn held_tool(&self) -> &'static str {
        ""
    }

    /// What the row of weights draws at every weight: the held letter, or the letters this place works on together.
    fn weight_letters(&self, cx: &PlaceCx<'_>) -> Vec<Arc<str>> {
        vec![Arc::clone(&cx.glyph)]
    }

    /// What the strip draws at `weight`, a stop of any axis, instead of those letters: glyphs that stand on each other.
    fn weight_cluster(&self, weight: &Weight, cx: &PlaceCx<'_>) -> Option<Cluster> {
        let _ = (weight, cx);
        None
    }

    /// Where the drawing stands that this place shows of the held letter, a design value for each axis, when it is one between
    /// the weights and not that of the held weight.
    fn drawn_at(&self, cx: &mut PlaceCx<'_>) -> Option<Vec<f64>> {
        let _ = cx;
        None
    }

    /// What the state of the window has of the side, `second` for the second one: Edit keeps it to read. It is told before every call
    /// that hands a [`PlaceCx`], and once the font changed.
    fn see(&mut self, state: &State, second: bool) {
        let _ = (state, second);
    }

    /// Something outside the canvas asks for a place, or for a letter.
    fn lead(&mut self, wish: Wish, cx: &mut PlaceCx<'_>) {
        let _ = (wish, cx);
    }

    /// The side that is linked to this one went to a letter, which the state has wait here for the texts
    /// ([`glyphcraft_window::edit::Waits::Letter`]).
    fn go_with_linked(&mut self, cx: &mut PlaceCx<'_>) {
        let _ = cx;
    }

    /// A key was pressed. `true` when it was for this place; the window's own keys come after. Delete and Backspace come only
    /// while the middle is the part of the window used last ([`used`]).
    fn key(&mut self, ui: &Ui, press: Press, cx: &mut PlaceCx<'_>) -> bool {
        let _ = (ui, press, cx);
        false
    }

    /// Key combinations this place reads itself although a command has them: those of text, while one types. The command
    /// does not run, and the press comes to [`Place::key`].
    fn claims(&self) -> &'static [Chord] {
        &[]
    }

    /// Escape, when no tool, panel or gesture had use for it: lets go of what is chosen, then of what is held. `false`
    /// where the place has nothing of that kind, and Escape leaves it.
    fn let_go(&mut self, cx: &mut PlaceCx<'_>) -> bool {
        let _ = cx;
        false
    }

    /// Whether one glyph of a line shows alone; `None` where the place shows no lines of text now.
    fn one_glyph(&self) -> Option<bool> {
        None
    }

    /// Shows one glyph of the line in use alone, or the lines again. The error says why it did not.
    fn show_one_glyph(&mut self, on: bool, cx: &mut PlaceCx<'_>) -> Result<(), &'static str> {
        let _ = (on, cx);
        Ok(())
    }

    /// Whether a glyph comes after (`next`) or before the held one in its line.
    fn has_in_line(&self, next: bool) -> bool {
        let _ = next;
        false
    }

    /// Goes to that glyph. `false` when there is none.
    fn step_in_line(&mut self, next: bool, cx: &mut PlaceCx<'_>) -> bool {
        let _ = (next, cx);
        false
    }

    /// The base glyph `name` of a component of the held glyph is to be edited: it comes behind that in the line. `false` where
    /// the place has no such line.
    fn bring_behind(&mut self, name: &Arc<str>, cx: &mut PlaceCx<'_>) -> bool {
        let _ = (name, cx);
        false
    }

    /// Whether it has something for the row at the bottom of the window ([`Place::foot`]); without, the row is not there.
    fn has_foot(&self) -> bool {
        false
    }

    /// Fills the row at the bottom of the window, from left to right, in the first place that has one.
    fn foot(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let _ = (ui, cx);
    }

    /// Close was asked for: a page that lies over the place closes, and the font stays open. `true` when there was one.
    fn close_page(&mut self, cx: &mut PlaceCx<'_>) -> bool {
        let _ = cx;
        false
    }

    /// Whether something lies over the place that shows other glyphs than the held one. No command that a key or a menu gives
    /// for what lies under it runs then.
    fn covers(&self) -> bool {
        false
    }

    /// Print was asked for. `true` when the place prints what it shows, in its next pass.
    fn print_page(&mut self) -> bool {
        false
    }

    /// Copy, Cut or Delete was asked for. `None` when the place has no caret in a text, and the command is about drawings
    /// or glyphs; else what was selected, which `takes` says to take out.
    fn copy_text(&mut self, takes: bool, cx: &mut PlaceCx<'_>) -> Option<Option<String>> {
        let _ = (takes, cx);
        None
    }

    /// Copy, Cut, Paste or Delete (`id`) was asked for with nothing named. `true` when the place holds something else
    /// than a drawing or a text that the command is about, such as a kerning pair: it has done what there is to do.
    fn edit_held(&mut self, id: &str, cx: &mut PlaceCx<'_>) -> bool {
        let _ = (id, cx);
        false
    }

    /// Whether Paste goes to the caret of a text ([`Place::paste_text`]).
    fn takes_text(&self) -> bool {
        false
    }

    /// The text of the clipboard goes to the caret.
    fn paste_text(&mut self, text: &str, cx: &mut PlaceCx<'_>) {
        let _ = (text, cx);
    }

    /// Select All was asked for. `true` when the place chose what it has.
    fn select_all(&mut self, cx: &mut PlaceCx<'_>) -> bool {
        let _ = cx;
        false
    }

    /// A text was typed with no key the window knows, such as a letter with AltGr or one of another keyboard, or one of
    /// several characters, whatever key ended it. `handed` as in [`Press`]. `true` when it was for this place.
    fn typed(&mut self, ui: &Ui, text: &str, handed: bool, cx: &mut PlaceCx<'_>) -> bool {
        let _ = (ui, text, handed, cx);
        false
    }

    /// The font the window shows changed: what this place remembers by its place on the axes, by a name, or by the number of
    /// something in the font goes along ([`crate::app::carry`]). It is told once for each change, in their order and before the
    /// window reads the font, and every place that was made is, also one that does not show.
    fn carry(&mut self, change: &FontChange) {
        let _ = change;
    }

    /// The window read the font `doc`. Each place that shows makes ready here what it keeps for each font, before
    /// anybody asks for it. It is called whenever the window reads, also for a font that another one takes the place of before
    /// the place shows it, so nothing of the font before may be lost here. Gives what the state is to have of the font.
    fn read(&mut self, doc: &Rc<Doc>, with: &Reads<'_>) -> Option<FirstTexts> {
        let _ = (doc, with);
        None
    }

    /// The window opens the place at a thing: a letter, or a value only this place understands (`PlaceCx::open`).
    fn open(&mut self, at: &Value, cx: &mut PlaceCx<'_>) {
        let _ = (at, cx);
    }

    /// Everything around the letters goes away while this is true.
    fn clean(&self) -> bool {
        false
    }

    /// Zoom In, Zoom Out and the other view commands. [`Move::To`] is for Edit alone.
    fn view(&mut self, what: Move, cx: &mut PlaceCx<'_>) -> Result<(), Off> {
        let _ = (what, cx);
        Err(Off::NoView)
    }

    /// The hand or the zoom of today's canvas, which this place draws on, moved the view.
    fn view_moved(&mut self, change: &ViewChange) {
        let _ = change;
    }

    /// One of the things behind the held letter is to be shown or hidden, in the next pass. Only Edit has them.
    fn peek(&mut self, peek: edit::layers::Peek) {
        let _ = peek;
    }

    /// Undo or Redo was asked for. `true` when the place had a step of its own to take back, which comes before the font's.
    fn undo(&mut self, redo: bool, cx: &mut PlaceCx<'_>) -> bool {
        let _ = (redo, cx);
        false
    }

    /// Whether [`Place::undo`] has something to take back that the font knows nothing of, so that Undo works in a font
    /// without steps too.
    fn undoes(&self) -> bool {
        false
    }

    /// The same of Redo.
    fn redoes(&self) -> bool {
        false
    }

    /// The window ended the change this place had open: it is an undo step now. Forget the drag or the run of presses
    /// behind it; a drag that goes on with the button held must not begin again.
    fn settle(&mut self) {}

    /// Another font is in front: what is chosen, open or typed here for the one before, by a name, an id or a number, is let go
    /// of. Every place that was made is told, also one that does not show, after [`Place::settle`] and before it reads the
    /// font. What the place keeps for each font by its document stays.
    fn another_font(&mut self) {}

    /// Its slot shows another place now. What works for it on other threads can stop until it shows again.
    fn hidden(&mut self) {}

    /// The answer to a command given to [`PlaceCx::ask`]: its reply, or why it was refused.
    fn answer(&mut self, tag: &'static str, out: &Result<Value, String>, cx: &mut PlaceCx<'_>) {
        let _ = (tag, out, cx);
    }

    /// What was to follow a command of this place ([`PlaceCx::run_then`]): it ran and made `made`, and the font is as it left
    /// it. `reply` is the whole of what it says. It comes after [`Place::answer`], and is not called when nothing follows
    /// ([`follow`]).
    fn follow(&mut self, then: Then, made: &Made, reply: &Value, cx: &mut PlaceCx<'_>) {
        let _ = (then, made, reply, cx);
    }

    /// How this instance looks, which an arrangement of the window keeps, a named workspace too: the page and the tool that
    /// show, sizes, folds, the order of a list. Nothing of the work belongs here ([`Place::work`]). [`Place::restore`] takes
    /// it back. The value may come from an older version: what cannot be read is left alone.
    fn save(&self) -> Value {
        Value::Null
    }
    fn restore(&mut self, state: &Value) {
        let _ = state;
    }

    /// What the place noted about the font `doc` by itself, such as what was looked at here, by its name in the font's
    /// record. The window puts it there ([`frame::notes`]) before a command that can write the font, and before the place,
    /// its side or the window goes. It asks for every open font, also one that shows nowhere now, and more than once for
    /// the same notes. The value takes the place of the one `doc` has, which another place may have noted: join them. It
    /// is no undo step. A place that noted nothing since the font opened gives nothing, so that a save leaves no trace of
    /// the window in the file.
    fn notes(&mut self, doc: &DocState) -> Vec<(&'static str, Value)> {
        let _ = doc;
        Vec::new()
    }

    /// The place itself tells the app which letters and which master a command of the menus acts on; the window then does
    /// not point it at the letter one holds.
    fn points_itself(&self) -> bool {
        self.uses_old_models()
    }

    /// The work of this instance that this computer keeps: texts, marks, recipes, paths of files, and what else is of a font
    /// or was typed. The window keeps it once, outside every arrangement. Each part goes by its name in
    /// [`frame::work::PARTS`], which has its limit and says what holds when both sides of the window have it. It is asked for
    /// in every frame.
    fn work(&self) -> Vec<(&'static str, Value)> {
        Vec::new()
    }

    /// Takes a part of the work back, as [`Place::work`] gave it: after [`Place::restore`], when the window opens or takes
    /// another arrangement. The value may come from an older version: what cannot be read is left alone.
    fn take_work(&mut self, part: &str, value: &Value) {
        let _ = (part, value);
    }

    /// This instance goes over into another arrangement as it is, instead of being made anew from what was saved: it holds
    /// work, such as texts and the steps to undo them.
    fn stays(&self) -> bool {
        false
    }

    /// Escape in Edit comes back here when something pressed here led there. Who went to Edit by the bar stays there.
    fn returns(&self) -> bool {
        false
    }

    /// One draws here on the canvas of the old window: a letter or a master a command goes to there is gone to here
    /// ([`frame::old_window`]).
    fn follows_canvas(&self) -> bool {
        false
    }

    /// The place shows parts of the old window, which read the app's view models.
    fn uses_old_models(&self) -> bool {
        false
    }
}

/// What a place can go by when the window reads a font ([`Place::read`]).
pub struct Reads<'a> {
    pub settings: &'a UserSettings,
    /// The languages the person chose for the font.
    pub languages: Option<&'a [String]>,
    /// Where the side stands: a text begins there that has no place.
    pub at: &'a Stand,
    /// The state of the window has texts of the font for this side.
    pub has_texts: bool,
}

/// The texts of a font that Edit shows for the first time on a side, as [`Action::Texts`] takes them.
pub struct FirstTexts {
    texts: Vec<edit::texts::Text>,
    /// What the font itself holds, which they were read from.
    own: Option<Value>,
    /// They are words nobody asked for.
    given: bool,
}

impl FirstTexts {
    fn of(self, doc: u64, second: bool) -> Action {
        let FirstTexts { texts, own, given } = self;
        Action::Texts { doc, second, texts, own, given }
    }
}

/// What a person looked at in a place when they ask for a letter to be drawn ([`PlaceCx::open_in_edit`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seen {
    /// The letters, each in the form it shows in: the first is held.
    pub letters: Vec<Arc<str>>,
    /// The word the first one stands in, as [`shared::doc::Doc::items`] reads it, and its place among the items.
    pub word: Option<(String, usize)>,
    /// The features the word is set with beyond the usual ones, as Edit's texts have them: `ss01`, `-liga`.
    pub features: Vec<String>,
    /// The id of the drawing, where the held weight does not say it.
    pub layer: Option<String>,
    /// The button of the tool Edit opens with; `None`: Select.
    pub tool: Option<&'static str>,
    /// Where it was seen on the axes. `None`: where the place that asks stands.
    pub place: Option<Stand>,
    /// Edit opens with the view of Batch Edit, where its recipe does something.
    pub batch: bool,
}

impl Seen {
    /// A letter by itself.
    pub fn letter(name: &Arc<str>) -> Seen {
        Seen { letters: vec![Arc::clone(name)], ..Seen::default() }
    }
}

/// A command whose reply goes to a place.
#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    /// The slot and the place that asked.
    pub slot: Id,
    pub place: &'static str,
    /// The font that was in front as it asked.
    pub doc: u64,
    /// What the place calls it; empty when it wants no answer.
    pub tag: &'static str,
    pub command: CommandRef,
    pub then: Option<Then>,
    /// For glyphs that change their kerning group: the window says it once the command ran, in place of handing the reply to
    /// the place.
    pub regrouped: Option<Regrouped>,
}

/// What a place asks of the window.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// Show the place `place` in this slot, at `at` ([`Place::open`]) and where on the axes `stand` says.
    Go {
        place: &'static str,
        at: Value,
        stand: Option<Stand>,
    },
    /// Lead the Edit that says where this side stands ([`Place::lead`]).
    Lead(Wish),
    /// Say something for a moment.
    Say(String),
    /// The same of a step that was just made, with a button that takes it back.
    SayUndo(String),
    /// Say it with a button that opens these letters in Edit.
    SayOpen(String, Vec<String>),
    /// Say it with a button of this name that runs a command.
    SayDo(String, String, CommandRef),
    /// Run a command the way a menu does.
    Fire(CommandRef),
    Fold {
        section: &'static str,
        folded: bool,
    },
}

/// What a place is handed: the font where the place stands on the axes, the letter it shows, and the ways to act.
pub struct PlaceCx<'a> {
    /// The place's id, and the id of the slot it stands in: ids of its controls start from it.
    pub place: &'static str,
    pub slot: Id,
    /// It stands in the slot beside the first one.
    pub second: bool,
    /// The font where this place stands on the axes: made for this call, so nothing keeps `view.weight` past it.
    /// [`PlaceCx::move_to`] goes elsewhere. `view.doc` has the weights, the order of the letters and what the font has.
    pub view: View,
    /// While `view` is the finished font ([`View::finished`]), the font one draws in.
    drawing: Option<View>,
    /// The letter this place shows; in Edit the held one. Change it with [`PlaceCx::hold`].
    pub glyph: Arc<str>,
    /// The line whose place this is: this is Edit, or a screen that is linked beside it.
    line: Option<LineRow>,
    /// Where this place stands on the axes; `view` is the font there.
    at: Stand,
    /// As [`glyphcraft_window::Desk::visit`].
    visit: u64,
    /// Where somebody asked for what is opened now, for Edit ([`Place::open`]).
    asked: Option<Stand>,
    /// As [`glyphcraft_window::Desk::picked`].
    picked: bool,
    /// The letter goes on to the side that is linked to this one.
    passes: bool,
    /// The letter is the held one of Edit: this is Edit, or a window in front of it.
    edits: bool,
    pub ink: &'a Ink,
    rows: &'a Rows,
    /// The languages the person chose for the font.
    pub languages: &'a mut Chosen,
    /// Whether no other place has the keyboard's attention.
    pub active: bool,
    /// The place that shows in the other slot.
    pub other: Option<&'static str>,
    /// The place one came from, where Escape leads back to it.
    back: Option<&'static str>,
    asks: &'a mut Vec<Ask>,
    folded: &'a dyn Fn(&str) -> bool,
    /// The sections drawn now are all to be folded, or all open ([`kit::panel::fold_picked`]).
    pub folding: Option<bool>,
    /// The change that is open, by the slot that began it.
    change: &'a mut Option<Id>,
    repairs: &'a mut Repairs,
    noted: &'a mut Noted,
    /// The open change ended without the place saying so.
    ended: bool,
    app: &'a mut GlyphCraftApp,
}

impl PlaceCx<'_> {
    /// A key went to the middle of this place, or what was pressed or entered in a panel goes on there: Delete is the middle's
    /// now, and the canvas asks for the keyboard ([`used`]).
    pub fn uses_middle(&self, ctx: &egui::Context) {
        used::middle(ctx);
    }

    /// A key went along the rows of the pane or panel `name` of this place and picked `thing`: Delete is for it now
    /// ([`used`]).
    pub fn picks_in(&self, ctx: &egui::Context, name: &'static str, thing: used::Thing) {
        used::walks(ctx, used::Part { slot: self.slot, place: self.place, name }, thing);
    }

    /// Runs an engine command as one undo step, after this pass. A refusal shows at the bottom of the window.
    pub fn run(&mut self, id: &str, params: Value) {
        self.edit(CommandRef::with_params(id, params));
    }

    /// Runs `command`, made elsewhere, as one undo step. One that adds a style whose name is open runs once the person gave
    /// it one, from [`PlaceCx::ask`] and [`PlaceCx::run_then`] as well ([`weights::names`]).
    pub fn edit(&mut self, command: CommandRef) {
        if weights::names::open_in(&command).is_some() {
            return self.question("", command, None, None);
        }
        self.end();
        self.app.sent.push(GlyphCraftApp::route(command));
    }

    /// [`PlaceCx::edit`] for `command`, with `selection` selected in the drawing it makes. Undo brings back what is selected
    /// now, and so does a command that fails.
    pub fn edit_selecting(&mut self, command: CommandRef, selection: Selection) {
        self.end();
        self.app.sent.push(Msg::View(ViewMsg::SelectForNext(Box::new(selection))));
        self.app.sent.push(GlyphCraftApp::route(command));
    }

    /// Runs a command whose reply or refusal comes back to [`Place::answer`] under `tag`. A command that asks for a file
    /// answers `{"picker": true}` when it opened the file window, and runs once a file is chosen.
    pub fn ask(&mut self, tag: &'static str, id: &str, params: Value) {
        self.question(tag, CommandRef::with_params(id, params), None, None);
    }

    /// Runs `command` as one undo step, and `then` with its reply ([`Place::follow`]): once, or never when the command is
    /// refused or anything comes between ([`follow`]). The reply or the refusal comes to [`Place::answer`] as well, unless `tag`
    /// is empty. When `command` opens a dialog that runs its own command on OK, the reply is that of the command OK ran; a
    /// refusal stays in the dialog, and nothing comes after Cancel.
    pub fn run_then(&mut self, tag: &'static str, command: CommandRef, then: Then) {
        self.question(tag, command, Some(then), None);
    }

    fn question(&mut self, tag: &'static str, command: CommandRef, then: Option<Then>, regrouped: Option<Regrouped>) {
        self.end();
        let doc = self.view.doc.id;
        self.app.sent.push(Msg::Ask(Question { slot: self.slot, place: self.place, doc, tag, command, then, regrouped }));
    }

    /// [`PlaceCx::edit`] for `command`, by which glyphs change their kerning group. The window says what is `regrouped`, with
    /// a button that takes it back.
    pub(in crate::places) fn edit_regroup(&mut self, command: CommandRef, regrouped: Option<Regrouped>) {
        if regrouped.is_none() {
            return self.edit(command);
        }
        self.question("", command, None, regrouped);
    }

    /// Has faults repaired on a copy of the font beside the window. The frame puts the result in as one undo step, wherever
    /// one is then, unless the font changed meanwhile.
    pub fn repair(&mut self, pressed: Pressed) {
        self.end();
        self.repairs.press(self.app, pressed);
    }

    /// The repairs that are under way.
    pub fn repairs(&self) -> &Repairs {
        self.repairs
    }

    /// Which glyphs Checks found something in.
    pub fn noted(&mut self) -> &mut Noted {
        self.noted
    }

    /// What an engine query says now. Commands that change something are refused: they go through [`PlaceCx::run`].
    /// It is worked out at each call, so keep what is costly by the font.
    pub fn query(&mut self, id: &str, params: &Value) -> Result<Value, String> {
        let Some(spec) = glyphcraft_engine::find_command(id).filter(|spec| !spec.journal) else {
            return Err(format!("`{id}` is no query"));
        };
        let mut ask = || self.app.session.execute(id, params).map_err(|e| e.to_string());
        // What shows is the person's, whoever acted last. Writing a file is an act.
        if spec.writes_files { ask() } else { OWN.run(ask) }
    }

    /// Lays out short lines at one place on the axes, shaped as the font is now (`docs/engine-api.md` › Lines of text).
    /// Never waits for a font to be built: [`LinesNow::Building`] says to draw what [`PlaceCx::lines_before`] has, else
    /// plain letters, and to ask again in the next pass, which comes by itself.
    pub fn lines(&mut self, ask: &glyphcraft_engine::cmd::text_preview_lines::LinesAsk) -> Result<LinesNow, String> {
        crate::app::timing::time("shape", || OWN.run(|| crate::shell::line_work::lines(self.app, ask)))
    }

    /// The lines of `ask` while a font is built for them, as the last one built shapes them, so that joined letters stay
    /// joined. `None` for a line that font cannot show.
    pub fn lines_before(
        &mut self,
        ask: &glyphcraft_engine::cmd::text_preview_lines::LinesAsk,
    ) -> Vec<Option<glyphcraft_textlayout::strings::StringLine>> {
        OWN.run(|| glyphcraft_engine::cmd::text_preview_lines::lines_before(&mut self.app.session, ask)).unwrap_or_default()
    }

    /// Fires `command` the way a menu does: it may open its dialog, and it acts on the letter and weight one holds (in
    /// Glyphs on the letters selected there).
    pub fn fire(&mut self, command: CommandRef) {
        self.end();
        self.asks.push(Ask::Fire(command));
    }

    /// Begins a change that is shown while it is made: any number of [`PlaceCx::preview`], then [`PlaceCx::commit`] or
    /// [`PlaceCx::cancel`]. Each preview starts from the font as it was at the beginning, so it states the whole change.
    /// Whatever else happens to the font, the letter, the weight or the window commits it first ([`Place::settle`]). `label` is
    /// the English name of the undo step.
    pub fn begin(&mut self, label: &str) {
        self.end();
        *self.change = Some(self.slot);
        self.ended = false;
        self.app.sent.push(Msg::Change(Preview::Begin(craft::i18n::strip_isolates(label))));
    }

    /// Shows the change as `command` makes it. Nothing happens once the change ended.
    pub fn preview(&mut self, command: CommandRef) {
        if self.changing() {
            self.app.sent.push(Msg::Change(Preview::Update(command)));
        }
    }
    pub fn commit(&mut self) {
        if self.changing() {
            *self.change = None;
            self.app.sent.push(Msg::Change(Preview::Commit));
        }
    }
    pub fn cancel(&mut self) {
        if self.changing() {
            *self.change = None;
            self.app.sent.push(Msg::Change(Preview::Cancel));
        }
    }

    /// Whether the change this place began is still open.
    pub fn changing(&self) -> bool {
        *self.change == Some(self.slot)
    }

    /// Commits whatever change is open, and has the window tell the place that began it.
    fn end(&mut self) {
        if self.change.take().is_some() {
            self.app.sent.push(Msg::Change(Preview::Commit));
            self.ended = true;
        }
    }

    /// The masters a weight at `location`, a place on every axis in design units, is made of, with their parts. Empty where
    /// the masters give none.
    pub fn blend(&mut self, location: &[f64]) -> Vec<(String, f64)> {
        let Ok(space) = self.app.session.designspace() else { return Vec::new() };
        shared::weights::blend_at(&self.view.doc.font, &space, location)
    }

    /// [`PlaceCx::blend`] for `style`, which stands at `location`, maybe with others.
    pub fn style_blend(&mut self, style: &glyphcraft_model::Instance, location: &[f64]) -> Vec<(String, f64)> {
        let Ok(space) = self.app.session.designspace() else { return Vec::new() };
        shared::weights::blend_of(&space, Some(style), location)
    }

    /// Seconds since the window opened.
    pub fn now(&self) -> f64 {
        self.app.window.as_ref().map_or(0.0, |ctx| ctx.input(|i| i.time))
    }

    /// Goes to another place in this slot, or in the other one while it shows there, at a thing that place understands.
    pub fn go(&mut self, place: &'static str, at: Value) {
        self.go_at(place, None, at);
    }

    /// [`PlaceCx::go`] at the place `stand` on the axes. In Edit no line moves for a thing that is opened there; without one the
    /// line in use goes to the place.
    pub fn go_at(&mut self, place: &'static str, stand: Option<Stand>, at: Value) {
        self.end();
        self.asks.push(Ask::Go { place, at, stand });
    }

    /// Opens letters in Edit, as they were seen: every place that leads to drawing goes through here.
    pub fn open_in_edit(&mut self, seen: Seen) {
        let Some(first) = seen.letters.first() else { return };
        let mut at = json!({ "glyph": &**first, "tool": seen.tool.unwrap_or("select") });
        if seen.letters.len() > 1 {
            let names: Vec<String> = seen.letters.iter().map(|name| name.to_string()).collect();
            put(&mut at, "glyphs", json!(names));
        }
        if let Some((word, item)) = seen.word {
            put(&mut at, "word", json!(word));
            put(&mut at, "item", json!(item));
            put(&mut at, "features", json!(seen.features));
        }
        if let Some(layer) = seen.layer {
            put(&mut at, "layer", json!(layer));
        }
        if seen.batch {
            put(&mut at, "batch", json!(true));
        }
        let place = seen.place.unwrap_or_else(|| self.stand());
        self.go_at(edit::DEF.id, Some(place), at);
    }

    /// The place Escape leads back to from here. `None` also while Escape has something to end on the canvas first: what
    /// is selected or under way.
    pub fn way_back(&self) -> Option<&'static str> {
        self.back.filter(|_| at_rest(self.app))
    }

    /// Says something at the bottom of the window for a moment.
    pub fn say(&mut self, words: impl Into<String>) {
        self.asks.push(Ask::Say(words.into()));
    }

    /// [`PlaceCx::say`] with a button that opens `letters` in Edit.
    pub fn say_open(&mut self, words: impl Into<String>, letters: Vec<String>) {
        self.asks.push(Ask::SayOpen(words.into(), letters));
    }

    /// [`PlaceCx::say`] with a button called `button` that runs `command`, while the font is as it is now.
    pub fn say_do(&mut self, words: impl Into<String>, button: impl Into<String>, command: CommandRef) {
        self.asks.push(Ask::SayDo(words.into(), button.into(), command));
    }

    /// [`PlaceCx::say`] of the undo step that was just made, with a button that takes it back.
    pub fn say_undo(&mut self, words: impl Into<String>) {
        self.asks.push(Ask::SayUndo(words.into()));
    }

    /// The font as its file has it; `None` for one that was never saved: what it began as is no saved state.
    pub fn saved_font(&self) -> Option<Arc<glyphcraft_model::Font>> {
        self.app.session.active().filter(|doc| doc.path.is_some()).map(|doc| Arc::clone(&doc.saved))
    }

    /// Whether [`PlaceCx::saved_font`] is what was opened and no save: a compiled font or another file that is only read,
    /// until Save As gives it a file of its own.
    pub fn is_as_opened(&self) -> bool {
        self.app.session.active().is_some_and(|doc| doc.view_only())
    }

    /// A person picks the letter `name`, if the font has it. The side that is linked to this one follows.
    pub fn hold(&mut self, name: &str) {
        self.pick_letter(name, true);
    }

    /// [`PlaceCx::hold`] of the first of several letters that are chosen together: Edit has no one letter to open for them.
    pub fn hold_several(&mut self, name: &str) {
        self.pick_letter(name, false);
    }

    fn pick_letter(&mut self, name: &str, one: bool) {
        if self.view.doc.font.glyph(name).is_none() {
            // Edit has nothing to open for what the font lacks, and the letter before is no longer the choice.
            self.picked &= self.edits;
            return;
        }
        self.show_letter(name);
        if self.edits {
            self.asks.push(Ask::Lead(Wish::Bring { name: name.into(), at: None }));
        } else {
            (self.picked, self.passes) = (one, true);
        }
    }

    /// Edit shows the letter `name` as it is at the place `at`, for a panel of it that lists what is drawn in several places.
    pub(in crate::places) fn hold_at(&mut self, name: &Arc<str>, at: Stand) {
        self.asks.push(Ask::Lead(Wish::Bring { name: Arc::clone(name), at: Some(at) }));
    }

    /// Shows the letter `name` in this place alone, which nobody picked: the one before it is gone or not in the list.
    pub fn hold_own(&mut self, name: &str) {
        if !self.edits && self.view.doc.font.glyph(name).is_some() {
            self.show_letter(name);
            self.picked = false;
        }
    }

    fn show_letter(&mut self, name: &str) {
        if *self.glyph != *name {
            self.end();
            self.glyph = name.into();
        }
    }

    /// Where this place stands on the axes. A place that was asked for in this call counts already.
    pub fn stand(&self) -> Stand {
        self.at.clone()
    }

    /// Which going to a place on the axes this one is, told by a number. Going elsewhere and back gives another one, so what is
    /// chosen for as long as one stays keeps the number it was chosen in. A change of the font that takes the place along
    /// leaves the number.
    pub fn visit(&self) -> u64 {
        self.visit
    }

    /// Whether the place on the axes is that of a line in Edit.
    pub fn is_led(&self) -> bool {
        self.line.is_some()
    }

    /// Goes to another place on the axes. In Edit, and in a screen that is linked beside it, the line in use goes there. One can
    /// go to where one stands already: that counts as well ([`PlaceCx::visit`]).
    pub fn move_to(&mut self, to: Stand) {
        self.go_to(to, false);
    }

    /// [`PlaceCx::move_to`] while a value is dragged, once in every pass. A line shows the place, and has it when the drag ends.
    pub fn drag_to(&mut self, to: Stand) {
        self.go_to(to, true);
    }

    fn go_to(&mut self, to: Stand, drag: bool) {
        let to = to.settled(&self.view.doc.font);
        // The state gives this number to the going, and another one to each further going in this call.
        self.visit = self.app.view.state.next_id().max(self.visit.saturating_add(1));
        if self.line.is_some() {
            self.asks.push(Ask::Lead(Wish::Move { line: self.line, to: to.clone(), drag, visit: self.visit }));
        }
        self.at_place(to);
    }

    fn at_place(&mut self, to: Stand) {
        if to != self.at {
            self.end();
            self.view = self.view_at(&to);
            self.at = to;
        }
    }

    /// The state of the window has `edit` of this side: all that is read and written through this value from now on is of the line in
    /// use there, and the letter is the glyph one works on. Without one the letter stays.
    pub(in crate::places) fn stands(&mut self, edit: &glyphcraft_window::edit::Edit) {
        let (Some(line), Some(at)) = (edit.line_in_use(), edit.stand()) else { return };
        self.line = Some(line);
        self.at_place(at.clone());
        if let Some(glyph) = edit.glyph().filter(|name| self.view.doc.font.glyph(name).is_some()) {
            self.show_letter(glyph);
        }
    }

    /// Where the thing is to be opened that Edit is asked for ([`Place::open`]). It is said once.
    pub(in crate::places) fn take_asked(&mut self) -> Option<Stand> {
        self.asked.take()
    }

    /// [`PlaceCx::move_to`] to where the master `id` is drawn.
    pub fn move_to_master(&mut self, id: &str) {
        if let Some(to) = Stand::at_master(&self.view.doc.font, id) {
            self.move_to(to);
        }
    }

    /// The font at any place on its axes ([`Rows::view`]). It holds nothing: [`PlaceCx::view`] stays where it is.
    pub fn view_at(&self, stand: &Stand) -> View {
        let (rows, View { doc, store, .. }) = (self.rows, self.drawing.as_ref().unwrap_or(&self.view));
        let there = rows.view(doc, store, stand, || doc.space());
        if self.drawing.is_some() { there.finished() } else { there }
    }

    /// Shows something with the finished font ([`View::finished`]), wherever on the axes it reads it. Nothing in it goes to
    /// another place.
    fn finished<R>(&mut self, show: impl FnOnce(&mut Self) -> R) -> R {
        let there = self.view.finished();
        let own = std::mem::replace(&mut self.view, there);
        let before = self.drawing.replace(own.clone());
        let out = show(self);
        (self.view, self.drawing) = (own, before);
        out
    }

    /// Shows something with the font at another place on its axes than this screen has. Nothing in it goes to another place.
    fn seeing<R>(&mut self, at: &Stand, show: impl FnOnce(&mut Self) -> R) -> R {
        let there = self.view_at(at);
        let own = std::mem::replace(&mut self.view, there);
        let out = show(self);
        self.view = own;
        out
    }

    /// A section of a pane with its title, which folds it. `held` writes the title in the accent. `add` draws the
    /// section while it is open.
    pub fn section(&mut self, ui: &mut Ui, id: &'static str, head: &str, count: Option<usize>, held: bool, add: impl FnOnce(&mut Ui, &mut Self)) {
        let folded = (self.folded)(id);
        self.all_fold(id, folded, |all| all);
        self.fold(ui, id, (head, "", count, held), folded, !folded, add);
    }

    /// [`PlaceCx::section`] whose title names something not everybody knows: `tip` says what it is, and may be empty.
    pub fn told_section(
        &mut self,
        ui: &mut Ui,
        id: &'static str,
        (head, tip): (&str, &str),
        count: Option<usize>,
        add: impl FnOnce(&mut Ui, &mut Self),
    ) {
        let folded = (self.folded)(id);
        self.all_fold(id, folded, |all| all);
        self.fold(ui, id, (head, tip, count, false), folded, !folded, add);
    }

    /// A section that is folded until the person opens it, for what one seldom needs.
    pub fn folded_section(&mut self, ui: &mut Ui, id: &'static str, head: &str, add: impl FnOnce(&mut Ui, &mut Self)) {
        self.folded_count(ui, id, head, None, add);
    }

    /// [`PlaceCx::folded_section`] with a number at its title.
    pub fn folded_count(&mut self, ui: &mut Ui, id: &'static str, head: &str, count: Option<usize>, add: impl FnOnce(&mut Ui, &mut Self)) {
        // The window keeps the sections that are not as they began: here the open ones.
        let open = (self.folded)(id);
        self.all_fold(id, open, |all| !all);
        self.fold(ui, id, (head, "", count, false), !open, !open, add);
    }

    /// Folds or opens the section `id` while all of them are to be. `kept` is what the window keeps of it now, `wanted`
    /// what it keeps of one that is folded (`true`) or open.
    fn all_fold(&mut self, id: &'static str, kept: bool, wanted: impl Fn(bool) -> bool) {
        if let Some(to) = self.folding.map(wanted).filter(|to| *to != kept) {
            self.asks.push(Ask::Fold { section: id, folded: to });
        }
    }

    /// `pressed`: what the window keeps of the section once its title was pressed.
    fn fold(
        &mut self,
        ui: &mut Ui,
        id: &'static str,
        (head, tip, count, held): (&str, &str, Option<usize>, bool),
        folded: bool,
        pressed: bool,
        add: impl FnOnce(&mut Ui, &mut Self),
    ) {
        ui.push_id(id, |ui| {
            inset(ui, tokens::gap::L, |ui| {
                ui.add_space(tokens::gap::M + 2.0);
                if kit::title(ui, head, tip, count, folded, held) {
                    self.asks.push(Ask::Fold { section: id, folded: pressed });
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

    /// This place shows the controls of `panel` among its own in this pass, so its view model is to be filled. Needed only
    /// for a model that asks [`crate::app::ViewState::panel_shows`].
    pub fn fills(&mut self, panel: crate::shell::dock::PanelId) {
        frame::panels::fill(self.app, panel);
    }

    /// Opens a file window for one path. `then` makes the message for the path, which runs on the font that shows now,
    /// also when another font or place is in front by the time it is chosen. `no_window` is said when the system has no
    /// such window.
    pub fn pick(&mut self, request: PickRequest, no_window: &str, then: impl Fn(PathBuf) -> Option<Msg> + 'static) {
        let app = &mut *self.app;
        app.picks.pick(&app.host, &app.session, request, no_window, then);
    }

    /// [`PlaceCx::pick`] for a path that this place takes itself: it is shown at `at` with the path under `key`.
    pub fn pick_for(&mut self, request: PickRequest, no_window: &str, key: &'static str, mut at: Value) {
        put(&mut at, "place", self.place);
        put(&mut at, "second", self.second);
        self.pick(request, no_window, move |path| {
            let mut at = at.clone();
            put(&mut at, key, path.to_string_lossy());
            Some(Msg::Shell(CommandRef::with_params("places.go", at)))
        });
    }

    /// The whole app, for places that show parts of the old window (Edit, Glyphs). A new place does without it: what
    /// it lacks belongs into this type.
    pub fn old_window(&mut self) -> &mut GlyphCraftApp {
        self.app
    }
}

/// Nothing is selected or under way on the canvas.
fn at_rest(app: &GlyphCraftApp) -> bool {
    app.session.interaction().is_none() && app.view.selected().selection.is_empty() && !crate::canvas::text::text_mode(&app.view)
}

/// Sets `key` of a JSON object; does nothing to a value of another kind.
pub(crate) fn put(object: &mut Value, key: &str, value: impl Into<Value>) {
    if let Some(object) = object.as_object_mut() {
        object.insert(key.into(), value.into());
    }
}

/// Lays `add` out between two margins of `side` points, over the width that is left.
pub fn inset<R>(ui: &mut Ui, side: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let room = ui.available_rect_before_wrap();
    let rect = Rect::from_min_max(egui::pos2(room.left() + side, room.top()), egui::pos2(room.right() - side, room.bottom()));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(kit::way::layout(egui::Layout::top_down(egui::Align::Min))));
    child.spacing_mut().item_spacing = egui::Vec2::ZERO;
    let out = add(&mut child);
    let used = child.min_rect().height();
    ui.allocate_space(egui::vec2(room.width(), used));
    out
}

#[cfg(test)]
mod from_right_tests;
#[cfg(test)]
pub(crate) mod panels_tests;
#[cfg(test)]
mod set_tests;
#[cfg(test)]
pub mod testing;
