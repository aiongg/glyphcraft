//! The questions a person's file commands ask before they run. Rows: `roundtrip.lossReport`, `ttc.open`,
//! `features.includedFiles.save`.
//!
//! - Save and Save As, when texts of files the feature code includes were changed and not written: Write, Font Only (they
//!   stay unsaved) or Cancel. It names the files, and those that changed on disk too, which Write replaces. A save into
//!   another folder takes the included files along and asks only about those that stay, and those whose place there a
//!   different file has. The question comes first, and its answer goes into the command as `includedFiles`; a command that
//!   gives that, or `strict`, is not asked.
//! - Save, Save As, Close and Quit, when a text one typed can't go into its document (`app/typed.rs`): Go On Without It, which
//!   throws the texts away and runs the command, or Cancel. It names each with the reason. Quit names the unsaved scripts too
//!   that there is no room to keep over a restart (`user_store::lost_scripts`).
//! - Save, Save As and Export UFO, when the format cannot hold part of the document that its file does not already
//!   leave out (the `fresh` entries of `file.lossReport`): Save Anyway or Cancel, and for a UFO format whether smart
//!   components are drawn as outlines. Nothing is written before the answer. A command that gives `strict` has its
//!   answer and runs.
//! - File › Open… of a font collection of several fonts: which members to open, each as its own document. A command
//!   that gives `face` opens that one.
//!
//! Only what the person does in the window asks ([`ask`]). A request that names the command (`engine.execute`, MCP)
//! runs as given: its reply lists the `losses`, and a collection without `face` is an error. `window.fileQuestion`
//! answers the question, and `ui.inspect` reports it. `dialogs/loss_question.rs`, `dialogs/collection_members.rs`,
//! `dialogs/include_question.rs` and `dialogs/typed_question.rs` show it. Questions wait in order; the first one shows.

use std::path::Path;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::WordSet as _;
use glyphcraft_engine::DocState;
use glyphcraft_engine::cmd::file_questions;
use glyphcraft_engine::file_access::{self, Reader};
use glyphcraft_engine::include_files::Waiting;
use serde_json::{Map, Value, json};

use super::about::About;
use super::script_texts::Waiting as Script;
use super::typed::Unkept;
use super::{GlyphCraftApp, Msg};
use crate::places::edit::panels::scripts::{ScriptWords, title};
use crate::shell::commands::{Module, UiCommand};
use crate::shell::params;

pub const COMMANDS: &[UiCommand] = &[UiCommand {
    id: "window.fileQuestion",
    label: "File Question",
    menu: &[],
    shortcut: None,
    params: "{answer?: \"proceed\" | \"fontOnly\" | \"cancel\", faces?: [number], smartComponents?: \"components\" | \"outlines\"} the question a person's Save, Save As, Close, Quit, Export UFO or File › Open… of a font collection asked before running. With answer, answers it as its buttons do: proceed saves although the format leaves data out (smartComponents draws smart components as outlines in a UFO, or keeps them), opens the collection members faces lists, by index, writes the included files and then the font, or goes on without the typed texts and unsaved scripts that can't be kept, which are lost; fontOnly saves the font and leaves the included files unsaved; cancel does nothing. Refused when no question is open. ui.inspect reports it as fileQuestion: {open, kind: \"losses\" | \"collection\" | \"includes\" | \"typed\" | null, command, document?, format?, losses?: [{what, entries, details}], smartComponents?: number, file?, members?: [{index, family, style, postscriptName, glyphs}], includes?: [{include, conflict, taken?, elsewhere?}], texts?: [{name, why}], scripts?: [name], waiting: number}",
}];

pub const MODULE: Module = Module { commands: COMMANDS, run };

/// Most questions that wait at a time; a command past it runs as given.
pub const MAX_WAITING: usize = 64;
/// Most members of a collection the question lists.
pub const MAX_MEMBERS: usize = 2_000;
/// Most kinds of loss the question lists.
pub const MAX_LOSSES: usize = 500;
/// Most glyphs, items or files one kind names in what `ui.inspect` reports.
const MAX_DETAILS: usize = 12;
/// Most glyphs or files one kind names in the window.
const MAX_NAMED: usize = 100;
/// Most items one kind lists in the window. The report cuts what repeats by itself and says so in an item near the end
/// ("783 more values of ..."), which a lower limit here would hide.
const MAX_ITEMS: usize = 500;

