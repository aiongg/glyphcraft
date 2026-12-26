//! The question asked before unsaved work is closed: the window's close box, quitting (`app.quit`, Cmd+Q) and File ›
//! Close on a modified document.
//!
//! It asks about one document at a time and shows it: Save, Don't Save or Cancel. Save and Don't Save move to the
//! next document with unsaved changes; "Apply to All" gives the same answer to each one left. Once every one is
//! answered the window closes, or for File › Close the document does. Cancel, a cancelled save picker and a failed
//! save stop there and keep everything open. Work changed while the question is open (by the control channel) is
//! asked about before the window closes.
//!
//! What is typed and not in its document yet goes there first; when that can't be, a question about it comes before this one
//! (`app/typed.rs`). Before quitting it names the unsaved scripts too that a restart would lose, also when no document has
//! changes.
//!
//! What the person fires in the window (a menu item, a shortcut) opens the question ([`fired`]). Run as commands,
//! `app.quit` and `file.close` refuse unsaved work unless `discard` is true, and for a request what is only typed is
//! unsaved work too ([`without_typed`], `glyphcraft_engine::held_texts`). `window.closePrompt` reports and answers
//! the question, so the control channel can drive it. `dialogs/unsaved.rs` shows it.

use craft::ui::runtime::commands::CommandRef;
use craft::ui::shell::embed::CloseDecision;
use glyphcraft_engine::file_access::Scope;
use glyphcraft_engine::{DocState, Session};
use serde_json::{Value, json};

use super::script_texts::Waiting;
use super::{GlyphCraftApp, Msg};
use crate::shell::commands::{Module, UiCommand};
use crate::shell::params;

/// The documents an error message names before it says how many more there are.
const NAMED_IN_ERRORS: usize = 5;

/// The command that answers the question.
pub const ANSWER: &str = "window.closePrompt";

pub const COMMANDS: &[UiCommand] = &[
    UiCommand {
        id: "app.quit",
        label: "Quit GlyphCraft",
        menu: &["File"],
        shortcut: Some("Cmd+Q"),
        params: "{discard?: bool} close the window and quit. Refused while a document or project has unsaved changes, unless discard is true, and while typed feature code can't go into its font or there is no room to keep an unsaved script: then a question about it opens (window.fileQuestion; proceed quits without it). A request is also refused while Settings or another dialog than the question about unsaved changes is open. For a request, feature code that is only typed counts as unsaved: discard quits without it, and the result is then {discardedTyped: [name]}. In the window the menu item and Cmd+Q ask about each one instead (window.closePrompt)",
    },
    UiCommand {
        id: "window.closePrompt",
        label: "Unsaved Changes",
        menu: &[],
        shortcut: None,
        params: "{answer?: \"save\" | \"dontSave\" | \"cancel\", strict?: bool} the question asked before unsaved work is closed (the window's close box, Quit, File › Close on a modified document). With answer, answers it as its buttons do: save writes the document asked about (the question's own Save button opens the save picker for one without a file; a save answer from anywhere else is refused for it: give it a file with file.saveAs or project.save and a path, then answer again; the question's own Save asks again when the format leaves data out (window.fileQuestion), while a save answer from anywhere else saves without asking, or with strict: true fails instead of leaving data out), dontSave leaves its changes unsaved, and both move to the next document with unsaved changes; once none is left the window closes (File › Close: the document closes). cancel stops closing. A failed save also stops closing. ui.inspect reports the question as closePrompt: {open, purpose: \"close\" | \"quit\" | null, document, kind: \"font\" | \"project\" | null, remaining: [titles]}",
    },
];

pub const MODULE: Module = Module { commands: COMMANDS, run };

/// A document the question asks about, by its session id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Font(u64),
    Project(u64),
}

/// How many `logic` calls the window has to close in after it was asked to. A close is two of them away, a few more when a
/// field still commits what is typed in it.
const CLOSES_WITHIN: u8 = 8;

/// What happens once every document is answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// File › Close: the document closes.
    Close,
    /// The window closes and the app quits.
    Quit,
}

/// An answer to the question.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Save,
    DontSave,
    Cancel,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Asking {
    purpose: Purpose,
    /// The documents still to ask about; the first is the one asked about now.
    queue: Vec<Item>,
}

