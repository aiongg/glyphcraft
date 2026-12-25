//! What is typed in the feature code editor and not in a document yet: the code of the font's own entries
//! ([`FeatureDraft`]) and the texts of included files ([`FileText`]), which the window takes only with [`EDITS_FILES`].
//!
//! The rule, for both. While a text is held here, its field is bound to what the text began from (`base`), never to what
//! the document has by now. A held text goes only when
//!
//! 1. its document has it: the command that gives it succeeded, or the document has that very text already;
//! 2. its document was closed;
//! 3. the person threw it away, or came back in the field to what it began from.
//!
//! What follows from it:
//!
//! - A field that ends its typing in any other way, with or without a commit, gives the text ([`left`]); so does a field
//!   that is not drawn any more, and one of a document that does not show ([`follow`]).
//! - A person's Save, Save As, Close and Quit give every text first ([`keep`]). When one is refused they stop and ask
//!   ([`hold`], `app/file_questions.rs`): it goes on without the text, or nothing happens. Quit asks there too about the unsaved
//!   scripts that are too large to be kept over a restart.
//! - A text goes to the document and the entry it was typed in, also after the entry moved ([`relocate`]), and only over the
//!   code it began from. Over newer code it is refused; the person may put it there all the same ([`put`]).
//! - What a field reported before it saw that its text was given goes on from the text that was given ([`Given`]): while
//!   a save waits, whole passes of typing wait behind it.
//! - A request gives no text, since the person may be in the middle of a word ([`only_typed`]). Its Close and Quit are
//!   refused unless they discard, and then name what was lost; its Save writes the font as it is and names what is missing.
//! - A refused text becomes the base its field goes on from, with the reason beside it. It is given again by the next Save
//!   or when it is typed on. One whose entry is gone, or whose field does not show, is listed over the code.

use std::sync::Arc;

use std::borrow::Cow;

use craft::ui::runtime::commands::CommandRef;
use egui::Id;
use glyphcraft_engine::Session;
use glyphcraft_engine::file_access::{Reader, as_told};
use glyphcraft_engine::include_files::File;
use glyphcraft_model::{Features, Snippet};
use serde_json::json;

use super::{GlyphCraftApp, Msg, ViewMsg, file_questions};
use crate::panels::font_info::code_editor;
use crate::places::features::included::EDITS_FILES;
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
    /// The text its field goes on from: the one it began from, or its own as it was when the field was left or the
    /// document refused it.
    base: String,
    /// The base is a text of its own, which the document does not have.
    own_base: bool,
    /// The version of the text it began from.
    version: String,
    /// The field was left: the document gets it in the next frame.
    due: bool,
    /// Why its document did not take it.
    refused: Option<String>,
}

impl FileText {
    /// Why its document did not take it.
    pub fn refusal(&self) -> Option<&str> {
        self.refused.as_deref()
    }

    /// The text the field goes on from in place of the document's.
    pub fn base(&self) -> &str {
        &self.base
    }

    /// The text, while it differs from the one the field goes on from.
    pub fn draft(&self) -> Option<&str> {
        Some(self.code.as_str()).filter(|code| *code != self.base)
    }

