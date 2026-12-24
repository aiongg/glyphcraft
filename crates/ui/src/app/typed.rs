//! What is typed in the feature code editor and not in a document yet: the texts of included files ([`FileText`]) and the
//! code of the font's own entries ([`FeatureDraft`]).
//!
//! One rule for both: what is typed leaves the window only once its document has it. A text that is refused stays where
//! it was typed, with the reason, until its document takes it or the person throws it away.
//!
//! - [`follow`], before the messages of a frame, gives a text to its document when its field was left, or when another
//!   document shows.
//! - A person's Save, Save As, Close and Quit give every text first ([`keep`]). When one is refused they stop and ask
//!   ([`hold`], `app/file_questions.rs`): it goes on without the text, or nothing happens.
//!
//! A text always goes to the document it was typed in, and an entry's code only to that entry. While its field shows, it goes
//! there as when the field loses the keyboard: also over code that came from elsewhere meanwhile, which undo brings back.
//! Once the field is left, the entry has to have the code the text began from. The texts of a closed document are gone with it.

use craft::ui::runtime::commands::CommandRef;
use egui::Id;
use glyphcraft_engine::Session;
use glyphcraft_engine::include_files::File;
use serde_json::json;

use super::{GlyphCraftApp, Msg, file_questions};
use crate::panels::font_info::code_editor;
use crate::shell::font_info_tabs::{EntryKey, EntryKind, FeatureDraft};

const SET_INCLUDED: &str = "font.features.setIncluded";
const SET_CODE: &str = "font.features.setCode";

/// The text typed in an included file.
pub struct FileText {
    /// Where the field stands that it is typed in.
    slot: Id,
    document: u64,
    /// The file's name, as the code includes it.
    file: String,
    code: String,
    /// The version of the text it began from.
    version: String,
    /// The field was left: the document gets it in the next frame.
    due: bool,
    refused: Option<Refused>,
}

/// What the document said to a text.
struct Refused {
    why: String,
    /// The text as it was then. The field goes on from it.
    code: String,
}

impl FileText {
    /// Why its document did not take it.
    pub fn refusal(&self) -> Option<&str> {
        self.refused.as_ref().map(|refused| refused.why.as_str())
    }

    /// The text the field goes on from in place of the document's, once that refused one.
    pub fn base(&self) -> Option<&str> {
        self.refused.as_ref().map(|refused| refused.code.as_str())
    }

    /// The text, while it differs from the one the field goes on from.
    pub fn draft(&self) -> Option<&str> {
        Some(self.code.as_str()).filter(|code| self.base() != Some(*code))
    }

    fn is_of(&self, document: u64, file: &str) -> bool {
        self.document == document && self.file == file
    }

    fn command(&self) -> CommandRef {
        let params = json!({ "document": self.document, "include": self.file, "code": self.code, "version": self.version });
        CommandRef::with_params(SET_INCLUDED, params)
    }
}

/// The texts typed in included files.
#[derive(Default)]
pub struct FileTexts {
    list: Vec<FileText>,
    /// How many were thrown away: the fields start over when it changes.
    pub thrown: u64,
}

impl FileTexts {
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// The place of the text typed for `file` in the field at `slot`, or of one that was refused, which shows everywhere.
    fn at(&self, slot: Id, document: u64, file: &str) -> Option<usize> {
        let own = self.list.iter().position(|t| t.slot == slot && t.is_of(document, file));
        own.or_else(|| self.list.iter().position(|t| t.refused.is_some() && t.is_of(document, file)))
    }

    pub fn get(&self, slot: Id, document: u64, file: &str) -> Option<&FileText> {
        self.at(slot, document, file).and_then(|at| self.list.get(at))
    }

