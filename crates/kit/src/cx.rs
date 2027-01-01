//! What a part gets each time it is drawn: the font and the window to read, and a list of wishes. Asking changes nothing
//! at once; the shell carries the wishes out when everything is drawn, in their order. So a part can ask while it still
//! reads the font.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use glyphcraft_engine::beside::About;
use glyphcraft_engine::model::{Font, LayerSide};
use glyphcraft_engine::{BaseSession, DocState, EngineError, Session};
use glyphcraft_state::{Caret, Desk, Drawing, Place, Stand, Tab, Tool};
use serde_json::Value;

use crate::dialog::{Dialog, Given, Show};
use crate::letters::Letters;
use crate::part::Live;

/// The row that turns full screen on and off.
pub const FULL_SCREEN: &str = "view.enter-full-screen";
/// Why something that changes the letter can't be done while the mask of a picture is open.
pub const NOT_IN_MASK: &str = "Not in a mask";
/// The same while the background of a drawing is open.
pub const NOT_IN_BACKGROUND: &str = "Not in a background";
/// Why the pair at the cursor can't be kerned.
pub const TWO_MASTERS: &str = "These letters are in two masters. Kerning belongs to one master.";

/// What the field that has the keys says of itself.
#[derive(Clone, Debug, PartialEq)]
pub enum Held {
    /// It keeps what is typed until it is left, for what it is about, such as the names of glyphs.
    For(String),
    /// It gives each key at once, as a search does.
    Nothing,
}

/// What the fields of a window said while they were drawn.
#[derive(Default)]
pub struct Said {
    /// One gave its text.
    pub given: bool,
    /// The one that has the keys; `None` when it says nothing.
    pub field: Option<Held>,
}

thread_local! {
    static GIVEN: Cell<bool> = const { Cell::new(false) };
    static FIELD: RefCell<Option<Held>> = const { RefCell::new(None) };
}

/// A field gave its text.
pub fn give() {
    GIVEN.set(true);
}

/// The field that has the keys says what it holds.
pub fn hold(held: Held) {
    FIELD.set(Some(held));
}

/// What the fields said since the last call.
pub fn take_said() -> Said {
    Said { given: GIVEN.take(), field: FIELD.take() }
}

/// Draws a window of the system or a panel within another one: what the fields of that said so far is kept from it, and what those
/// in it say ends with it.
pub fn apart<R>(draw: impl FnOnce() -> R) -> R {
    let before = take_said();
    let out = draw();
    GIVEN.set(before.given);
    FIELD.set(before.field);
    out
}