/// The format names of the save commands that are UFOs, whose smart components can be drawn as outlines.
const UFO_FORMATS: [&str; 3] = ["ufo", "ufoz", "designspace"];

/// One kind of data the save leaves out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loss {
    pub what: String,
    pub entries: u64,
    /// The glyphs, items or files, at most [`MAX_DETAILS`] and then an ellipsis.
    pub details: String,
    /// The same for the window, at most [`MAX_NAMED`], or [`MAX_ITEMS`] items.
    pub named: Vec<String>,
    /// Whether each of `named` is an item, which says by itself what is lost; else they are glyphs or files.
    pub items: bool,
    /// How many there are besides `named`.
    pub more: usize,
}

/// The question before a save that leaves data out.
#[derive(Clone, Debug, PartialEq)]
pub struct LossQuestion {
    command: CommandRef,
    doc: u64,
    pub title: String,
    /// The format's name as the save commands give it.
    pub format: String,
    /// The version of the format it is written in, for a format that has several.
    pub version: Option<u64>,
    pub losses: Vec<Loss>,
    /// How many smart components the person can choose to draw as outlines; 0 offers no choice.
    pub smart: u64,
    /// The choice the command came with.
    pub outlines: bool,
}

impl LossQuestion {
    /// The session id of the document that is saved.
    pub fn doc(&self) -> u64 {
        self.doc
    }

    /// Whether it asks about an export, not a save.
    pub fn export(&self) -> bool {
        self.command.id == "file.exportUfo"
    }
}

/// A member of a font collection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub index: u32,
    pub family: String,
    pub style: String,
    pub postscript: String,
    pub glyphs: u64,
}

/// The question which members of a collection to open.
#[derive(Clone, Debug, PartialEq)]
pub struct MembersQuestion {
    command: CommandRef,
    /// The collection's file name.
    pub file: String,
    pub members: Vec<Member>,
    /// Who opens the collection.
    reader: Reader,
}

/// The question before a save that leaves included files unwritten.
#[derive(Clone, Debug, PartialEq)]
pub struct IncludesQuestion {
    command: CommandRef,
    doc: u64,
    pub title: String,
    pub files: Vec<Waiting>,
}

/// The question before a save or a close that typed text can't go along with, or before quitting loses unsaved scripts.
#[derive(Clone, Debug, PartialEq)]
pub struct TypedQuestion {
    command: CommandRef,
    /// The document that is saved or closed; `None`: every one.
    doc: Option<u64>,
    title: String,
    pub texts: Vec<Unkept>,
    /// The unsaved scripts a restart loses.
    pub scripts: Vec<Script>,
}