    /// The field at `slot` holds `code` for `file` now; `left`: the keyboard left it.
    pub fn typed(&mut self, slot: Id, document: u64, file: &File, code: String, left: bool) {
        let at = self.at(slot, document, &file.name);
        if let Some(text) = at.and_then(|at| self.list.get_mut(at)) {
            // It goes on from the text the last one began from, unless the document has that one by now.
            if text.code == *file.code {
                text.version = file.version();
            }
            text.code = code;
            text.due |= left;
            return;
        }
        self.list.push(FileText { slot, document, file: file.name.clone(), code, version: file.version(), due: left, refused: None });
    }

    /// The field at `slot` holds the text again that it began from.
    pub fn untyped(&mut self, slot: Id, document: u64, file: &str) {
        let Some(at) = self.at(slot, document, file) else { return };
        match self.list.get_mut(at) {
            Some(FileText { refused: Some(refused), code, .. }) => *code = refused.code.clone(),
            _ => drop(self.list.remove(at)),
        }
    }

    /// The field at `slot` shows no file any more.
    pub fn leave(&mut self, slot: Id) {
        for text in self.list.iter_mut().filter(|t| t.slot == slot && t.refused.is_none()) {
            text.due = true;
        }
    }

    /// The names of the files of `document` with a text here, each once.
    pub fn files(&self, document: u64) -> Vec<String> {
        let mut names: Vec<String> = self.list.iter().filter(|t| t.document == document).map(|t| t.file.clone()).collect();
        names.sort();
        names.dedup();
        names
    }

    pub fn holds(&self, document: u64, file: &str) -> bool {
        self.list.iter().any(|t| t.is_of(document, file))
    }

    pub fn is_refused(&self, document: u64, file: &str) -> bool {
        self.list.iter().any(|t| t.refused.is_some() && t.is_of(document, file))
    }

    /// `file` can't be changed any more: what is typed in it stays as it is, with `why`.
    pub fn refuse(&mut self, document: u64, file: &str, why: &str) {
        for text in self.list.iter_mut().filter(|t| t.refused.is_none() && t.is_of(document, file)) {
            text.due = false;
            text.refused = Some(Refused { why: why.to_string(), code: text.code.clone() });
        }
    }

    /// `file` can be changed again: its document is asked once more.
    pub fn retry(&mut self, document: u64, file: &str) {
        for text in self.list.iter_mut().filter(|t| t.refused.is_some() && t.is_of(document, file)) {
            text.due = true;
        }
    }

    /// Throws away what is typed in `file`.
    pub fn throw(&mut self, document: u64, file: &str) {
        self.list.retain(|t| !t.is_of(document, file));
        self.thrown = self.thrown.wrapping_add(1);
    }
}

/// What the code editor calls the text of the file `name`. No entry has that place.
pub fn file_key(name: &str) -> EntryKey {
    EntryKey { kind: EntryKind::Prefix, name: name.to_string(), index: usize::MAX }
}

/// A text its document refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unkept {
    /// The file or the entry, after the document's title when another one shows.
    pub name: String,
    pub why: String,
    document: u64,
    of: Of,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Of {
    File(String),
    Entry(EntryKey),
}

impl Unkept {
    fn new(session: &Session, document: u64, of: Of, why: String) -> Unkept {
        let own = match &of {
            Of::File(file) => file.clone(),
            Of::Entry(key) if key.name.trim().is_empty() => key.kind.name().to_string(),
            Of::Entry(key) => key.name.clone(),
        };
        let other = session.documents().iter().find(|d| d.id == document && session.active().is_none_or(|active| active.id != document));
        let name = other.map_or_else(|| own.clone(), |doc| format!("{}: {own}", doc.title));
        Unkept { name, why, document, of }
    }
}

/// `texts` with their reasons, for the status line and the errors of commands.
pub fn said(texts: &[Unkept]) -> String {
    let each: Vec<String> = texts.iter().map(|text| format!("{}: {}", text.name, text.why)).collect();
    format!("typed text was not kept, so nothing was done ({})", each.join("; "))
}