/// Something the shell does after the window is drawn.
pub enum Ask {
    /// An engine command.
    Run(&'static str, Value),
    Live(Live),
    /// Somebody clicked or pressed a key: a message at a field has been seen.
    Heard,
    /// A menu row, by its id.
    Row(String),
    /// Changes tabs, lines, the tool or the selection.
    Desk(DeskAsk),
    /// Changes the tabs of another open font, in its window.
    DeskOf(u64, DeskAsk),
    /// Works with the session itself, for what is more than one command. Gives what to say, if anything.
    Work(Box<dyn Again<Option<String>>>),
    /// The same for what was typed, with what it is about ([`Cx::typed`]).
    Typed(About, Box<dyn Again<Option<String>>>),
    /// The same for what changes no font ([`Cx::look`]).
    Look(WorkAsk),
    /// The same for what the pointer does to a drawing ([`Cx::hand`]).
    Hand(WorkAsk),
    /// Ask for a file, then do something with it on the session, with this window's font in front.
    Pick(FilePick, PickAsk),
    /// Ask for one or more files, then for what happens with them.
    PickFiles(FilePick, FilesAsk),
    /// Asks for a folder, under this title.
    PickFolder(String, PickAsk),
    /// Opens a panel, a window or a dialog by its number.
    Open(&'static str),
    /// Closes it.
    Close(&'static str),
    /// Says something at the foot of the window.
    Say(String),
    /// The same with a button, and what it does.
    SayWith(String, String, Then),
    /// Runs an engine command for what was entered in a field: what it refuses is said under the field of this name.
    Enter(String, &'static str, Value),
    /// Works with the session as [`Ask::Work`]; it gives what is asked for afterwards.
    WorkThen(Box<dyn Again<Then>>),
    /// Runs a command that can take longer than a second ([`Cx::slow`]).
    Slow(Slow),
    Aside(crate::aside::Aside),
    /// Asks for a folder, under this title, then for what happens with it.
    PickFolderThen(String, FilesAsk),
    /// Shows a file in the file manager of the system.
    ShowInFolder(PathBuf),
    /// A file, for the app the system opens it with.
    OpenFile(PathBuf),
    /// A page of the web, for the browser.
    OpenPage(String),
}

/// The file window a part asks for ([`Cx::pick`]).
#[derive(Clone, Debug, Default)]
pub struct FilePick {
    /// It asks where to save, not what to open.
    pub saves: bool,
    pub title: String,
    /// The kinds of file, each with its name and its endings without the dot. The first ending is added to a new name.
    pub kinds: Vec<(String, Vec<&'static str>)>,
    /// The name a file to save starts with.
    pub name: Option<String>,
}

type DeskAsk = Box<dyn FnOnce(&mut Desk, &mut Stand)>;
/// What happens with the file that was chosen. It gives what the window says at its foot, if anything.
pub type PickAsk = Box<dyn FnOnce(&mut Session, &Path) -> Option<String>>;
/// What a part asks for once files are chosen.
pub type FilesAsk = Box<dyn FnOnce(&Cx<'_>, Vec<PathBuf>)>;
/// What a part asks for later.
pub type Then = Box<dyn FnOnce(&Cx<'_>)>;
type WorkAsk = Box<dyn FnOnce(&mut Session, &mut Desk, &mut Stand) -> Option<String>>;

/// Work that can be done a second time: what was typed is, when the font couldn't be changed the first time.
pub trait Again<R> {
    fn run(self: Box<Self>, session: &mut Session, desk: &mut Desk, stand: &mut Stand) -> R;
    fn again(&self) -> Box<dyn Again<R>>;
}

impl<R: 'static, F: FnOnce(&mut Session, &mut Desk, &mut Stand) -> R + Clone + 'static> Again<R> for F {
    fn run(self: Box<Self>, session: &mut Session, desk: &mut Desk, stand: &mut Stand) -> R {
        self(session, desk, stand)
    }

    fn again(&self) -> Box<dyn Again<R>> {
        Box::new(self.clone())
    }
}

/// A command that can take longer than a second. It works on a copy of the font on a thread of its own; the foot of the window
/// says its name and how far it is, and can stop it. The font gets all it did in the end, or nothing.
pub struct Slow {
    /// What the foot of the window calls it, and the log.
    pub name: String,
    pub command: &'static str,
    /// It runs more than one command.
    pub several: bool,
    /// The share of the work that the command counts, from 0 to 1. The rest comes after what it counts.
    pub counted: f64,
    pub run: Box<dyn FnOnce(&mut BaseSession) -> Result<Value, EngineError> + Send>,
    pub then: SlowThen,
}

/// What is done with the answer. Not called after a stop.
pub enum SlowThen {
    /// Gives what the window says.
    Say(SlowSay),
    /// Gives what is asked for next.
    Ask(Box<dyn FnOnce(Result<Value, EngineError>, &mut Stand) -> Then>),
}

type SlowSay = Box<dyn FnOnce(Result<Value, EngineError>, &mut Desk, &mut Stand) -> Option<String>>;

impl Slow {
    /// One command, which counts all of its work and says nothing but why it failed.
    pub fn new(name: impl Into<String>, command: &'static str, params: Value) -> Slow {
        let run = move |session: &mut BaseSession| session.execute(command, &params);
        Slow {
            name: name.into(),
            command,
            several: false,
            counted: 1.0,
            run: Box::new(run),
            then: SlowThen::Say(Box::new(|done, _, _| done.err().map(|e| plain(&e)))),
        }
    }

    /// Does `then` with the answer.
    #[must_use]
    pub fn then(self, then: impl FnOnce(Result<Value, EngineError>, &mut Desk, &mut Stand) -> Option<String> + 'static) -> Slow {
        Slow { then: SlowThen::Say(Box::new(then)), ..self }
    }

    /// Asks for what `then` gives for the answer.
    #[must_use]
    pub fn then_ask(self, then: impl FnOnce(Result<Value, EngineError>, &mut Stand) -> Then + 'static) -> Slow {
        Slow { then: SlowThen::Ask(Box::new(then)), ..self }
    }
}

/// Why the engine refused something, in words for the person at the window: without the names of the command and of its
/// parameter.
pub fn plain(error: &glyphcraft_engine::EngineError) -> String {
    let (command, words) = match error {
        glyphcraft_engine::EngineError::BadParams { command, message } => (command.clone(), message.clone()),
        glyphcraft_engine::EngineError::Disabled(command, why) => (command.clone(), why.clone()),
        other => (String::new(), other.to_string()),
    };
    // A step of several is refused as "step 0 (`its.command`) failed: its.command: why".
    let step = words.strip_prefix("step ").and_then(|rest| rest.split_once(" (`")?.1.split_once("`) failed: "));
    let command = step.map_or(&*command, |(command, _)| command);
    let own = step.map_or(&*words, |(command, why)| why.strip_prefix(command).and_then(|why| why.strip_prefix(": ")).unwrap_or(why));
    let own = why_not(own)
        .strip_prefix('`')
        .and_then(|rest| rest.split_once("`: "))
        .filter(|(name, _)| !name.contains(' ') || name.contains("` in glyph `"))
        .map_or(why_not(own), |(_, own)| own);
    sentence(&as_in_window(command, own))
}

/// The reason alone of "`its.command` is not available: why".
pub fn why_not(words: &str) -> &str {
    let refused = words.strip_prefix('`').and_then(|rest| rest.split_once("` is not available: "));
    refused.filter(|(command, _)| command.contains('.') && !command.contains(' ')).map_or(words, |(_, why)| why)
}

/// The one place where the engine's names of parameters become the names the window has for their fields.
fn as_in_window(command: &str, words: &str) -> String {
    if words.starts_with("`unicodes` must hold code points") {
        return "A code is something like 0041".to_owned();
    }
    let value = match command {
        "spacing.setLeftSidebearing" => "Left",
        "spacing.setRightSidebearing" => "Right",
        "spacing.setWidth" => "Width",
        _ if command.starts_with("kerning.") => "Kerning",
        _ => "The number",
    };
    let (wide, high) = if command.starts_with("selection.") { ("W", "H") } else { ("Width", "Height") };
    let names = [
        ("value", value),
        ("width", wide),
        ("height", high),
        ("x", "X"),
        ("y", "Y"),
        ("lsb", "Left"),
        ("rsb", "Right"),
        ("unicodes", "Unicode"),
        ("newName", "Name"),
        ("name", "Name"),
        ("group", "Group"),
        ("amount", "The step"),
        ("angle", "Angle"),
        ("size", "Size"),
        ("radius", "Radius"),
        ("position", "Position"),
        ("tolerance", "Tolerance"),
    ];
    names.iter().fold(words.to_owned(), |words, (name, window)| words.replace(&format!("`{name}`"), window))
}

/// Whether `name` is made of a character code, such as `uni0416`: a finished font has it where the source had a name in words.
pub fn is_code_name(name: &str) -> bool {
    let digits = name.strip_prefix("uni").or_else(|| name.strip_prefix('u')).unwrap_or_default();
    (4..=6).contains(&digits.len()) && digits.bytes().all(|byte| byte.is_ascii_digit() || (b'A'..=b'F').contains(&byte))
}

/// A sentence of the engine as the window shows it: with a capital at the start and names in quotation marks.
pub fn sentence(words: &str) -> String {
    let words = quoted(&without_places(words));
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

/// `words` without the numbers of nodes: `the stem at node [3, 0]` says nothing to the person who sees the letter.
fn without_places(words: &str) -> String {
    const AT: &str = " at node [";
    let mut out = words.to_owned();
    while let Some((before, rest)) = out.split_once(AT) {
        let Some((_, after)) = rest.split_once(']') else { break };
        out = format!("{before}{after}");
    }
    // What stands before the reason, as `[3, 0]: why`.
    match out.strip_prefix('[').and_then(|rest| rest.split_once("]: ")) {
        Some((place, why)) if place.chars().all(|c| c.is_ascii_digit() || matches!(c, ',' | ' ')) => why.to_owned(),
        _ => out,
    }
}

/// The engine sets names between backticks; the window shows them in quotation marks.
pub fn quoted(words: &str) -> String {
    let mut opens = false;
    let mark = |letter| {
        if letter != '`' {
            return letter;
        }
        opens = !opens;
        if opens { '“' } else { '”' }
    };
    words.chars().map(mark).collect()
}

/// What a part reads and asks for.
pub struct Cx<'a> {
    /// The font of this window; `None` on the start screen.
    doc: Option<&'a DocState>,
    pub desk: &'a Desk,
    /// What this window shows: its tab, tool and switches.
    pub stand: &'a Stand,
    pub letters: &'a Letters,
    asks: &'a RefCell<Vec<Ask>>,
    dialogs: Show,
}

impl<'a> Cx<'a> {
    pub fn new(
        doc: Option<&'a DocState>,
        desk: &'a Desk,
        stand: &'a Stand,
        letters: &'a Letters,
        asks: &'a RefCell<Vec<Ask>>,
        dialogs: Show,
    ) -> Cx<'a> {
        Cx { doc, desk, stand, letters, asks, dialogs }
    }

    /// Shows a dialog of a part's own for one frame, such as the one before all shortcuts are replaced. `body` can run more
    /// than once: the first time only to measure it.
    pub fn dialog(&self, ui: &mut egui::Ui, dialog: &Dialog, mut body: impl FnMut(&mut egui::Ui)) -> Given {
        (self.dialogs)(ui, dialog, &mut body)
    }

    pub fn doc(&self) -> Option<&'a DocState> {
        self.doc
    }

    pub fn font(&self) -> Option<&'a Font> {
        self.doc().map(|doc| &*doc.font)
    }

    /// The tab this window shows; `None` in the Glyphs view.
    pub fn tab(&self) -> Option<&'a Tab> {
        self.desk.front(self.stand.front)
    }

    /// The letter in hand: the open one of the tab, or the one selected in the Glyphs view.
    pub fn letter(&self) -> Option<&'a str> {
        match self.tab() {
            Some(tab) => tab.open_letter(),
            None => self.stand.picked.first().filter(|_| self.stand.picked.len() == 1).map(String::as_str),
        }
    }

    /// The glyphs of the letters that are selected in the text with the Text tool; empty when none are. A command for several
    /// glyphs acts on them as on those selected in the Glyphs view.
    pub fn selected_letters(&self) -> std::collections::BTreeSet<String> {
        let Some((tab, font)) = self.tab().filter(|_| self.tool() == Tool::Text).zip(self.font()) else { return Default::default() };
        let names = tab.selected_letters().into_iter().flatten().filter_map(|place| tab.letter(place));
        names.filter(|name| font.glyph(name).is_some()).map(str::to_owned).collect()
    }

    /// The letter whose own steps Undo takes back and History lists. `None` in the Glyphs view, in a tab without a letter, and
    /// while several letters are selected in the text: there it is every step of the font.
    pub fn letter_with_steps(&self) -> Option<&'a str> {
        self.tab()?.open_letter().filter(|_| self.selected_letters().len() < 2)
    }

    /// The line one works in: while one types the cursor's, which may have no letter yet, else the open letter's.
    pub fn line_now(&self) -> Option<usize> {
        let tab = self.tab()?;
        Some(if self.types_line() { tab.caret().line } else { tab.line_now() })
    }

    /// The id of the master in hand: that of the line one works in, or that of the Glyphs view; else the font's first.
    pub fn master(&self) -> Option<&'a str> {
        let font = self.font()?;
        let chosen = match self.tab() {
            Some(tab) => {
                let typed = tab.text_selection().filter(|_| self.tool() == Tool::Text).map(|(from, _)| Place { line: from.line, letter: from.at });
                let line = self.line_now()?;
                match typed.or(tab.open_place().filter(|place| place.line == line)) {
                    Some(place) => return self.master_at(place),
                    None => tab.lines().get(line).and_then(|line| line.master.as_deref()),
                }
            }
            None => self.stand.master.as_deref(),
        };
        chosen.filter(|id| font.master(id).is_ok()).or_else(|| font.masters.first().map(|master| master.id.as_str()))
    }