/// The question's state, kept by the app between frames.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClosePrompt {
    asking: Option<Asking>,
    /// Every document was answered, or `app.quit` was told to discard: the next close request goes through, unless
    /// something outside `discarded` has unsaved changes by then.
    approved: bool,
    /// The documents answered Don't Save before quitting, or left unsaved by `app.quit` with `discard`, each at the
    /// revision it had: one that changed since is asked about again.
    discarded: Vec<(Item, u64)>,
    /// The unsaved scripts the person quits without, as they were then.
    without: Vec<Waiting>,
    /// The next answer comes from the question's own buttons, which this one pressed, and is carried out for them. Its Save
    /// may open the save picker. An answer from anywhere else never does: a picker would hold a control request until
    /// someone answers it.
    pub from_window: Option<Scope>,
    /// What the question was about whose button was pressed: the answer is for nothing else.
    pub pressed_for: Option<(Purpose, Item)>,
    /// "Apply to All" was ticked: the same answer goes to each document left, for the one who gave it.
    pub apply_all: Option<(Answer, Scope)>,
    /// The document whose save waits for the save picker, or for the answer about the data its format leaves out.
    saving: Option<Item>,
    /// Ask the window to close in the next `logic`.
    close_window: bool,
    /// How many `logic` calls ago the window was asked to close.
    since: u8,
}

impl ClosePrompt {
    /// Whether the question is showing (or waits for a save it started).
    pub fn is_open(&self) -> bool {
        self.asking.is_some()
    }

    /// Whether the question waits for the save picker or the save's own question; the dialog stays hidden meanwhile.
    pub fn saving(&self) -> bool {
        self.saving.is_some()
    }

    /// Whether the app decided to close the window and nothing holds it open.
    pub fn quitting(&self) -> bool {
        self.approved
    }

    /// The document asked about now, its title, and how many documents are left after it.
    pub fn current(&self, session: &Session) -> Option<(Item, String, usize)> {
        let asking = self.asking.as_ref()?;
        let first = *asking.queue.first()?;
        Some((first, title(session, first).unwrap_or_default(), asking.queue.len().saturating_sub(1)))
    }

    /// `ui.inspect`'s `closing`: whether the question shows, what it is about, how many come after it, and whether it waits
    /// for a save or the app quits.
    pub fn inspect(&self, session: &Session) -> Value {
        let (title, left) = self.current(session).map_or((None, 0), |(_, title, left)| (Some(title), left));
        json!({"open": self.is_open(), "document": title, "remaining": left, "saving": self.saving(), "quitting": self.quitting()})
    }

    /// Whether `item` was left unsaved on purpose as it is now.
    fn is_discarded(&self, session: &Session, item: Item) -> bool {
        revision(session, item).is_some_and(|now| self.discarded.contains(&(item, now)))
    }

    /// What the question is about now.
    pub fn asked(&self) -> Option<(Purpose, Item)> {
        self.asking.as_ref().and_then(|asking| Some((asking.purpose, *asking.queue.first()?)))
    }

    /// The purpose of the open question.
    pub fn purpose(&self) -> Option<Purpose> {
        self.asking.as_ref().map(|a| a.purpose)
    }

    /// Takes the request to close the window.
    pub fn take_close_window(&mut self) -> bool {
        std::mem::take(&mut self.close_window)
    }

    /// The person quits without `scripts`, which a restart loses.
    pub(super) fn leave(&mut self, scripts: Vec<Waiting>) {
        self.without.extend(scripts);
    }

    /// The person does not quit: the next time every script a restart would lose is named.
    pub(super) fn stay(&mut self) {
        self.without.clear();
    }

    /// The window stays open: the next close asks about every document with unsaved changes.
    fn keep_window(&mut self) {
        self.approved = false;
        self.close_window = false;
        self.discarded.clear();
        self.apply_all = None;
        self.saving = None;
    }
}

fn run(app: &mut GlyphCraftApp, command: &CommandRef) -> Result<(), String> {
    let p = &command.params;
    match command.id.as_str() {
        "app.quit" => {
            let discard = params::flag(p, "discard")?.unwrap_or(false);
            let left = unsaved(&app.session);
            if !discard && !left.is_empty() {
                return Err(format!("{} unsaved changes: save first, or pass discard: true", named(&app.session, &left)));
            }
            // Before the window closes the documents get what is typed ([`close_requested`]). `discard` is also for a
            // document that has no other change than that; without it the question comes. A text its font can't take is
            // asked about either way: the answer quits.
            if super::typed::hold(app, command, None) {
                return Err(asked_first(app));
            }
            let left = if discard { unsaved(&app.session) } else { left };
            app.closing.discarded = left.into_iter().filter_map(|item| Some((item, revision(&app.session, item)?))).collect();
            quit(app);
            Ok(())
        }
        "window.closePrompt" => match params::string(p, "answer")? {
            None => Ok(()),
            Some("save") => {
                let strict = params::flag(p, "strict")?.unwrap_or(false);
                answer(app, Answer::Save, strict)
            }
            Some("dontSave") => answer(app, Answer::DontSave, false),
            Some("cancel") => answer(app, Answer::Cancel, false),
            Some(other) => Err(format!("`answer` is save, dontSave or cancel, not `{other}`")),
        },
        other => Err(format!("unknown command `{other}`")),
    }
}