/// The error of `command` without the command's name.
fn reason(error: &str, command: &str) -> String {
    let mut rest = error;
    while let Some(after) = rest.strip_prefix(command).and_then(|rest| rest.strip_prefix(": ")) {
        rest = after;
    }
    rest.to_string()
}

fn is_open(session: &Session, document: u64) -> bool {
    session.documents().iter().any(|doc| doc.id == document)
}

/// Gives the documents the texts of files that `which` says yes to. Returns those refused; they stay.
fn give_files(app: &mut GlyphCraftApp, which: impl Fn(&FileText) -> bool) -> Vec<Unkept> {
    let mut unkept = Vec::new();
    let mut at = 0;
    while let Some(text) = app.view.typed_files.list.get(at) {
        let open = is_open(&app.session, text.document);
        if open && !which(text) {
            at += 1;
            continue;
        }
        let command = text.command();
        let given = if open { app.apply_msg(GlyphCraftApp::route(command)) } else { Ok(()) };
        let Err(error) = given else {
            app.view.typed_files.list.remove(at);
            continue;
        };
        let why = reason(&error, SET_INCLUDED);
        if let Some(text) = app.view.typed_files.list.get_mut(at) {
            text.due = false;
            text.refused = Some(Refused { why: why.clone(), code: text.code.clone() });
            unkept.push(Unkept::new(&app.session, text.document, Of::File(text.file.clone()), why));
        }
        at += 1;
    }
    unkept
}

/// Whether the code editor does not show the text of `key` in `document` any more; `shows` is the document that shows.
fn is_left(window: Option<&egui::Context>, shows: Option<u64>, document: u64, key: &EntryKey) -> bool {
    Some(document) != shows || window.is_some_and(|ctx| code_editor::left(ctx, key))
}

/// Puts `draft` into its entry; the error says why it can't go there. `typing`: its field shows it.
fn give_draft(app: &mut GlyphCraftApp, draft: &FeatureDraft, typing: bool) -> Result<(), String> {
    let Some(doc) = app.session.documents().iter().find(|doc| doc.id == draft.document) else { return Ok(()) };
    let Some(entry) = draft.key.snippet(&doc.font.features) else { return Err("the font has no such entry any more".into()) };
    if entry.code == draft.code {
        return Ok(());
    }
    if !typing && entry.code != draft.was {
        return Err("its code was changed meanwhile".into());
    }
    let params = draft.key.with(&[("document", json!(draft.document)), ("code", json!(draft.code))]);
    app.apply_msg(Msg::run(SET_CODE, params)).map_err(|error| reason(&error, SET_CODE))
}

/// Drops `draft`.
fn forget(app: &mut GlyphCraftApp, draft: &FeatureDraft) {
    let view = &mut app.view.font_info.features;
    view.left.retain(|left| left != draft);
    if view.draft.as_ref() == Some(draft) {
        view.draft = None;
    }
    app.view_changed();
}

/// The editor shows something else than the entry of `draft`, which goes into the font. One that is refused waits in
/// [`FeaturesView::left`](crate::shell::font_info_tabs::FeaturesView::left).
fn set_aside(app: &mut GlyphCraftApp, draft: &FeatureDraft) -> Option<Unkept> {
    let given = give_draft(app, draft, false);
    forget(app, draft);
    let why = given.err()?;
    let view = &mut app.view.font_info.features;
    view.left.retain(|left| !left.same_entry(draft));
    view.left.push(draft.clone());
    Some(Unkept::new(&app.session, draft.document, Of::Entry(draft.key.clone()), why))
}

/// The code editor holds `draft` now, or the stored code again.
pub(super) fn drafted(app: &mut GlyphCraftApp, draft: Option<FeatureDraft>) {
    let before = app.view.font_info.features.draft.take();
    let mut next = draft;
    if let (Some(before), Some(next)) = (&before, &mut next) {
        if before.same_entry(next) {
            next.was.clone_from(&before.was);
        } else if let Some(unkept) = set_aside(app, before) {
            app.status_failed = true;
            app.status = said(&[unkept]);
        }
    }
    app.view.font_info.features.draft = next;
}