    /// The id of the master a letter of the tab is shown in: its own, else that of its line, else the font's first.
    pub fn master_at(&self, place: Place) -> Option<&'a str> {
        let (font, line) = (self.font()?, self.tab()?.lines().get(place.line)?);
        let known = |id: &&str| font.master(id).is_ok();
        let own = line.own.get(&place.letter).map(String::as_str).filter(known);
        own.or(line.master.as_deref().filter(known)).or_else(|| font.masters.first().map(|master| master.id.as_str()))
    }

    /// The id of the master that the two letters at a cursor share; where there is only one letter, that one's. `None` between
    /// two masters: kerning belongs to one.
    pub fn master_beside(&self, caret: Caret) -> Option<&'a str> {
        let at = |letter| self.tab()?.letter(Place { line: caret.line, letter }).and_then(|_| self.master_at(Place { line: caret.line, letter }));
        match (caret.at.checked_sub(1).and_then(at), at(caret.at)) {
            (Some(before), Some(after)) => (before == after).then_some(before),
            (one, other) => one.or(other).or_else(|| self.master()),
        }
    }

    /// The id of the layer of the open letter that is worked on: the one chosen with [`Tab::open_drawing`] while
    /// the letter has it for the master in hand, else the master's.
    pub fn layer(&self) -> Option<&'a str> {
        self.layer_in(self.master()?)
    }

    fn layer_in(&self, master: &'a str) -> Option<&'a str> {
        let chosen = || {
            let tab = self.tab()?;
            let id = tab.drawing()?.layer.as_deref()?;
            let glyph = self.font()?.glyph(tab.open_letter()?)?;
            glyph.layers.iter().find(|layer| layer.id == id && (layer.master == master || layer.is_for_all_masters())).map(|layer| layer.id.as_str())
        };
        Some(chosen().unwrap_or(master))
    }

    /// The side of [`Cx::layer`] that is worked on. Every command that takes a `side` gets this one.
    pub fn side(&self) -> LayerSide {
        let Some(drawing) = self.tab().and_then(|tab| tab.drawing()) else { return LayerSide::default() };
        // The master's own picture can have a mask too, and that one was never opened.
        if drawing.mask && !self.has_layer_of(drawing) { drawing.side().of_image() } else { drawing.side() }
    }

    /// Whether the open letter has the layer `drawing` names: it may have been deleted, or another master is shown.
    fn has_layer_of(&self, drawing: &Drawing) -> bool {
        // The open letter's own master, not the one in hand, which depends on this.
        let shown = || self.layer_in(self.master_at(self.tab()?.open_place()?)?);
        drawing.layer.is_none() || drawing.layer.as_deref() == shown()
    }

    /// Whether something behind [`Cx::layer`] is worked on: its background, or the mask of a picture.
    pub fn in_background(&self) -> bool {
        !self.side().is_outline()
    }

    pub fn in_mask(&self) -> bool {
        self.side().is_mask()
    }

    /// Whether the drawing that is worked on is a background: the one a drawing holds itself, or a layer of its own.
    pub fn background_open(&self) -> bool {
        // The open letter's own master, not the one in hand: that one depends on whether the Text tool types into the line,
        // and so on this.
        let layer = || self.layer_in(self.master_at(self.tab()?.open_place()?)?);
        self.in_background()
            || layer().zip(self.font()).zip(self.letter()).is_some_and(|((id, font), letter)| {
                font.glyph(letter).and_then(|glyph| glyph.layers.iter().find(|layer| layer.id == id)).is_some_and(|layer| layer.is_background_layer())
            })
    }

    /// Whether the Text tool types into the line. While a background is open it types into that.
    pub fn types_line(&self) -> bool {
        self.tool() == Tool::Text && !(self.tab().is_some_and(|tab| tab.open_place().is_some()) && self.background_open())
    }

    pub fn tool(&self) -> Tool {
        self.stand.tool
    }

    /// Whether a menu row with a check mark is on in this window.
    pub fn is_on(&self, row: &str) -> bool {
        self.stand.on.contains(row)
    }

    pub fn ask(&self, ask: Ask) {
        self.asks.borrow_mut().push(ask);
    }

    /// Runs an engine command. What it refuses is said at the foot of the window.
    pub fn run(&self, command: &'static str, params: Value) {
        self.ask(Ask::Run(command, params));
    }

    /// Runs an engine command for what was entered in a field. What it refuses stands under the field until the font changes,
    /// by [`crate::message::refused`] with the same `field`: a name with what it belongs to, such as `unicode of Aacute`.
    pub fn enter(&self, field: impl Into<String>, command: &'static str, params: Value) {
        self.ask(Ask::Enter(field.into(), command, params));
    }

    /// Runs a menu row.
    pub fn row(&self, id: &str) {
        self.ask(Ask::Row(id.to_owned()));
    }

    /// Ends full screen: for Esc, when nothing else had a use for it. A Mac leaves it to its own key and its own button.
    pub fn leave_full_screen(&self, ui: &egui::Ui) {
        if !cfg!(target_os = "macos") && ui.input(|input| input.viewport().fullscreen) == Some(true) {
            self.row(FULL_SCREEN);
        }
    }

    /// Changes tabs, lines or the selection.
    pub fn desk(&self, change: impl FnOnce(&mut Desk, &mut Stand) + 'static) {
        self.ask(Ask::Desk(Box::new(change)));
    }

    pub fn desk_of(&self, font: u64, change: impl FnOnce(&mut Desk, &mut Stand) + 'static) {
        self.ask(Ask::DeskOf(font, Box::new(change)));
    }

    /// Works with the session, the tabs and the window together. While a command works on the font and the engine refuses this,
    /// what was typed is done once more after it: nothing in `work` may count on being done once.
    pub fn work(&self, work: impl FnOnce(&mut Session, &mut Desk, &mut Stand) -> Option<String> + Clone + 'static) {
        self.ask(Ask::Work(Box::new(work)));
    }

    /// Works as [`Cx::work`] for what was typed, where the window can't tell that by itself: it is given later than it was typed,
    /// or begins with something else than a command that names its glyphs. `about` says what it is for: when a command beside the
    /// window changes that, what was typed is left out and the window says so.
    pub fn typed(&self, about: About, work: impl FnOnce(&mut Session, &mut Desk, &mut Stand) -> Option<String> + Clone + 'static) {
        give();
        self.ask(Ask::Typed(about, Box::new(work)));
    }

    /// Works as [`Cx::work`] where that changes no font, such as a question to the engine: it doesn't wait for a command that
    /// runs beside the window, as what was typed does.
    pub fn look(&self, work: impl FnOnce(&mut Session, &mut Desk, &mut Stand) -> Option<String> + 'static) {
        self.ask(Ask::Look(Box::new(work)));
    }

    /// Works as [`Cx::work`] for a drag or a press on a drawing. It is for the font as it is now: what the engine refuses of it is
    /// gone.
    pub fn hand(&self, work: impl FnOnce(&mut Session, &mut Desk, &mut Stand) -> Option<String> + 'static) {
        self.ask(Ask::Hand(Box::new(work)));
    }

    /// Runs a command that can take longer than a second, beside the window.
    pub fn slow(&self, slow: Slow) {
        self.ask(Ask::Slow(slow));
    }

    /// Runs what changes no font, such as an export, on a copy of everything that is open: one goes on working. It writes all its files
    /// or none. `watch` tells how far it is; `then` gets the result, which is [`EngineError::Cancelled`] after a stop.
    pub fn aside<R: Send + 'static>(
        &self,
        watch: &std::sync::Arc<crate::aside::Watch>,
        run: impl FnOnce(&mut Session) -> Result<R, EngineError> + Send + 'static,
        then: impl FnOnce(&Cx<'_>, Result<R, EngineError>) + 'static,
    ) {
        self.ask(Ask::Aside(crate::aside::Aside::new(std::sync::Arc::clone(watch), run, then)));
    }

    /// Works as [`Cx::work`], then `then` gets the result and asks for what follows, such as [`Cx::say_with`].
    pub fn work_then<R: 'static>(
        &self,
        work: impl FnOnce(&mut Session, &mut Desk, &mut Stand) -> R + Clone + 'static,
        then: impl FnOnce(&Cx<'_>, R) + 'static,
    ) {
        // Of a first time that was refused nothing follows.
        let then = Rc::new(Cell::new(Some(then)));
        self.ask(Ask::WorkThen(Box::new(move |session: &mut Session, desk: &mut Desk, stand: &mut Stand| -> Then {
            let result = work(session, desk, stand);
            Box::new(move |cx| {
                if let Some(then) = then.take() {
                    then(cx, result);
                }
            })
        })));
    }

    /// Changes the tab this window shows.
    pub fn change_tab(&self, change: impl FnOnce(&mut Tab) + 'static) {
        self.desk(|desk, stand| {
            if let glyphcraft_state::Front::Tab(id) = stand.front
                && let Some(tab) = desk.tab_mut(id)
            {
                change(tab);
            }
        });
    }

    /// Turns a row with a check mark on or off.
    pub fn switch(&self, row: &'static str, on: bool) {
        self.desk(move |_, stand| {
            if on {
                stand.on.insert(row)
            } else {
                stand.on.remove(row)
            };
        });
    }

    /// Shows the file window of the system; `then` runs on the session once a file is chosen, and not at all otherwise.
    pub fn pick(&self, pick: FilePick, then: impl FnOnce(&mut Session, &Path) -> Option<String> + 'static) {
        self.ask(Ask::Pick(pick, Box::new(then)));
    }

    /// Shows the file window for one or more files; `then` gets them and asks for what happens with them.
    pub fn pick_files(&self, pick: FilePick, then: impl FnOnce(&Cx<'_>, Vec<PathBuf>) + 'static) {
        self.ask(Ask::PickFiles(pick, Box::new(then)));
    }

    /// The same as [`Cx::pick`] for a folder.
    pub fn pick_folder(&self, title: impl Into<String>, then: impl FnOnce(&mut Session, &Path) -> Option<String> + 'static) {
        self.ask(Ask::PickFolder(title.into(), Box::new(then)));
    }

    /// The same as [`Cx::pick_folder`]; `then` gets the folder and asks for what happens with it.
    pub fn pick_folder_then(&self, title: impl Into<String>, then: impl FnOnce(&Cx<'_>, PathBuf) + 'static) {
        let then: FilesAsk = Box::new(move |cx, folders| {
            if let Some(folder) = folders.into_iter().next() {
                then(cx, folder);
            }
        });
        self.ask(Ask::PickFolderThen(title.into(), then));
    }

    /// Shows a file in the file manager of the system.
    pub fn show_in_folder(&self, path: impl Into<PathBuf>) {
        self.ask(Ask::ShowInFolder(path.into()));
    }

    /// Opens a file with the app the system has for it.
    pub fn open_file(&self, path: impl Into<PathBuf>) {
        self.ask(Ask::OpenFile(path.into()));
    }

    /// Opens a page of the web in the browser: only for what the person just clicked.
    pub fn open_page(&self, address: impl Into<String>) {
        self.ask(Ask::OpenPage(address.into()));
    }

    pub fn open(&self, id: &'static str) {
        self.ask(Ask::Open(id));
    }

    pub fn close(&self, id: &'static str) {
        self.ask(Ask::Close(id));
    }

    /// 23.8.3: says what happened after a step, and what was left out, at the foot of the window for a few seconds.
    pub fn say(&self, words: impl Into<String>) {
        self.ask(Ask::Say(words.into()));
    }

    /// The same with a button, such as **Show in Folder**.
    pub fn say_with(&self, words: impl Into<String>, button: impl Into<String>, then: impl FnOnce(&Cx<'_>) + 'static) {
        self.ask(Ask::SayWith(words.into(), button.into(), Box::new(then)));
    }
}

fn room_id(ui: &egui::Ui) -> egui::Id {
    egui::Id::unique("the room of the canvas").with(ui.ctx().viewport_id())
}

/// Where the canvas draws: written by the page, read by the window, which puts the floating control bar over its foot.
pub fn set_canvas_room(ui: &egui::Ui, room: egui::Rect) {
    // The id asks the context too, which the closure holds locked.
    let id = room_id(ui);
    ui.data_mut(|data| data.insert_temp(id, room));
}

pub fn canvas_room(ui: &egui::Ui) -> Option<egui::Rect> {
    let id = room_id(ui);
    ui.data(|data| data.get_temp(id))
}

fn floor_id(ui: &egui::Ui) -> egui::Id {
    egui::Id::unique("a bar over the foot of the page").with(ui.ctx().viewport_id())
}

/// The height the floating control bar covers at the foot of the canvas: written by the window, read by the page.
pub fn set_floor(ui: &egui::Ui, height: f32) {
    let id = floor_id(ui);
    ui.data_mut(|data| data.insert_temp(id, height));
}

pub fn floor(ui: &egui::Ui) -> f32 {
    let id = floor_id(ui);
    ui.data(|data| data.get_temp(id)).unwrap_or(0.0)
}

fn cover_id(ui: &egui::Ui) -> egui::Id {
    egui::Id::unique("a panel over the page").with(ui.ctx().viewport_id())
}

/// Where a panel opened from the icon column lies over the page: written by the window, read by the page. `true` when it changed.
pub fn set_cover(ui: &egui::Ui, cover: Option<egui::Rect>) -> bool {
    let id = cover_id(ui);
    let before = ui.data_mut(|data| {
        let before = data.get_temp::<Option<egui::Rect>>(id).flatten();
        data.insert_temp(id, cover);
        before
    });
    before != cover
}

pub fn cover(ui: &egui::Ui) -> Option<egui::Rect> {
    let id = cover_id(ui);
    ui.data(|data| data.get_temp::<Option<egui::Rect>>(id)).flatten()
}