/// The error of an `app.quit` that a question about typed texts or unsaved scripts came before.
fn asked_first(app: &GlyphCraftApp) -> String {
    let questions = &app.view.file_questions;
    if !questions.asks_typed() {
        return format!("{}. Too many questions are open to ask about it: answer them with window.fileQuestion, then quit again", app.status);
    }
    let next = matches!(questions.first(), Some((_, super::file_questions::Question::Typed(_))));
    let after = if next { "" } else { ", after the question that is open already" };
    format!("{}. The window asks about it{after}: answer with window.fileQuestion", app.status)
}

/// Refuses a request's quit while a dialog is open: the window doesn't close under one in a window of its own, and in any the
/// person may be in the middle of something. The question about unsaved work doesn't count, since quitting ends it.
pub(crate) fn under_dialog(app: &GlyphCraftApp) -> Result<(), String> {
    under_settings(app)?;
    if !app.closing.is_open() && app.window.as_ref().is_some_and(crate::dialogs::windows::modal_open) {
        return Err("app.quit: a dialog is open: answer or close it, then quit again".into());
    }
    Ok(())
}

pub(super) fn under_settings(app: &GlyphCraftApp) -> Result<(), String> {
    if app.view.settings.open { Err("app.quit: Settings are open: quit again once they are closed".into()) } else { Ok(()) }
}

/// At the end of each `logic`: asks the window to close once that is decided. The window refuses under a dialog and doesn't say
/// so. The decision is off then: kept, it would let a later close through without asking about the work it gives up.
pub(super) fn settle(app: &mut GlyphCraftApp, ctx: &egui::Context) {
    if app.closing.take_close_window() {
        app.closing.since = 0;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    } else if app.closing.approved {
        app.closing.since = app.closing.since.saturating_add(1);
        if app.closing.since > CLOSES_WITHIN {
            app.closing.keep_window();
            app.closing.stay();
            app.status = "The window stayed open: quit again to close it.".into();
            app.status_failed = true;
        } else {
            // The count goes on while nothing else moves.
            ctx.request_repaint();
        }
    }
}

/// Before a request's `app.quit`: refuses under a dialog, and while a text is only typed, unless the request discards; neither
/// the fonts nor the fields change then. With `discard` it throws the texts away and returns their names for the reply.
pub(super) fn without_typed(app: &mut GlyphCraftApp, command: &CommandRef) -> Result<Vec<String>, String> {
    under_dialog(app)?;
    let discard = params::flag(&command.params, "discard")?.unwrap_or(false);
    let typed = super::typed::only_typed(app);
    if typed.is_empty() {
        return Ok(Vec::new());
    }
    let names: Vec<String> = typed.iter().map(|text| text.name.clone()).collect();
    if !discard {
        let left = unsaved(&app.session);
        let changes = if left.is_empty() { String::new() } else { format!("{} unsaved changes, and ", named(&app.session, &left)) };
        let names = names.join(", ");
        return Err(format!("{changes}text is typed in the window and not in its font yet ({names}): pass discard: true to quit without it"));
    }
    // The question about unsaved scripts keeps the window open. It names the texts too, and its answer throws them away.
    if !scripts_to_ask(app).is_empty() && super::typed::ask(app, command, None, typed.clone()) {
        return Err(asked_first(app));
    }
    super::typed::throw(app, &typed);
    Ok(names)
}

/// A command the person fired from a menu item or shortcut: `app.quit` or `file.close` with unsaved work to ask
/// about, typed text that can't be kept, or for Quit an unsaved script that can't, opens a question and returns true. Any other
/// command, nothing unsaved or `discard: true` returns false and runs as given.
pub fn fired(app: &mut GlyphCraftApp, command: &CommandRef) -> bool {
    if command.params.get("discard").and_then(Value::as_bool) == Some(true) {
        return false;
    }
    if matches!(command.id.as_str(), "app.quit" | "file.close") {
        super::saving::finish(app);
        let of = app.session.active().map(|doc| doc.id).filter(|_| command.id == "file.close");
        if super::typed::hold(app, command, of) {
            return true;
        }
    }
    match command.id.as_str() {
        "app.quit" => {
            let unsaved = unsaved(&app.session);
            if unsaved.is_empty() {
                return false;
            }
            start(app, Purpose::Quit, unsaved);
        }
        "file.close" => {
            let Some(doc) = app.session.active().filter(|d| d.modified()) else { return false };
            let item = Item::Font(doc.id);
            if app.closing.is_open() {
                app.status = "file.close: the question about unsaved changes is open: answer it first".into();
                return true;
            }
            start(app, Purpose::Close, vec![item]);
        }
        _ => return false,
    }
    true
}

