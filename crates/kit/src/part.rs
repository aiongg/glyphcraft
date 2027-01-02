//! The interface of what the shell shows, and what the app registers.

use egui::Ui;
use serde_json::Value;

use crate::cx::Cx;
use crate::engine::Session;
use crate::tongue::Label;

/// A panel, a window's or dialog's content, a right half of the control bar, the page, the overview. The value holds what
/// the part itself has to remember, such as what is typed into its search field; there is one for each window.
pub trait Part {
    /// Draws the part into `ui` and asks `cx` for what the person did.
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>);

    /// Options of the whole action of a dialog, such as *Add missing glyphs*: they stand in the row of its buttons, at the
    /// left.
    fn options(&mut self, _ui: &mut Ui, _cx: &Cx<'_>) {}

    /// The title of a dialog when it is not its name in the list. It has to be known when the dialog opens. A question has it
    /// as its first line: `23 glyphs use A`.
    fn title(&mut self, _cx: &Cx<'_>) -> Option<Label<'static>> {
        None
    }

    /// How much room a dialog takes when it opens.
    fn room(&self) -> Room {
        Room::Size([440.0, 300.0])
    }

    /// Whether a dialog lets the other windows of the app be used for now; otherwise they wait until it is closed.
    fn stands_aside(&self) -> bool {
        false
    }

    /// Whether a button at the foot of a dialog can be pressed; otherwise it is gray, and Return does nothing.
    fn ready(&self, _button: &str, _cx: &Cx<'_>) -> bool {
        true
    }

    /// Other words for a button at the foot of a dialog than those of the list. [`Part::ready`] and [`Part::press`] get those
    /// of the list all the same. An empty one leaves the button out.
    fn label(&self, _button: &str, _cx: &Cx<'_>) -> Option<Label<'static>> {
        None
    }

    /// A button at the foot of a dialog was pressed. `false` keeps the dialog open.
    fn press(&mut self, _button: &str, _cx: &Cx<'_>) -> bool {
        true
    }

    /// Esc was pressed in a dialog. `true` when something open inside it took the key, such as a search: the dialog stays.
    fn escape(&mut self) -> bool {
        false
    }

    /// The part goes without one of its buttons: by Esc, the close button of the window, ⌘W, or because its font closes. What
    /// it was showing in the font is taken back here.
    fn closed(&mut self, _cx: &Cx<'_>) {}

    /// Whether the next step of Undo (`back`) or Redo in this window is a change that only the part holds, not the font: a rule
    /// that says too little yet to stand there. The steps of the font are the shell's.
    fn has_step(&self, _back: bool, _cx: &Cx<'_>) -> bool {
        false
    }

    /// Takes that change back, or makes it again.
    fn step(&mut self, _back: bool, _cx: &Cx<'_>) {}

    /// The question before a window closes over work that is in no font, such as `Close Trace Pages?`. The shell shows it, also
    /// before the app quits or the font closes.
    fn asks_to_close(&self) -> Option<Label<'static>> {
        None
    }

    /// What was typed into the part and is not in the font yet, by name. An agent does not close or quit over it.
    fn held_texts(&self) -> Vec<String> {
        Vec::new()
    }
}

thread_local! {
    static ALL_KEYS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// While a part waits for a combination, such as a new shortcut, no key runs a command. The part says so in every frame it is
/// drawn, and takes it back when it is closed.
pub fn take_all_keys(on: bool) {
    ALL_KEYS.set(on);
}

pub fn all_keys_taken() -> bool {
    ALL_KEYS.get()
}

/// What stands in a question the shell asks by itself: what another format would lose (23.5.6), Revert (23.5.9), a file
/// that changed outside (23.5.12). The shell has the dialog and does what its buttons say.
pub trait Asked {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>);

    /// Whether the box of the question is ticked.
    fn ticked(&self) -> bool {
        false
    }
}

/// The room of a dialog, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Room {
    /// This width, and as high as what it shows, up to this height: a list that is longer scrolls. It can be made larger.
    Size([f32; 2]),
    /// This width, and as high as what it shows, however much that is: for a question or a few fields.
    Wide(f32),
}

/// How a part is made, by its number in the feature list (`20.1.6`).
#[derive(Clone, Copy)]
pub struct PartDef {
    pub id: &'static str,
    pub make: fn() -> Box<dyn Part>,
}

impl PartDef {
    pub const fn new(id: &'static str, make: fn() -> Box<dyn Part>) -> PartDef {
        PartDef { id, make }
    }
}

/// A right half of the control bar and when it shows. The first of the registry that applies is shown.
#[derive(Clone, Copy)]
pub struct BarDef {
    pub id: &'static str,
    pub applies: fn(&Cx<'_>) -> bool,
    pub make: fn() -> Box<dyn Part>,
}

/// Whether a menu row can be used now, and its check mark.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowState {
    pub enabled: bool,
    pub checked: Option<bool>,
}

impl RowState {
    pub const ON: RowState = RowState { enabled: true, checked: None };
    pub const OFF: RowState = RowState { enabled: false, checked: None };
}

/// What a menu row does. A row nobody registered is there and gray.
#[derive(Clone, Copy)]
pub struct RowDef {
    /// The row's id in the list: `path.remove-overlap`.
    pub row: &'static str,
    pub state: fn(&Cx<'_>) -> RowState,
    pub run: fn(&Cx<'_>),
    /// What a gray row says when the pointer is over it: `Select a node first`.
    pub needs: &'static str,
    /// What the label names at its end: `Offset Curve` in *Rerun: Offset Curve*.
    pub names: fn(&Cx<'_>) -> Option<&'static str>,
}

impl RowDef {
    /// A row that can always be used.
    pub const fn new(row: &'static str, run: fn(&Cx<'_>)) -> RowDef {
        RowDef { row, state: |_| RowState::ON, run, needs: "", names: |_| None }
    }

    /// A row that can be used while `state` says so.
    pub const fn when(self, state: fn(&Cx<'_>) -> RowState) -> RowDef {
        RowDef { state, ..self }
    }

    /// Says why the row is gray when it is.
    pub const fn needs(self, needs: &'static str) -> RowDef {
        RowDef { needs, ..self }
    }

    /// Lets the label name something at its end, after a colon.
    pub const fn names(self, names: fn(&Cx<'_>) -> Option<&'static str>) -> RowDef {
        RowDef { names, ..self }
    }
}

/// What the app puts into the window. The shell knows none of it by name.
#[derive(Clone, Default)]
pub struct Registry {
    /// Makes what stands in such a question, from what it is about: `{"kind": …}`.
    pub asked: Option<fn(&Value) -> Box<dyn Asked>>,
    /// Panels, windows and dialogs. One of the list that is missing here shows its headings and rows.
    pub parts: Vec<PartDef>,
    pub bars: Vec<BarDef>,
    pub rows: Vec<RowDef>,
    /// The rows with a check mark that are on in a new window.
    pub on_at_start: Vec<&'static str>,
    /// Run after every frame that is drawn, for what the window does by itself after a change, such as taking it to other
    /// glyphs. It gives what the window says, if anything.
    pub follow: Option<Follow>,
    /// Run in the window of a font with every frame, whatever it shows, for work on the font beside the window.
    pub beside: Vec<fn(&Ui, &Cx<'_>)>,
    /// Run once when the app starts, after the settings are read. A menu row's state can't ask for them.
    pub begin: Vec<fn(&Session)>,
    /// Looks for something in the background when the app starts, after the settings are read. What it sends is the number
    /// of a dialog to open; it calls `wake` after it sent one.
    pub look_out: Option<LookOut>,
    /// The left half of the control bar: the letter.
    pub letter_bar: Option<fn() -> Box<dyn Part>>,
    /// A tab with lines, and the Glyphs view.
    pub canvas: Option<fn() -> Box<dyn Part>>,
    pub glyphs: Option<fn() -> Box<dyn Part>>,
    /// What stands in the place of the panel Glyphs while the Glyphs view is seen.
    pub sidebar: Option<fn() -> Box<dyn Part>>,
    /// What the question about a file with several fonts shows, made from the question as the engine asks it.
    pub fonts_in_file: Option<fn(&Value) -> Box<dyn FontsInFile>>,
}

/// The fonts of a file, to tick (23.5.4). The shell asks about them and has the dialog; a part shows them.
pub trait FontsInFile {
    fn show(&mut self, ui: &mut Ui);

    /// The places of the ticked ones among the fonts, in their order.
    fn taken(&self) -> Vec<usize>;
}

/// [`Registry::follow`].
pub type Follow = fn(&mut Session, &glyphcraft_state::Desk, &mut glyphcraft_state::Stand) -> Option<String>;

/// [`Registry::look_out`].
pub type LookOut = fn(&mut Session, Box<dyn Fn() + Send>) -> Option<std::sync::mpsc::Receiver<&'static str>>;

impl Registry {
    /// Whether the panel, window or dialog with this number is built.
    pub fn has(&self, id: &str) -> bool {
        self.parts.iter().any(|def| def.id == id)
    }
}

/// One step of a change that is seen while the pointer is still down. It becomes one step of Undo.
#[derive(Clone, Debug)]
pub enum Live {
    Begin(String),
    Preview(String, Value),
    Commit,
    Cancel,
}