/// An entry got new code: a draft that says the same is in the font.
pub(super) fn settled(app: &mut GlyphCraftApp) {
    let view = &app.view.font_info.features;
    let stored = |draft: &&FeatureDraft| {
        let doc = app.session.documents().iter().find(|doc| doc.id == draft.document);
        doc.and_then(|doc| draft.key.snippet(&doc.font.features)).is_some_and(|entry| entry.code == draft.code)
    };
    let done: Vec<FeatureDraft> = view.left.iter().chain(view.draft.as_ref()).filter(stored).cloned().collect();
    for draft in &done {
        forget(app, draft);
    }
}

/// Gives the documents what the person left: a field, or the document it was typed in. Returns what to say of those
/// refused, each once: from then on they wait for [`keep`].
pub(super) fn follow(app: &mut GlyphCraftApp) -> Vec<String> {
    let draft = app.view.font_info.features.draft.clone();
    if app.view.typed_files.is_empty() && draft.is_none() {
        return Vec::new();
    }
    // A preview that something else than a place has open refuses every change.
    if app.session.interaction().is_some() && !app.change_open {
        return Vec::new();
    }
    let shows = app.session.active().map(|doc| doc.id);
    let window = app.window.clone();
    let left = |document: u64, key: &EntryKey| is_left(window.as_ref(), shows, document, key);
    let mut unkept = give_files(app, |text| text.due || text.refused.is_none() && left(text.document, &file_key(&text.file)));
    if let Some(draft) = draft.filter(|draft| left(draft.document, &draft.key)) {
        unkept.extend(set_aside(app, &draft));
    }
    unkept.iter().map(|text| format!("{}: {}", text.name, text.why)).collect()
}

/// Gives the document `of`, or every one, all that is typed for it. Returns what was refused.
pub(super) fn keep(app: &mut GlyphCraftApp, of: Option<u64>) -> Vec<Unkept> {
    let wanted = |document: u64| of.is_none_or(|of| of == document);
    let mut unkept = give_files(app, |text| wanted(text.document));
    let view = &app.view.font_info.features;
    let drafts: Vec<FeatureDraft> = view.left.iter().chain(view.draft.as_ref()).filter(|draft| wanted(draft.document)).cloned().collect();
    let shows = app.session.active().map(|doc| doc.id);
    for draft in drafts {
        let shown = app.view.font_info.features.draft.as_ref() == Some(&draft);
        let typing = shown && !is_left(app.window.as_ref(), shows, draft.document, &draft.key);
        match give_draft(app, &draft, typing) {
            Ok(()) => forget(app, &draft),
            Err(why) => unkept.push(Unkept::new(&app.session, draft.document, Of::Entry(draft.key.clone()), why)),
        }
    }
    unkept
}

/// Before a person's `command` saves or closes the document `of`, or every one: [`keep`]. Whether it has to wait, because
/// a text was refused; the question that opened runs it again.
pub(super) fn hold(app: &mut GlyphCraftApp, command: &CommandRef, of: Option<u64>) -> bool {
    let unkept = keep(app, of);
    if unkept.is_empty() {
        return false;
    }
    app.status_failed = true;
    app.status = said(&unkept);
    file_questions::ask_typed(app, command, of, unkept);
    true
}

/// Throws `texts` away. Their fields start over with what the documents have.
pub(super) fn throw(app: &mut GlyphCraftApp, texts: &[Unkept]) {
    for text in texts {
        match &text.of {
            Of::File(file) => app.view.typed_files.throw(text.document, file),
            Of::Entry(key) => {
                let of = |draft: &FeatureDraft| draft.document == text.document && draft.key == *key;
                let view = &mut app.view.font_info.features;
                view.left.retain(|draft| !of(draft));
                view.draft.take_if(|draft| of(draft));
                view.thrown = view.thrown.wrapping_add(1);
            }
        }
    }
    app.view_changed();
}