/// The window was asked to close (close box, the system): with unsaved work the close is held and the question asks
/// about each document.
pub fn close_requested(app: &mut GlyphCraftApp) -> CloseDecision {
    super::saving::finish(app);
    if super::typed::hold(app, &CommandRef::new("app.quit"), None) {
        app.closing.keep_window();
        return CloseDecision::Hold;
    }
    let prompt = &app.closing;
    // Once every document is answered, only work changed since is asked about.
    let left: Vec<Item> = unsaved(&app.session).into_iter().filter(|i| !(prompt.approved && prompt.is_discarded(&app.session, *i))).collect();
    if left.is_empty() {
        return CloseDecision::Close;
    }
    if app.closing.approved {
        app.closing.approved = false;
        app.closing.close_window = false;
        ask(app, Purpose::Quit, left);
    } else {
        start(app, Purpose::Quit, left);
    }
    CloseDecision::Hold
}

/// The unsaved scripts to ask about before quitting: a restart loses them, and the person did not say yet to go on without
/// them as they are now.
pub(super) fn scripts_to_ask(app: &GlyphCraftApp) -> Vec<Waiting> {
    let mut lost = super::user_store::lost_scripts(app);
    lost.retain(|script| !app.closing.without.contains(script));
    lost
}

/// After every `drain`: a save the question started through the save picker, or that asked about data the format
/// leaves out, either wrote the document, and the
/// question moves on, or did not (cancelled picker or question, failed save), and closing stops.
pub fn after_drain(app: &mut GlyphCraftApp) {
    let Some(item) = app.closing.saving else {
        prune(app);
        return;
    };
    if title(&app.session, item).is_none() {
        // Closed while its file was being chosen. The message says that nothing was written.
        app.closing.saving = None;
        prune(app);
        return;
    }
    if is_unsaved(&app.session, item) {
        let asking = matches!(item, Item::Font(id) if app.view.file_questions.saving(id));
        if app.picks.waiting() || asking {
            return;
        }
        let why = kept_open(&app.session, item);
        cancel(app);
        app.status = why;
        return;
    }
    app.closing.saving = None;
    if let Err(e) = advance(app, item, Answer::Save) {
        app.status = e;
    }
}

/// Whether a document or project has unsaved changes.
pub fn has_unsaved(session: &Session) -> bool {
    !unsaved(session).is_empty()
}

/// The open documents, then the open projects, with unsaved changes.
fn unsaved(session: &Session) -> Vec<Item> {
    let fonts = session.documents().iter().filter(|d| d.modified()).map(|d| Item::Font(d.id));
    let projects = session.projects().iter().filter(|p| p.modified()).map(|p| Item::Project(p.id));
    fonts.chain(projects).collect()
}

fn is_unsaved(session: &Session, item: Item) -> bool {
    match item {
        Item::Font(id) => session.documents().iter().any(|d| d.id == id && d.modified()),
        Item::Project(id) => session.projects().iter().any(|p| p.id == id && p.modified()),
    }
}

/// The number of the last change of `item`.
fn revision(session: &Session, item: Item) -> Option<u64> {
    match item {
        Item::Font(id) => session.documents().iter().find(|d| d.id == id).map(|d| d.revision),
        Item::Project(id) => session.projects().iter().find(|p| p.id == id).map(|p| p.revision),
    }
}

fn title(session: &Session, item: Item) -> Option<String> {
    match item {
        Item::Font(id) => session.documents().iter().find(|d| d.id == id).map(DocState::shown_name),
        Item::Project(id) => session.projects().iter().find(|p| p.id == id).map(|p| p.title.clone()),
    }
}

/// "`A` has" or "`A`, `B` and 3 more have", for an error message.
fn named(session: &Session, items: &[Item]) -> String {
    let titles: Vec<String> = items.iter().take(NAMED_IN_ERRORS).filter_map(|i| title(session, *i)).map(|t| format!("`{t}`")).collect();
    let rest = items.len().saturating_sub(titles.len());
    let list = match (titles.split_last(), rest) {
        (None, _) => "documents".to_string(),
        (Some((last, [])), 0) => last.clone(),
        (Some((last, init)), 0) => format!("{} and {last}", init.join(", ")),
        (Some(_), n) => format!("{} and {n} more", titles.join(", ")),
    };
    let verb = if items.len() == 1 { "has" } else { "have" };
    format!("{list} {verb}")
}