impl TypedQuestion {
    fn saves(&self) -> bool {
        matches!(self.command.id.as_str(), "file.save" | "file.saveAs")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Question {
    Typed(TypedQuestion),
    Includes(IncludesQuestion),
    Losses(LossQuestion),
    Members(MembersQuestion),
}

/// The questions waiting for an answer, kept by the app between frames.
#[derive(Clone, Debug, Default)]
pub struct FileQuestions {
    waiting: Vec<(u64, Question)>,
    last: u64,
    /// The questions about a command whose parameters an agent gave, and which one: their answers run it with the agent's rights,
    /// whoever answers.
    lent: Vec<(u64, Reader)>,
}

impl FileQuestions {
    /// The question that shows, with the number that tells it from the next one.
    pub fn first(&self) -> Option<&(u64, Question)> {
        self.waiting.first()
    }

    /// Whether the texts that can't be kept are asked about, now or after the questions before it.
    pub fn asks_typed(&self) -> bool {
        self.waiting.iter().any(|(_, q)| matches!(q, Question::Typed(_)))
    }

    /// Whether a save of document `doc` waits for its answer.
    pub fn saving(&self, doc: u64) -> bool {
        self.waiting.iter().any(|(_, q)| match q {
            Question::Typed(t) => t.doc == Some(doc) && t.saves(),
            Question::Includes(i) => i.doc == doc,
            Question::Losses(l) => l.doc == doc && !l.export(),
            Question::Members(_) => false,
        })
    }

    /// A question for the tests of its dialog: the included files a save of the font `doc` leaves, or the typed text a save
    /// can't take.
    #[cfg(test)]
    pub(crate) fn ask_for_test(&mut self, typed: bool, doc: u64) {
        let command = CommandRef::new("file.save");
        self.push(if typed {
            Question::Typed(TypedQuestion { command, doc: None, title: String::new(), texts: Vec::new(), scripts: Vec::new() })
        } else {
            let file = Waiting { name: "kern.fea".into(), conflict: false, taken: false, elsewhere: false };
            Question::Includes(IncludesQuestion { command, doc, title: String::new(), files: vec![file] })
        });
    }

    /// The question asked last is about what the one this thread works for gave.
    pub(crate) fn lend(&mut self) {
        let reader = Reader::here();
        if !reader.is_free() {
            self.lent.push((self.last, reader));
        }
    }

    /// The same when `command`, which the question is about, has parameters. One without any acts on the font in front, and
    /// whoever answers says what becomes of that.
    fn lend_given(&mut self, command: &CommandRef) {
        if command.params.as_object().is_some_and(|given| given.iter().any(|(key, value)| key != "document" && !value.is_null())) {
            self.lend();
        }
    }

    fn push(&mut self, question: Question) {
        self.last = self.last.saturating_add(1);
        self.waiting.push((self.last, question));
    }

    /// Puts `question` in the place of the one just answered, before those asked later.
    fn ask_again(&mut self, question: Question) {
        self.last = self.last.saturating_add(1);
        self.waiting.insert(0, (self.last, question));
    }
}

/// Drops the questions about documents that were closed meanwhile. The status line says that nothing was written, and
/// the last such message is returned.
pub fn prune(app: &mut GlyphCraftApp) -> Option<String> {
    let session = &app.session;
    let mut said = None;
    app.view.file_questions.waiting.retain(|(_, q)| {
        let (command, id, title) = match q {
            Question::Typed(q) => match q.doc {
                Some(doc) => (&q.command, doc, &q.title),
                None => return true,
            },
            Question::Includes(q) => (&q.command, q.doc, &q.title),
            Question::Losses(q) => (&q.command, q.doc, &q.title),
            Question::Members(_) => return true,
        };
        let about = About::Font { id, title: title.clone() };
        let open = about.is_open(session);
        if !open {
            said = Some((command.id.clone(), about.closed()));
        }
        open
    });
    let (command, words) = said?;
    app.status = format!("{command}: {words}");
    app.status_failed = true;
    app.view_changed();
    Some(words)
}

/// What `scripts` are called, for the control channel and the status line.
pub(super) fn names(scripts: &[Script]) -> Vec<String> {
    let words = ScriptWords::english();
    scripts.iter().map(|script| title(&script.which, &script.header, &words)).collect()
}

/// Asks about `texts`, which their documents refused before the person's `command` on the document `doc`, or on every one, and
/// about `scripts`, which quitting loses. It takes the place of an earlier question of this kind.
pub(super) fn ask_typed(app: &mut GlyphCraftApp, command: &CommandRef, doc: Option<u64>, texts: Vec<Unkept>, scripts: Vec<Script>) {
    let title = app.session.documents().iter().find(|open| Some(open.id) == doc).map(DocState::shown_name).unwrap_or_default();
    let questions = &mut app.view.file_questions;
    questions.waiting.retain(|(_, q)| !matches!(q, Question::Typed(_)));
    if questions.waiting.len() < MAX_WAITING {
        questions.push(Question::Typed(TypedQuestion { command: command.clone(), doc, title, texts, scripts }));
        questions.lend_given(command);
    }
    app.view_changed();
}

/// `command` with the files a confined request gave it checked and made absolute.
pub(super) fn checked(app: &GlyphCraftApp, mut command: CommandRef) -> Result<CommandRef, String> {
    if let (Some(roots), Some(spec)) = (file_access::current(), glyphcraft_engine::find_command(&command.id)) {
        let checked = file_access::command::check_files(&app.session, spec.id, spec.files, &command.params, &roots);
        command.params = checked.map_err(|e| format!("{}: {e}", spec.id))?;
    }
    Ok(command)
}

/// Why an answer was refused that ran a command of an agent's, for the person who gave it.
const LENT: &str = "An agent gave the file and the options, so this reaches only the agent's folders: do it yourself from the File menu";

/// The question the person's `command` asks, kept for its answer; `None` runs the command as given.
pub fn ask(app: &mut GlyphCraftApp, command: &CommandRef) -> Option<Value> {
    if app.view.file_questions.waiting.len() >= MAX_WAITING {
        return None;
    }
    let saves = matches!(command.id.as_str(), "file.save" | "file.saveAs");
    if saves && file_questions::save_refused(&app.session, &command.id, &command.params) {
        return None;
    }
    let includes = if saves { includes(app, command) } else { None };
    let (kind, question) = match (command.id.as_str(), includes) {
        (_, Some(question)) => ("includes", Question::Includes(question)),
        ("file.open", None) => ("collection", Question::Members(members(app, command)?)),
        ("file.save" | "file.saveAs" | "file.exportUfo", None) => ("losses", Question::Losses(losses(app, command)?)),
        _ => return None,
    };
    app.view.file_questions.push(question);
    app.view.file_questions.lend_given(command);
    app.view_changed();
    Some(json!({ "question": kind }))
}

fn given<'a>(command: &'a CommandRef, key: &str) -> Option<&'a Value> {
    command.params.get(key).filter(|v| !v.is_null())
}

