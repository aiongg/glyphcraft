//! What a part gets each time it is drawn: the font and the window to read, and a list of wishes. Asking changes nothing
//! at once; the shell carries the wishes out when everything is drawn, in their order. So a part can ask while it still
//! reads the font.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use glyphcraft_engine::model::Font;
use glyphcraft_engine::{DocState, Session};
use glyphcraft_state::{Desk, Stand, Tab, Tool};
use serde_json::Value;

use crate::letters::Letters;
use crate::part::Live;

/// Something the shell does after the window is drawn.
pub enum Ask {
    /// An engine command.
    Run(&'static str, Value),
    Live(Live),
    /// A menu row, by its id.
    Row(String),
    /// Changes tabs, lines, the tool or the selection.
    Desk(DeskAsk),
    /// Works with the session itself, for what is more than one command: the pointer tools. Gives what to say, if anything.
    Work(WorkAsk),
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
type WorkAsk = Box<dyn FnOnce(&mut Session, &mut Desk, &mut Stand) -> Option<String>>;

/// Why the engine refused something, in words for the person at the window: without the names of the command and of its
/// parameter.
pub fn plain(error: &glyphcraft_engine::EngineError) -> String {
    let words = match error {
        glyphcraft_engine::EngineError::BadParams { message, .. } => message.clone(),
        other => other.to_string(),
    };
    let own = words
        .strip_prefix('`')
        .and_then(|rest| rest.split_once("`: "))
        .filter(|(name, _)| !name.contains(' ') || name.contains("` in glyph `"))
        .map_or(&*words, |(_, own)| own);
    let mut letters = own.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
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
}

impl<'a> Cx<'a> {
    pub fn new(doc: Option<&'a DocState>, desk: &'a Desk, stand: &'a Stand, letters: &'a Letters, asks: &'a RefCell<Vec<Ask>>) -> Cx<'a> {
        Cx { doc, desk, stand, letters, asks }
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

    /// The id of the master in hand: that of the line one works in, or that of the Glyphs view; else the font's first.
    pub fn master(&self) -> Option<&'a str> {
        let font = self.font()?;
        let chosen = match self.tab() {
            Some(tab) => tab.lines().get(tab.line_now()).and_then(|line| line.master.as_deref()),
            None => self.stand.master.as_deref(),
        };
        chosen.filter(|id| font.master(id).is_ok()).or_else(|| font.masters.first().map(|master| master.id.as_str()))
    }

    /// The id of the layer of the open letter that is worked on: the one chosen with [`Tab::open_drawing`] while
    /// the letter has it for the master in hand, else the master's.
    pub fn layer(&self) -> Option<&'a str> {
        let master = self.master()?;
        let chosen = || {
            let tab = self.tab()?;
            let id = tab.drawing()?.layer.as_deref()?;
            let glyph = self.font()?.glyph(tab.open_letter()?)?;
            glyph.layers.iter().find(|layer| layer.id == id && layer.master == master).map(|layer| layer.id.as_str())
        };
        Some(chosen().unwrap_or(master))
    }

    /// Whether the background of [`Cx::layer`] is worked on.
    pub fn in_background(&self) -> bool {
        self.tab().and_then(|tab| tab.drawing()).is_some_and(|drawing| drawing.background)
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

    /// Runs a menu row.
    pub fn row(&self, id: &str) {
        self.ask(Ask::Row(id.to_owned()));
    }

    /// Changes tabs, lines or the selection.
    pub fn desk(&self, change: impl FnOnce(&mut Desk, &mut Stand) + 'static) {
        self.ask(Ask::Desk(Box::new(change)));
    }

    /// Works with the session, the tabs and the window together.
    pub fn work(&self, work: impl FnOnce(&mut Session, &mut Desk, &mut Stand) -> Option<String> + 'static) {
        self.ask(Ask::Work(Box::new(work)));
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

    pub fn open(&self, id: &'static str) {
        self.ask(Ask::Open(id));
    }

    pub fn close(&self, id: &'static str) {
        self.ask(Ask::Close(id));
    }

    pub fn say(&self, words: impl Into<String>) {
        self.ask(Ask::Say(words.into()));
    }
}