/// Opens the question for `purpose` about `queue`, unless it is already asking before quitting.
fn start(app: &mut GlyphCraftApp, purpose: Purpose, queue: Vec<Item>) {
    if purpose == Purpose::Quit && app.closing.purpose() == Some(Purpose::Quit) {
        return;
    }
    // A new question: earlier answers and a quit decided before it no longer count.
    if !app.closing.is_open() {
        app.closing.keep_window();
    }
    ask(app, purpose, queue);
}

fn ask(app: &mut GlyphCraftApp, purpose: Purpose, queue: Vec<Item>) {
    // "Apply to All" was for the documents of the question it was ticked in.
    app.closing.apply_all = None;
    app.closing.asking = Some(Asking { purpose, queue });
    show_first(app);
}

/// Makes the document asked about the active one, so the person sees it.
fn show_first(app: &mut GlyphCraftApp) {
    let Some((Item::Font(id), _, _)) = app.closing.current(&app.session) else { return };
    // A failure goes to the status line; the question still asks.
    if let Err(e) = activate(app, id) {
        app.status = e;
    }
}

/// Makes the document `id` the active one.
pub(crate) fn activate(app: &mut GlyphCraftApp, id: u64) -> Result<(), String> {
    if app.session.active().is_some_and(|d| d.id == id) {
        return Ok(());
    }
    let index = app.session.documents().iter().position(|d| d.id == id).ok_or("the document is no longer open")?;
    app.apply_msg(Msg::run("document.activate", json!({ "index": index })))
}

/// Drops the documents that were closed or saved meanwhile; with none left the question is done.
fn prune(app: &mut GlyphCraftApp) {
    let Some(asking) = app.closing.asking.as_mut() else { return };
    let before = asking.queue.first().copied();
    asking.queue.retain(|i| is_unsaved(&app.session, *i));
    if asking.queue.is_empty() {
        let purpose = asking.purpose;
        app.closing.asking = None;
        if purpose == Purpose::Quit {
            quit_or_ask(app);
        }
    } else if asking.queue.first().copied() != before {
        show_first(app);
    }
}

/// Every document asked about before quitting is answered: the window closes, unless a document not answered
/// Don't Save has unsaved changes by now, which is asked about next.
fn quit_or_ask(app: &mut GlyphCraftApp) {
    let left: Vec<Item> = unsaved(&app.session).into_iter().filter(|i| !app.closing.is_discarded(&app.session, *i)).collect();
    if left.is_empty() {
        quit(app);
    } else {
        ask(app, Purpose::Quit, left);
    }
}

fn quit(app: &mut GlyphCraftApp) {
    let prompt = &mut app.closing;
    prompt.asking = None;
    prompt.saving = None;
    prompt.approved = true;
    prompt.close_window = true;
}

fn cancel(app: &mut GlyphCraftApp) {
    app.closing.asking = None;
    app.closing.keep_window();
    app.closing.stay();
}

fn answer(app: &mut GlyphCraftApp, answer: Answer, strict: bool) -> Result<(), String> {
    let pressed_for = app.closing.pressed_for.take();
    match app.closing.from_window.take() {
        Some(whose) => {
            if pressed_for.is_some() {
                prune(app);
                if app.closing.asked() != pressed_for {
                    return Ok(());
                }
            }
            whose.run(|| carry_out(app, answer, strict, true))
        }
        None => carry_out(app, answer, strict, false),
    }
}

fn carry_out(app: &mut GlyphCraftApp, answer: Answer, strict: bool, from_window: bool) -> Result<(), String> {
    let was_open = app.closing.is_open();
    if app.closing.saving.is_some() {
        return Err("window.closePrompt: a save is waiting for its file or its question: answer the save picker or window.fileQuestion first".into());
    }
    prune(app);
    let Some((item, name, _)) = app.closing.current(&app.session) else {
        // Every document was saved or closed meanwhile, which ended the question.
        if was_open {
            return Ok(());
        }
        return Err("window.closePrompt: no question about unsaved changes is open".into());
    };
    match answer {
        Answer::Cancel => {
            cancel(app);
            app.status = "Nothing was closed.".into();
            return Ok(());
        }
        Answer::Save => {
            if let Some(how) = needs_file(&app.session, item) {
                if !from_window {
                    return Err(format!("window.closePrompt: `{name}` has no file: save it with {how} and a `path`, then answer again"));
                }
                return save_with_picker(app, item);
            }
            match save(app, item, if from_window { None } else { Some(strict) }) {
                Ok(true) => {}
                // It asked what to do about the data the format leaves out: `after_drain` goes on.
                Ok(false) => {
                    app.closing.saving = Some(item);
                    return Ok(());
                }
                Err(e) => {
                    cancel(app);
                    return Err(e);
                }
            }
        }
        Answer::DontSave => {}
    }
    advance(app, item, answer)
}