/// The included files the save `command` would leave unwritten.
fn includes(app: &GlyphCraftApp, command: &CommandRef) -> Option<IncludesQuestion> {
    if given(command, "includedFiles").is_some() || given(command, "strict").is_some() {
        return None;
    }
    let doc = app.session.active()?;
    if given(command, "document").is_some_and(|d| d.as_u64() != Some(doc.id)) {
        return None;
    }
    let files = glyphcraft_engine::include_files::waiting(&app.session, &command.params).ok().filter(|files| !files.is_empty())?;
    Some(IncludesQuestion { command: command.clone(), doc: doc.id, title: doc.shown_name(), files })
}

/// The members of the collection a `file.open` names, when it names no `face` and there are several.
fn members(app: &mut GlyphCraftApp, command: &CommandRef) -> Option<MembersQuestion> {
    if given(command, "face").is_some() {
        return None;
    }
    let path = given(command, "path")?.as_str()?;
    if !glyphcraft_engine::cmd::collection::is_collection_file(Path::new(path)) {
        return None;
    }
    // A collection that cannot be listed goes to `file.open`, which says why it cannot be opened.
    let reply = app.session.execute("collection.list", &json!({ "file": path })).ok()?;
    let text = |m: &Value, key: &str| m.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    let members: Vec<Member> = reply
        .get("members")?
        .as_array()?
        .iter()
        .take(MAX_MEMBERS)
        .filter_map(|m| {
            let index = u32::try_from(m.get("index")?.as_u64()?).ok()?;
            let glyphs = m.get("glyphs").and_then(Value::as_u64).unwrap_or(0);
            Some(Member { index, family: text(m, "family"), style: text(m, "style"), postscript: text(m, "postscriptName"), glyphs })
        })
        .collect();
    if members.len() < 2 {
        return None;
    }
    let file = Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    Some(MembersQuestion { command: command.clone(), file, members, reader: Reader::here() })
}

/// What the save or export `command` would leave out that the document's file does not already.
fn losses(app: &mut GlyphCraftApp, command: &CommandRef) -> Option<LossQuestion> {
    if given(command, "strict").is_some() {
        return None;
    }
    let doc = app.session.active()?;
    if given(command, "document").is_some_and(|d| d.as_u64() != Some(doc.id)) {
        return None;
    }
    let (id, title) = (doc.id, doc.shown_name());
    let mut asked = Map::new();
    for key in ["version", "smartComponents", "decomposeSmartStuff"] {
        if let Some(value) = given(command, key) {
            asked.insert(key.into(), value.clone());
        }
    }
    let export = command.id == "file.exportUfo";
    if export {
        asked.insert("exportUfo".into(), json!(true));
    } else if let Some(format) = given(command, "format") {
        asked.insert("format".into(), format.clone());
    } else if let Some(path) = given(command, "path").and_then(Value::as_str) {
        // A name without a source extension is saved in the native format, or refused.
        asked.insert("format".into(), json!(super::files::format_of(path)?));
    } else if super::files::needs_save_path(doc) {
        return None;
    }
    // A request the report refuses is refused by the command, which says why.
    let report = app.session.execute("file.lossReport", &Value::Object(asked)).ok()?;
    let fresh = report.get("fresh")?.as_array()?;
    if fresh.is_empty() {
        return None;
    }
    let format = report.get("format").and_then(Value::as_str).unwrap_or_default().to_string();
    let choice = !export && UFO_FORMATS.contains(&format.as_str());
    Some(LossQuestion {
        doc: id,
        title,
        losses: fresh.iter().take(MAX_LOSSES).map(loss).collect(),
        smart: if choice { report.get("smartComponents").and_then(Value::as_u64).unwrap_or(0) } else { 0 },
        outlines: given(command, "smartComponents").and_then(Value::as_str) == Some("outlines"),
        version: report.get("version").and_then(Value::as_u64),
        format,
        command: command.clone(),
    })
}