    /// The field goes on from the text as it is now.
    fn rest(&mut self) {
        self.base.clone_from(&self.code);
        self.own_base = true;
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
pub struct FileTexts {
    list: Vec<FileText>,
    /// Whether the window takes typing in included files.
    pub edits: bool,
    /// How many were thrown away: the fields start over when it changes.
    pub thrown: u64,
}

impl Default for FileTexts {
    fn default() -> FileTexts {
        FileTexts { list: Vec::new(), edits: EDITS_FILES, thrown: 0 }
    }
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

    /// The field at `slot`, which goes on from `was`, holds `code` for `file` now; `left`: it ended its typing with it.
    pub fn typed(&mut self, slot: Id, document: u64, file: &File, (was, code): (String, String), left: bool) {
        let at = self.at(slot, document, &file.name);
        if let Some(text) = at.and_then(|at| self.list.get_mut(at)) {
            // It goes on from the text the last one began from, unless the document has that one by now.
            if text.code == *file.code {
                text.version = file.version();
            }
            text.code = code;
            text.due |= left;
            if left {
                text.rest();
            }
            return;
        }
        let version = file.version();
        let mut text = FileText { slot, document, file: file.name.clone(), code, base: was, own_base: false, version, due: left, refused: None };
        if left {
            text.rest();
        }
        self.list.push(text);
    }

    /// The person came back to the text the field at `slot` goes on from.
    pub fn untyped(&mut self, slot: Id, document: u64, file: &str) {
        let Some(at) = self.at(slot, document, file) else { return };
        match self.list.get_mut(at) {
            Some(text) if text.own_base => text.code.clone_from(&text.base),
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
            text.refused = Some(why.to_string());
            text.rest();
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
    /// To whom `why` was said.
    reader: Reader,
    /// The title of the document, when another one shows.
    title: Option<String>,
    /// The kind of an entry without a name: `name` then has the English word for it.
    nameless: Option<EntryKind>,
    document: u64,
    of: Of,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Of {
    File(String),
    /// The draft with this id.
    Entry(u64),
}

impl Unkept {
    fn file(session: &Session, text: &FileText, why: String) -> Unkept {
        Unkept::new(session, text.document, &text.file, Of::File(text.file.clone()), why)
    }

    fn entry(session: &Session, draft: &FeatureDraft, why: String) -> Unkept {
        let nameless = draft.key.name.trim().is_empty().then_some(draft.key.kind);
        Unkept { nameless, ..Unkept::new(session, draft.document, draft.key.said(), Of::Entry(draft.id), why) }
    }

    fn new(session: &Session, document: u64, own: &str, of: Of, why: String) -> Unkept {
        let other = session.documents().iter().find(|d| d.id == document && session.active().is_none_or(|active| active.id != document));
        let name = other.map_or_else(|| own.to_string(), |doc| format!("{}: {own}", doc.title));
        Unkept { name, why, reader: Reader::here(), title: other.map(|doc| doc.title.clone()), nameless: None, document, of }
    }

    /// Whether `other` is a text of the same file or entry.
    pub(super) fn is_same(&self, other: &Unkept) -> bool {
        self.document == other.document && self.of == other.of
    }

    pub(super) fn is_of(&self, document: u64) -> bool {
        self.document == document
    }

    /// The name for the window, where `word` gives what an entry without one is called.
    pub fn named<'a>(&'a self, word: impl Fn(EntryKind) -> &'a str) -> Cow<'a, str> {
        match (self.nameless.map(word), &self.title) {
            (None, _) => Cow::Borrowed(&self.name),
            (Some(own), None) => Cow::Borrowed(own),
            (Some(own), Some(title)) => Cow::Owned(format!("{title}: {own}")),
        }
    }

    /// [`Self::why`] as whoever asks may know it.
    pub fn why_told(&self) -> &str {
        as_told(&self.why, &self.reader)
    }

    fn line(&self) -> String {
        format!("{}: {}", self.name, self.why)
    }
}

/// `texts` with their reasons, for the status line and the errors of commands.
pub fn said(texts: &[Unkept]) -> String {
    let list: Vec<String> = texts.iter().map(Unkept::line).collect();
    format!("typed text was not kept, so nothing was done ({})", list.join("; "))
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
            text.refused = Some(why.clone());
            text.rest();
            unkept.push(Unkept::file(&app.session, text, why));
        }
        at += 1;
    }
    unkept
}

/// Whether no field holds the text of `key` in `document` any more; `shows` is the document that shows.
fn is_left(window: Option<&egui::Context>, shows: Option<u64>, document: u64, key: &EntryKey) -> bool {
    Some(document) != shows || window.is_some_and(|ctx| code_editor::left(ctx, document, key))
}

/// A typed code the font got. Its field went on from `from`, and does until it is drawn again.
pub struct Given {
    document: u64,
    key: EntryKey,
    from: String,
    to: String,
}

/// Notes that the entry of `draft` has its code.
fn note_given(app: &mut GlyphCraftApp, draft: &FeatureDraft) {
    let list = &mut app.view.typed_given;
    list.retain(|g| !(g.document == draft.document && g.key == draft.key && g.from == draft.base));
    list.push(Given { document: draft.document, key: draft.key.clone(), from: draft.base.clone(), to: draft.code.clone() });
}

/// The entry of `typed` and the code it got from its field after the pass that reported `typed`, while it still has it.
fn given_since(app: &GlyphCraftApp, typed: &FeatureDraft) -> Option<(EntryKey, String)> {
    let doc = app.session.documents().iter().find(|doc| doc.id == typed.document)?;
    // The entry may have moved since the field was drawn.
    let moved = locate(typed, &doc.font.features);
    let mut given = app.view.typed_given.iter().rev().filter(|g| g.document == typed.document && g.from == typed.was);
    let given = given.find(|g| g.key == typed.key || moved.as_ref() == Some(&g.key))?;
    // So may it after it got the code. One that has the code alone may be another entry.
    let was = FeatureDraft { document: given.document, key: given.key.clone(), was: given.to.clone(), code_twin: true, ..FeatureDraft::default() };
    let key = locate(&was, &doc.font.features)?;
    let has = key.snippet(&doc.font.features).is_some_and(|entry| entry.code == given.to);
    has.then(|| (key, given.to.clone()))
}

/// Whether nothing can be given now: a preview that something else than a place has open refuses every change.
fn waits(app: &GlyphCraftApp) -> bool {
    app.session.interaction().is_some() && !app.change_open
}

const GONE: &str = "the font has no such entry any more";
const AGAIN: &str = "its entry was taken out of the font and put back meanwhile";
const ONLY_TYPED: &str = "it is typed in the window and not in its font yet";
const CHANGED: &str = "its code was changed meanwhile";

/// Whether another entry of the group of `draft` has its name and its code, or its code alone, as the text began.
fn twins(draft: &FeatureDraft, features: &Features) -> (bool, bool) {
    let group = draft.key.kind.group(features).iter().enumerate().filter(|(index, e)| *index != draft.key.index && e.code == draft.was);
    group.fold((false, false), |(both, _), (_, e)| (both || e.name == draft.key.name, true))
}

/// Where the entry stands now that `draft` was typed in: at its place, else where the one entry with its name and the
/// code the text began from is (it moved), else at its place with other code, else where the one entry of its name is,
/// else at its place under another name (it was renamed). An entry that had a twin as the text began is not looked for
/// by what the two have in common.
fn locate(draft: &FeatureDraft, features: &Features) -> Option<EntryKey> {
    let group = draft.key.kind.group(features);
    let one = |fits: &dyn Fn(&Snippet) -> bool| {
        let mut found = group.iter().enumerate().filter(|(_, e)| fits(e)).map(|(index, _)| index);
        let first = found.next().filter(|_| found.next().is_none())?;
        Some(EntryKey { index: first, ..draft.key.clone() })
    };
    let here = group.get(draft.key.index);
    let named = here.is_some_and(|e| e.name == draft.key.name);
    if named && here.is_some_and(|e| e.code == draft.was) {
        return Some(draft.key.clone());
    }
    let moved = if draft.twin { None } else { one(&|e: &Snippet| e.name == draft.key.name && e.code == draft.was) };
    if moved.is_some() {
        return moved;
    }
    if named {
        return Some(draft.key.clone());
    }
    let only = if draft.key.name.trim().is_empty() { None } else { one(&|e: &Snippet| e.name == draft.key.name) };
    let renamed = here.filter(|e| !draft.code_twin && !draft.was.trim().is_empty() && e.code == draft.was);
    only.or_else(|| renamed.map(|e| EntryKey { name: e.name.clone(), ..draft.key.clone() }))
}

/// Brings the keys of the held drafts in line with their fonts, and drops those of closed documents. No two get one entry.
fn relocate(app: &mut GlyphCraftApp) {
    let drafts = &mut app.view.font_info.features.drafts;
    if drafts.is_empty() {
        return;
    }
    let documents = app.session.documents();
    let before = drafts.len();
    drafts.retain(|draft| documents.iter().any(|doc| doc.id == draft.document));
    let mut changed = drafts.len() != before;
    let mut taken: Vec<(u64, EntryKey)> = Vec::new();
    for draft in drafts.iter_mut() {
        let Some(doc) = documents.iter().find(|doc| doc.id == draft.document) else { continue };
        let at = locate(draft, &doc.font.features).filter(|key| !taken.iter().any(|(of, other)| *of == draft.document && other == key));
        changed |= draft.gone != at.is_none();
        let back = draft.gone && at.is_some();
        draft.gone = at.is_none();
        let Some(key) = at else { continue };
        if back && draft.refused.as_deref() == Some(GONE) {
            draft.refused = Some(AGAIN.into());
        }
        if draft.key != key {
            // Its field was that of the old place.
            draft.due = true;
            draft.key = key.clone();
            changed = true;
        }
        taken.push((draft.document, key));
    }
    if changed {
        app.view_changed();
    }
}

/// Gives the entry of the draft `id` its text. One that is refused stays; the return says why.
fn give(app: &mut GlyphCraftApp, id: u64) -> Option<Unkept> {
    let draft = app.view.font_info.features.held(id)?.clone();
    let given = give_draft(app, &draft);
    let view = &mut app.view.font_info.features;
    let unkept = match given {
        Ok(()) => {
            view.drafts.retain(|held| held.id != id);
            note_given(app, &draft);
            None
        }
        Err(why) => {
            if let Some(held) = view.drafts.iter_mut().find(|held| held.id == id) {
                held.due = false;
                held.base.clone_from(&held.code);
                held.refused = Some(why.clone());
            }
            Some(Unkept::entry(&app.session, &draft, why))
        }
    };
    app.view_changed();
    unkept
}

fn give_draft(app: &mut GlyphCraftApp, draft: &FeatureDraft) -> Result<(), String> {
    let Some(doc) = app.session.documents().iter().find(|doc| doc.id == draft.document) else { return Ok(()) };
    let entry = draft.key.snippet(&doc.font.features).filter(|_| !draft.gone).ok_or(GONE)?;
    if entry.code == draft.code {
        return Ok(());
    }
    if entry.code != draft.was {
        return Err(CHANGED.into());
    }
    let params = draft.key.with(&[("document", json!(draft.document)), ("code", json!(draft.code))]);
    app.apply_msg(Msg::run(SET_CODE, params)).map_err(|error| reason(&error, SET_CODE))
}

/// Holds the text a field reports, which goes on from `typed.was`, and returns its id; `None` when the person came back
/// to that.
fn take(app: &mut GlyphCraftApp, mut typed: FeatureDraft) -> Option<u64> {
    relocate(app);
    let since = given_since(app, &typed);
    let doc = app.session.documents().iter().find(|doc| doc.id == typed.document)?;
    let view = &mut app.view.font_info.features;
    let mut at = view.drafts.iter().position(|held| !held.gone && held.same_entry(&typed));
    if at.is_none() && !view.drafts.is_empty() {
        // The entry may have moved after the field was drawn.
        let key = locate(&typed, &doc.font.features);
        at = view.drafts.iter().position(|held| !held.gone && held.document == typed.document && key.as_ref() == Some(&held.key));
    }
    let Some(at) = at else {
        let base = typed.was.clone();
        if let Some((key, to)) = since {
            typed.key = key;
            typed.was = to;
        }
        if typed.code == typed.was {
            return None;
        }
        // One that came back to what the field goes on from, after the font got a text from it, is to be given.
        let due = typed.code == base;
        view.last_draft = view.last_draft.wrapping_add(1);
        let id = view.last_draft;
        let (twin, code_twin) = twins(&typed, &doc.font.features);
        view.drafts.push(FeatureDraft { id, base, twin, code_twin, due, gone: false, refused: None, ..typed });
        return Some(id);
    };
    let mut held = view.drafts.remove(at);
    // The field may have reported it before it saw that the base became another one.
    let back = typed.code == held.base;
    if back && held.base == held.was {
        return None;
    }
    let id = held.id;
    held.code = if back { held.base.clone() } else { typed.code };
    // One that came back to a text the field was left with is still to be given.
    held.due = back && held.refused.is_none();
    // The one typed last is the one that is checked.
    view.drafts.push(held);
    (!back).then_some(id)
}

/// The code editor holds `typed` now, or what it goes on from again.
pub(super) fn drafted(app: &mut GlyphCraftApp, typed: FeatureDraft) {
    take(app, typed);
}

/// The code editor ended its typing with `typed`, which goes into the font.
pub(super) fn left(app: &mut GlyphCraftApp, typed: FeatureDraft) -> Result<(), String> {
    let Some(id) = take(app, typed) else { return Ok(()) };
    if waits(app) {
        if let Some(held) = app.view.font_info.features.drafts.iter_mut().find(|held| held.id == id) {
            held.due = true;
            held.base.clone_from(&held.code);
        }
        return Ok(());
    }
    give(app, id).map_or(Ok(()), |unkept| Err(unkept.line()))
}

/// The person puts the draft `id` into its entry over the code that is there now.
pub(super) fn put(app: &mut GlyphCraftApp, id: u64) -> Result<(), String> {
    relocate(app);
    let Some(draft) = app.view.font_info.features.held(id).filter(|draft| !draft.gone).cloned() else { return Ok(()) };
    let doc = app.session.documents().iter().find(|doc| doc.id == draft.document);
    let now = doc.and_then(|doc| Some((draft.key.snippet(&doc.font.features)?.code.clone(), Arc::clone(&doc.font))));
    if let Some((was, font)) = now
        && let Some(held) = app.view.font_info.features.drafts.iter_mut().find(|held| held.id == id)
    {
        held.was = was;
        (held.twin, held.code_twin) = twins(held, &font.features);
    }
    give(app, id).map_or(Ok(()), |unkept| Err(unkept.line()))
}

/// Throws the draft `id` away. Its field starts over with what the font has.
pub(super) fn discard(app: &mut GlyphCraftApp, id: u64) {
    let view = &mut app.view.font_info.features;
    view.drafts.retain(|held| held.id != id);
    view.thrown = view.thrown.wrapping_add(1);
    app.view_changed();
}

/// Whether the entry of `draft` has its very code.
fn is_there(session: &Session, draft: &FeatureDraft) -> bool {
    let doc = session.documents().iter().find(|doc| doc.id == draft.document && !draft.gone);
    doc.and_then(|doc| draft.key.snippet(&doc.font.features)).is_some_and(|entry| entry.code == draft.code)
}

/// An entry got new code: a draft that says the same is in the font.
pub(super) fn settled(app: &mut GlyphCraftApp) {
    relocate(app);
    let drafts = std::mem::take(&mut app.view.font_info.features.drafts);
    let (there, held): (Vec<FeatureDraft>, Vec<FeatureDraft>) = drafts.into_iter().partition(|draft| is_there(&app.session, draft));
    app.view.font_info.features.drafts = held;
    for draft in &there {
        note_given(app, draft);
    }
}

/// Whether `msg` is what a field reports of the code typed in it.
fn reports(msg: &Msg) -> bool {
    match msg {
        Msg::For(_, inner) => reports(inner),
        Msg::View(view) => matches!(view, ViewMsg::FeatureDraft(_) | ViewMsg::FeatureLeft(_)),
        _ => false,
    }
}

/// Gives the documents what the person left: a field, or the document it was typed in. Returns what to say of those
/// refused, each once: from then on they wait for [`keep`].
pub(super) fn follow(app: &mut GlyphCraftApp) -> Vec<String> {
    // While a save waits, so do reports from before a text was given; those that waited behind it run in this pass.
    if !app.held.waits() && !super::front::waiting(app).any(reports) {
        app.view.typed_given.clear();
    }
    relocate(app);
    if app.view.typed_files.is_empty() && app.view.font_info.features.drafts.is_empty() || waits(app) {
        return Vec::new();
    }
    let shows = app.session.active().map(|doc| doc.id);
    let window = app.window.clone();
    let left = |document: u64, key: &EntryKey| is_left(window.as_ref(), shows, document, key);
    let mut unkept = give_files(app, |text| text.due || text.refused.is_none() && left(text.document, &file_key(&text.file)));
    let waiting = app.view.font_info.features.drafts.iter().filter(|draft| draft.refused.is_none());
    let due: Vec<u64> = waiting.filter(|draft| draft.due || draft.gone || left(draft.document, &draft.key)).map(|draft| draft.id).collect();
    for id in due {
        unkept.extend(give(app, id));
    }
    unkept.iter().map(Unkept::line).collect()
}

/// Gives the document `of`, or every one, all that is typed for it. Returns what was refused.
pub(super) fn keep(app: &mut GlyphCraftApp, of: Option<u64>) -> Vec<Unkept> {
    let wanted = |document: u64| of.is_none_or(|of| of == document);
    let mut unkept = give_files(app, |text| wanted(text.document));
    relocate(app);
    let drafts: Vec<u64> = app.view.font_info.features.drafts.iter().filter(|draft| wanted(draft.document)).map(|draft| draft.id).collect();
    for id in drafts {
        unkept.extend(give(app, id));
    }
    unkept
}

/// The texts that no document has, each once. Unlike [`keep`] it gives none.
pub(super) fn only_typed(app: &mut GlyphCraftApp) -> Vec<Unkept> {
    relocate(app);
    let session = &app.session;
    let why = |refused: &Option<String>| refused.clone().unwrap_or_else(|| ONLY_TYPED.into());
    let files = app.view.typed_files.list.iter().filter(|text| is_open(session, text.document));
    let files = files.map(|text| Unkept::file(session, text, why(&text.refused)));
    let drafts = app.view.font_info.features.drafts.iter().filter(|draft| !is_there(session, draft));
    let drafts = drafts.map(|draft| Unkept::entry(session, draft, why(&draft.refused)));
    let mut texts: Vec<Unkept> = Vec::new();
    for text in files.chain(drafts) {
        // Two fields may hold texts of one file.
        if !texts.iter().any(|t| t.is_same(&text)) {
            texts.push(text);
        }
    }
    texts
}

/// [`only_typed`] for the engine, whose commands answer a request with it.
pub(super) fn held(app: &mut GlyphCraftApp) -> Vec<glyphcraft_engine::held_texts::HeldText> {
    only_typed(app).into_iter().map(|text| glyphcraft_engine::held_texts::HeldText { document: text.document, name: text.name }).collect()
}

/// Before a person's `command` saves or closes the document `of`, or every one: [`keep`]. Whether it has to wait, because
/// a text was refused, or quitting would lose unsaved scripts; the question that opened runs it again.
pub(super) fn hold(app: &mut GlyphCraftApp, command: &CommandRef, of: Option<u64>) -> bool {
    let unkept = keep(app, of);
    ask(app, command, of, unkept)
}

/// Asks before `command` about the texts `unkept` and, when it quits, about the unsaved scripts. Whether there is anything to
/// ask.
pub(super) fn ask(app: &mut GlyphCraftApp, command: &CommandRef, of: Option<u64>, unkept: Vec<Unkept>) -> bool {
    let scripts = if command.id == "app.quit" { super::close::scripts_to_ask(app) } else { Vec::new() };
    if unkept.is_empty() && scripts.is_empty() {
        return false;
    }
    let mut words = Vec::new();
    if !unkept.is_empty() {
        words.push(said(&unkept));
    }
    if !scripts.is_empty() {
        let names = file_questions::names(&scripts).join(", ");
        words.push(format!("there is no room to keep the unsaved scripts, so nothing was closed ({names})"));
    }
    app.status_failed = true;
    app.status = words.join("; ");
    file_questions::ask_typed(app, command, of, unkept, scripts);
    true
}

/// Throws `texts` away. Their fields start over with what the documents have.
pub(super) fn throw(app: &mut GlyphCraftApp, texts: &[Unkept]) {
    for text in texts {
        match &text.of {
            Of::File(file) => app.view.typed_files.throw(text.document, file),
            Of::Entry(id) => discard(app, *id),
        }
    }
    app.view_changed();
}