/// `item` was answered: File › Close closes it, and the question moves to the next document.
fn advance(app: &mut GlyphCraftApp, item: Item, answer: Answer) -> Result<(), String> {
    let Some(purpose) = app.closing.purpose() else { return Ok(()) };
    if answer == Answer::DontSave
        && purpose == Purpose::Quit
        && let Some(now) = revision(&app.session, item)
    {
        app.closing.discarded.push((item, now));
    }
    if purpose == Purpose::Close
        && let Item::Font(id) = item
    {
        let closed = activate(app, id).and_then(|()| app.apply_msg(Msg::run("file.close", json!({ "discard": answer == Answer::DontSave }))));
        if let Err(e) = closed {
            cancel(app);
            return Err(e);
        }
    }
    if let Some(asking) = app.closing.asking.as_mut()
        && asking.queue.first() == Some(&item)
    {
        asking.queue.remove(0);
        if asking.queue.is_empty() {
            app.closing.asking = None;
            if purpose == Purpose::Quit {
                quit_or_ask(app);
            }
            return Ok(());
        }
    }
    prune(app);
    show_first(app);
    Ok(())
}

/// Why nothing is closed while `item` has unsaved changes. A save can write the font and leave the files it includes.
fn kept_open(session: &Session, item: Item) -> String {
    let name = title(session, item).unwrap_or_default();
    let font_saved = matches!(item, Item::Font(id) if session.documents().iter().any(|d| d.id == id && !d.font_modified()));
    if font_saved {
        return format!("changes in the files that `{name}` includes were not written, so nothing was closed");
    }
    format!("`{name}` was not saved, so nothing was closed")
}

/// The command that gives `item` a file, when saving it needs the save picker.
fn needs_file(session: &Session, item: Item) -> Option<&'static str> {
    match item {
        Item::Font(id) => session.documents().iter().any(|d| d.id == id && super::files::needs_save_path(d)).then_some("file.saveAs"),
        Item::Project(id) => session.projects().iter().any(|p| p.id == id && p.path.is_none()).then_some("project.save"),
    }
}

/// Saves `item`, which has a file, as File › Save does; with `strict` given, as a command that gives it does. False:
/// the save asks a question first (`app/file_questions.rs`). The error says why nothing is closed.
fn save(app: &mut GlyphCraftApp, item: Item, strict: Option<bool>) -> Result<bool, String> {
    match item {
        Item::Font(id) => {
            activate(app, id).map_err(|e| failed(app, item, &e))?;
            let command = Msg::run("file.save", strict.map_or_else(|| json!({}), |strict| json!({ "strict": strict })));
            app.apply_msg(command).map_err(|e| failed(app, item, &e))?;
            if app.view.file_questions.saving(id) {
                return Ok(false);
            }
        }
        Item::Project(id) => app.apply_msg(Msg::run("project.save", json!({ "project": id }))).map_err(|e| failed(app, item, &e))?,
    }
    if is_unsaved(&app.session, item) {
        return Err(kept_open(&app.session, item));
    }
    Ok(true)
}

/// Why nothing is closed after the save of `item` failed with `error`.
fn failed(app: &GlyphCraftApp, item: Item, error: &str) -> String {
    let name = title(&app.session, item).unwrap_or_default();
    format!("`{name}` was not saved, so nothing was closed: {error}")
}

/// Asks the save picker for `item`'s file; the question waits for its answer ([`after_drain`]).
fn save_with_picker(app: &mut GlyphCraftApp, item: Item) -> Result<(), String> {
    let command = match item {
        Item::Font(id) => {
            activate(app, id)?;
            CommandRef::with_params("file.saveAs", json!({}))
        }
        Item::Project(id) => CommandRef::with_params("project.save", json!({ "project": id })),
    };
    if !app.picks.ask(&app.host, &app.session, &command) {
        cancel(app);
        return Err("this window has no save picker, so nothing was closed".into());
    }
    app.closing.saving = Some(item);
    Ok(())
}

/// `ui.inspect`'s `closePrompt`.
pub fn inspect(app: &GlyphCraftApp, out: &mut serde_json::Map<String, Value>) {
    out.insert("closePrompt".into(), state(app));
}