/// One entry of the loss report as the question shows it.
fn loss(entry: &Value) -> Loss {
    let of = |key: &'static str| entry.get(key).and_then(Value::as_array).filter(|l| !l.is_empty()).map(|l| (key, l));
    let (key, list) = ["items", "files", "glyphs"].into_iter().find_map(of).unzip();
    let names: Vec<&str> = list.into_iter().flatten().filter_map(Value::as_str).collect();
    // The report names only some of very many glyphs.
    let counted = entry.get("glyphCount").and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()).filter(|_| key == Some("glyphs"));
    let total = counted.unwrap_or(0).max(names.len());
    let mut details = names.iter().take(MAX_DETAILS).copied().collect::<Vec<_>>().join(", ");
    if names.len() > MAX_DETAILS {
        details.push_str(", …");
    }
    let shown = if key == Some("items") { MAX_ITEMS } else { MAX_NAMED };
    Loss {
        what: entry.get("what").and_then(Value::as_str).unwrap_or_default().to_string(),
        entries: entry.get("entries").and_then(Value::as_u64).unwrap_or(0),
        details,
        named: names.iter().take(shown).map(|name| (*name).to_owned()).collect(),
        items: key == Some("items"),
        more: total.saturating_sub(names.len().min(shown)),
    }
}

fn run(app: &mut GlyphCraftApp, command: &CommandRef) -> Result<(), String> {
    let p = &command.params;
    let closed = prune(app);
    let (proceed, font_only) = match params::string(p, "answer")? {
        None => return Ok(()),
        Some("proceed") => (true, false),
        Some("fontOnly") => (true, true),
        Some("cancel") => (false, false),
        Some(other) => return Err(format!("`answer` is proceed, fontOnly or cancel, not `{}`", params::quoted(other))),
    };
    // The answer was for the question that went, not for the next one.
    if let Some(closed) = closed {
        return Err(closed);
    }
    if app.view.file_questions.waiting.is_empty() {
        return Err("window.fileQuestion: no question is open".into());
    }
    if font_only && !matches!(app.view.file_questions.first(), Some((_, Question::Includes(_)))) {
        return Err("`answer`: fontOnly answers the question about included files".into());
    }
    let smart = params::string(p, "smartComponents")?;
    let faces = match p.get("faces").filter(|v| !v.is_null()) {
        None => Vec::new(),
        Some(v) => {
            let list = v.as_array().ok_or("`faces` is a list of member indexes")?;
            let faces: Option<Vec<u32>> = list.iter().map(|f| f.as_u64().and_then(|f| u32::try_from(f).ok())).collect();
            faces.ok_or("`faces` is a list of member indexes")?
        }
    };
    if proceed && let Some((_, Question::Members(q))) = app.view.file_questions.first() {
        if faces.is_empty() {
            return Err("`faces` names the members to open".into());
        }
        if let Some(unknown) = faces.iter().find(|f| !q.members.iter().any(|m| m.index == **f)) {
            return Err(format!("the collection has no font number {unknown}"));
        }
    }
    let (number, question) = app.view.file_questions.waiting.remove(0);
    let questions = &mut app.view.file_questions;
    let lent = questions.lent.iter().find(|(of, _)| *of == number).map(|(_, reader)| reader.clone());
    let open: Vec<u64> = questions.waiting.iter().map(|(of, _)| *of).collect();
    questions.lent.retain(|(of, _)| open.contains(of));
    app.view_changed();
    if !proceed {
        if matches!(question, Question::Typed(_)) {
            app.closing.stay();
        }
        app.status = match question {
            Question::Typed(q) if !q.saves() => "Nothing was closed.".into(),
            Question::Typed(_) | Question::Includes(_) | Question::Losses(_) => "Nothing was written.".into(),
            Question::Members(q) => format!("{} was not opened.", q.file),
        };
        return Ok(());
    }
    let go = |app: &mut GlyphCraftApp| match question {
        Question::Typed(q) => go_on(app, q),
        Question::Includes(q) => save_includes(app, &q, font_only),
        Question::Losses(q) => save(app, q, smart),
        Question::Members(q) => open_members(app, &q, &faces),
    };
    let Some(reader) = lent.filter(|_| Reader::here().is_free()) else { return go(app) };
    let asked = app.view.file_questions.last;
    let rights = reader.scope();
    let done = crate::control::for_reader(app, &rights, go).map_err(|e| crate::dialogs::lent::because(e, &rights, LENT));
    // It may ask what else there is to ask.
    let questions = &mut app.view.file_questions;
    questions.lent.extend(questions.waiting.iter().filter(|(number, _)| *number > asked).map(|(number, _)| (*number, reader.clone())));
    done
}