/// The question as `ui.inspect` reports it.
pub fn state(app: &GlyphCraftApp) -> Value {
    let Some(asking) = &app.closing.asking else {
        return json!({ "open": false, "purpose": null, "document": null, "kind": null, "remaining": [] });
    };
    let first = asking.queue.first().copied();
    let kind = match first {
        Some(Item::Font(_)) => json!("font"),
        Some(Item::Project(_)) => json!("project"),
        None => Value::Null,
    };
    let remaining: Vec<String> = asking.queue.iter().skip(1).filter_map(|i| title(&app.session, *i)).collect();
    json!({
        "open": true,
        "purpose": match asking.purpose { Purpose::Close => "close", Purpose::Quit => "quit" },
        "document": first.and_then(|i| title(&app.session, i)),
        "kind": kind,
        "remaining": remaining,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use craft::host::Host;
    use craft::ui::runtime::commands::CommandRef;
    use craft::ui::shell::app::ShellApp;
    use craft::ui::shell::embed::CloseDecision;
    use glyphcraft_engine::Session;
    use serde_json::json;

    use crate::app::{APP, GlyphCraftApp, Msg};
    use crate::testing::TestApp;

    fn app_with_two_edited_fonts() -> GlyphCraftApp {
        let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
        app.run_now(Msg::run("glyph.newGlyph", json!({"name": "a.one"})), false).unwrap();
        app.run_now(Msg::run("file.new", json!({})), false).unwrap();
        app.run_now(Msg::run("glyph.newGlyph", json!({"name": "a.two"})), false).unwrap();
        app
    }

    fn answer(app: &mut GlyphCraftApp, answer: &str) -> Result<serde_json::Value, String> {
        app.run_now(Msg::Shell(CommandRef::with_params("window.closePrompt", json!({ "answer": answer }))), false)
    }

    /// The close box asks about each modified document in turn; Don't Save on both lets the window close.
    #[test]
    fn closing_asks_about_each_document_then_closes() {
        let mut app = app_with_two_edited_fonts();
        assert!(matches!(app.close_requested(), CloseDecision::Hold));
        let first = super::state(&app);
        assert_eq!(first["open"], json!(true));
        assert_eq!(first["remaining"].as_array().map(Vec::len), Some(1));
        let asked = app.session.active().map(|d| d.title.clone());
        assert_eq!(first["document"], json!(asked), "the document asked about is shown");

        answer(&mut app, "dontSave").unwrap();
        assert_eq!(super::state(&app)["remaining"], json!([]), "the second document is asked about next");
        answer(&mut app, "dontSave").unwrap();
        assert!(!app.closing.is_open());
        assert!(app.closing.take_close_window(), "the window closes once every document is answered");
        assert!(matches!(app.close_requested(), CloseDecision::Close));
    }

    /// Cancel keeps everything open, and a save answer from the control channel is refused for a document without a
    /// file instead of opening a picker.
    #[test]
    fn cancel_keeps_the_window_and_save_needs_a_file() {
        let mut app = app_with_two_edited_fonts();
        let _ = app.close_requested();
        let err = answer(&mut app, "save").unwrap_err();
        assert!(err.contains("has no file"), "{err}");
        assert!(app.closing.is_open(), "the question stays open");
        answer(&mut app, "cancel").unwrap();
        assert!(!app.closing.is_open() && !app.closing.take_close_window());
        assert_eq!(app.session.documents().len(), 2, "nothing was closed");
    }

    /// Don't Save is for the document as it was then, and Apply to All for the documents of its question.
    #[test]
    fn a_document_changed_after_its_answer_is_asked_about_again() {
        let mut app = app_with_two_edited_fonts();
        let _ = app.close_requested();
        let first = super::state(&app)["document"].clone();
        answer(&mut app, "dontSave").unwrap();
        app.closing.apply_all = Some((super::Answer::DontSave, super::Scope::PERSON));
        app.run_now(Msg::run("document.activate", json!({"index": 0})), false).unwrap();
        app.run_now(Msg::run("glyph.newGlyph", json!({"name": "a.three"})), false).unwrap();
        answer(&mut app, "dontSave").unwrap();
        let again = super::state(&app);
        assert_eq!((&again["open"], &again["document"]), (&json!(true), &first), "{again}");
        assert!(app.closing.apply_all.is_none() && !app.closing.quitting());
        answer(&mut app, "dontSave").unwrap();
        assert!(app.closing.take_close_window() && matches!(app.close_requested(), CloseDecision::Close));
    }

    /// A button pressed in the question about one document does not answer the one that is open by then.
    #[test]
    fn a_button_answers_only_what_it_was_pressed_for() {
        let mut app = app_with_two_edited_fonts();
        let second = super::Item::Font(app.session.active().unwrap().id);
        assert!(super::fired(&mut app, &CommandRef::with_params("file.close", json!({}))));
        app.closing.from_window = Some(super::Scope::PERSON);
        app.closing.pressed_for = Some((super::Purpose::Close, second));
        let _ = app.close_requested();
        let asked = super::state(&app);
        answer(&mut app, "dontSave").unwrap();
        assert_eq!(super::state(&app), asked, "the question before quitting is not answered");
        assert_eq!(asked["purpose"], json!("quit"));
    }

    /// Whose button was pressed holds for that one answer, also when it fails.
    #[test]
    fn an_answer_that_fails_leaves_nothing_for_the_next() {
        let mut app = app_with_two_edited_fonts();
        let _ = app.close_requested();
        app.closing.from_window = Some(super::Scope::PERSON);
        answer(&mut app, "perhaps").unwrap_err();
        assert!(app.closing.from_window.is_none());
    }

    /// The unsaved scripts a restart would lose are named before quitting, in either window and also when no font has changes.
    /// What is said of them holds for them as they are then.
    #[test]
    fn quitting_asks_about_the_scripts_there_is_no_room_to_keep() {
        let old = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
        assert!(!old.has_unsaved_changes());
        for mut app in [old, crate::places::testing::window().app] {
            let large = |letter: &str| letter.repeat(200 * 1024);
            let console = &mut app.view.commands.console;
            console.editor = large("a");
            console.open_text(large("b"), Default::default()).unwrap();
            // The text differs from the file it was opened from. It comes first, and leaves no room for the other one.
            console.editor.push('b');
            let asked = |app: &GlyphCraftApp| {
                let question = crate::app::file_questions::state(app);
                (question["open"].clone(), question["command"].clone(), question["scripts"].clone())
            };
            let first = (json!(true), json!("app.quit"), json!(["Untitled Script"]));
            let say = |app: &mut GlyphCraftApp, answer: &str| {
                app.run_now(Msg::Shell(CommandRef::with_params("window.fileQuestion", json!({ "answer": answer }))), false).unwrap();
            };
            for go_on in ["cancel", "proceed"] {
                assert!(matches!(app.close_requested(), CloseDecision::Hold));
                assert_eq!(asked(&app), first);
                assert!(!app.closing.is_open(), "it comes before the question about the documents");
                say(&mut app, go_on);
                assert_eq!(asked(&app).0, json!(false));
            }
            while app.closing.is_open() {
                answer(&mut app, "dontSave").unwrap();
            }
            assert!(app.closing.quitting() && matches!(app.close_requested(), CloseDecision::Close), "{}", app.status);

            // The other one takes the room now.
            app.view.commands.console.choose(&crate::app::script_texts::Which::Loose(1), Default::default()).unwrap();
            assert!(matches!(app.close_requested(), CloseDecision::Hold));
            assert_eq!(asked(&app).2, json!(["Untitled Script 2"]));
        }
    }

    /// A quit that the window didn't follow, because Settings stood in the way for however long, is off: the next close asks
    /// about the work it would have given up.
    #[test]
    fn a_quit_the_window_does_not_follow_is_off() {
        for open_for in [0, 1, 2, 3, 20] {
            let mut t = TestApp::new();
            t.app.run_now(Msg::run("glyph.newGlyph", json!({"name": "a.one"})), false).unwrap();
            let settings = |open: bool| Msg::Shell(CommandRef::with_params("app.settings", json!({ "open": open })));
            t.app.run_now(settings(true), false).unwrap();
            t.frames(4);
            t.app.run_now(Msg::Shell(CommandRef::with_params("app.quit", json!({"discard": true}))), false).unwrap();
            t.frames(open_for);
            t.app.run_now(settings(false), false).unwrap();
            t.frames(20);
            assert!(!t.app.closing.quitting(), "{open_for}");
            assert!(matches!(t.app.close_requested(), CloseDecision::Hold) && t.app.closing.is_open(), "{open_for}");
        }
    }

    /// `app.quit` refuses unsaved work unless told to discard it; File › Close fired on a modified document asks.
    #[test]
    fn quit_refuses_unsaved_work_and_file_close_asks() {
        let mut app = app_with_two_edited_fonts();
        let err = app.run_now(Msg::Shell(CommandRef::with_params("app.quit", json!({}))), false).unwrap_err();
        assert!(err.contains("unsaved changes"), "{err}");
        assert!(super::fired(&mut app, &CommandRef::with_params("file.close", json!({}))));
        assert_eq!(super::state(&app)["purpose"], json!("close"));
        answer(&mut app, "dontSave").unwrap();
        assert_eq!(app.session.documents().len(), 1, "File › Close closed the document answered Don't Save");
        assert!(!app.closing.take_close_window(), "File › Close leaves the window open");
    }
}