/// The command's parameters as a map.
fn params_of(command: &CommandRef) -> Map<String, Value> {
    command.params.as_object().cloned().unwrap_or_default()
}

/// Before a request answers with `command`: the names of the texts the answer throws away, for the reply. Refused while the
/// person typed more than the question names.
pub(super) fn thrown_by(app: &mut GlyphCraftApp, command: &CommandRef) -> Result<Vec<String>, String> {
    if command.params.get("answer").and_then(Value::as_str) != Some("proceed") {
        return Ok(Vec::new());
    }
    let typed = super::typed::only_typed(app);
    let Some((_, Question::Typed(q))) = app.view.file_questions.first() else { return Ok(Vec::new()) };
    if q.command.id == "app.quit" {
        super::close::under_settings(app)?;
    }
    let named = |text: &Unkept| q.texts.iter().any(|t| t.is_same(text));
    if let Some(more) = typed.iter().find(|text| q.doc.is_none_or(|doc| text.is_of(doc)) && !named(text)) {
        return Err(format!("`{}` was typed since the question opened: answer cancel and begin again", more.name));
    }
    Ok(typed.iter().filter(|text| named(text)).map(|text| text.name.clone()).collect())
}

/// Go On Without It: the texts are gone, and the command runs as it was fired, on the document it was fired for. The scripts
/// stay until the window closes: a question that comes next can still keep it open.
fn go_on(app: &mut GlyphCraftApp, q: TypedQuestion) -> Result<(), String> {
    super::typed::throw(app, &q.texts);
    app.closing.leave(q.scripts);
    // It says that nothing was done.
    app.status.clear();
    app.status_failed = false;
    if let Some(doc) = q.doc {
        super::close::activate(app, doc)?;
    }
    if super::close::fired(app, &q.command) {
        return Ok(());
    }
    app.apply_msg(GlyphCraftApp::route(q.command))
}

/// Write or Font Only: the command as it came, with the answer, on the document it was asked about. It may ask what else
/// there is to ask.
fn save_includes(app: &mut GlyphCraftApp, q: &IncludesQuestion, font_only: bool) -> Result<(), String> {
    super::close::activate(app, q.doc)?;
    let mut given = params_of(&q.command);
    if font_only {
        given.insert("includedFiles".into(), json!("leave"));
    } else {
        given = glyphcraft_engine::include_files::write_with(&given, &q.files);
    }
    app.apply_msg(Msg::run(&q.command.id, Value::Object(given)))
}

/// Save Anyway: the command as it came, with the answer, on the document it was asked about.
fn save(app: &mut GlyphCraftApp, q: LossQuestion, smart: Option<&str>) -> Result<(), String> {
    super::close::activate(app, q.doc)?;
    // A script can change the document while the question waits, and the answer allows only what was listed.
    if let Some(mut now) = losses(app, &q.command).filter(|now| !now.losses.iter().all(|loss| q.losses.contains(loss))) {
        if let Some(smart) = smart {
            now.outlines = smart == "outlines";
        }
        app.view.file_questions.ask_again(Question::Losses(now));
        return Err("nothing was written: the document changed while the question waited, and the list of what is left out is new".into());
    }
    let mut given = params_of(&q.command);
    given.insert("strict".into(), json!(false));
    if q.smart > 0
        && let Some(smart) = smart
    {
        given.insert("smartComponents".into(), json!(smart));
    }
    app.apply_msg(Msg::run(&q.command.id, Value::Object(given)))
}

/// Opens each member chosen as its own document, at most [`super::files::MAX_OPENED`]. One that cannot be opened does
/// not keep the others from opening; the last failure is reported.
fn open_members(app: &mut GlyphCraftApp, q: &MembersQuestion, faces: &[u32]) -> Result<(), String> {
    let mut failed = None;
    let mut seen = Vec::new();
    for face in faces {
        if seen.contains(face) || seen.len() >= super::files::MAX_OPENED {
            continue;
        }
        seen.push(*face);
        let mut given = params_of(&q.command);
        given.insert("face".into(), json!(face));
        if let Err(e) = app.apply_msg(Msg::run("file.open", Value::Object(given))) {
            failed = Some(e);
        }
    }
    failed.map_or(Ok(()), Err)
}

/// `ui.inspect`'s `fileQuestion`.
pub fn inspect(app: &GlyphCraftApp, out: &mut Map<String, Value>) {
    out.insert("fileQuestion".into(), state(app));
}

/// The files of `q` for whoever asks: the question has the names the person may see. A request that may read only some
/// folders gets what `file.questions` tells it, and none while another document shows.
fn told(app: &GlyphCraftApp, q: &IncludesQuestion) -> Vec<Waiting> {
    if glyphcraft_engine::file_access::current().is_none() {
        return q.files.clone();
    }
    if app.session.active().is_none_or(|doc| doc.id != q.doc) {
        return Vec::new();
    }
    glyphcraft_engine::include_files::waiting(&app.session, &q.command.params).unwrap_or_default()
}

/// The question as `ui.inspect` reports it.
pub fn state(app: &GlyphCraftApp) -> Value {
    let waiting = app.view.file_questions.waiting.len();
    match app.view.file_questions.first() {
        None => json!({ "open": false, "kind": null, "waiting": waiting }),
        Some((_, Question::Typed(q))) => {
            let title = q.doc.and_then(|id| app.session.documents().iter().find(|d| d.id == id)).map(DocState::shown_name);
            let texts: Vec<Value> = q.texts.iter().map(|t| json!({ "name": t.name, "why": t.why_told() })).collect();
            json!({
                "open": true, "kind": "typed", "command": q.command.id, "document": title, "texts": texts, "scripts": names(&q.scripts),
                "waiting": waiting,
            })
        }
        Some((_, Question::Includes(q))) => {
            let includes: Vec<Value> = told(app, q).iter().map(Waiting::json).collect();
            json!({
                "open": true, "kind": "includes", "command": q.command.id, "document": q.title, "includes": includes, "waiting": waiting,
            })
        }
        Some((_, Question::Losses(q))) => {
            let losses: Vec<Value> = q.losses.iter().map(|l| json!({ "what": l.what, "entries": l.entries, "details": l.details })).collect();
            json!({
                "open": true, "kind": "losses", "command": q.command.id, "document": q.title, "format": q.format, "losses": losses,
                "smartComponents": q.smart, "waiting": waiting,
            })
        }
        Some((_, Question::Members(q))) => {
            let members: Vec<Value> = q
                .members
                .iter()
                .filter(|_| q.reader.tells_here())
                .map(|m| json!({ "index": m.index, "family": m.family, "style": m.style, "postscriptName": m.postscript, "glyphs": m.glyphs }))
                .collect();
            let file = q.reader.tells_here().then_some(&q.file);
            json!({ "open": true, "kind": "collection", "command": q.command.id, "file": file, "members": members, "waiting": waiting })
        }
    }
}

#[cfg(test)]
#[path = "file_questions_tests.rs"]
mod tests;
