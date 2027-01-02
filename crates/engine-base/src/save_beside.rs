//! Saving on a thread of its own, for a window that goes on meanwhile. A save can take many seconds for a font with thousands
//! of glyphs.
//!
//! [`Session::begin_save`] copies what a save needs of the session: fonts are shared, so that takes no time.
//! [`SaveBeside::run`] asks what a person has to be asked first (`file.questions`) and saves the copy with the command itself,
//! so the file is the one the command writes. [`Session::end_save`] then gives the document what the save made of the copy.
//!
//! A document can be changed while it is saved to its own file: it then has unsaved changes, and an undo back to the font that
//! was saved leaves none. A save that changes more of a document (another file or format, included files) needs it
//! unchanged at the end; a host keeps people from changing it before that.

use std::sync::Arc;

use glyphcraft_model::Font;
use serde_json::{Value, json};

use crate::glyph_renames::reversed;
use crate::recovery::{Copied, Saving};
use crate::saved_steps::{Home, MadeBySave};
use crate::{DocState, EngineError, HistoryEntry, Result, Session};

/// A save under way: hand it to another thread and [`run`](SaveBeside::run) it there.
pub struct SaveBeside {
    /// Holds a copy of the document alone.
    session: Session,
    /// The document when the save began.
    before: DocState,
    command: String,
    params: Value,
    saving: Saving,
}

/// A save that has ended.
pub struct SaveEnded {
    after: Option<DocState>,
    before: DocState,
    command: String,
    params: Value,
    result: Result<Value>,
    /// The copy of the document that was made before files changed.
    copied: Option<Copied>,
    _saving: Saving,
}

/// What came of running a save.
pub enum SaveRun {
    /// Nothing is written yet: a person has to answer these questions of `file.questions` first.
    Asks(Vec<Value>),
    Ended(Box<SaveEnded>),
}

impl SaveBeside {
    pub fn run(mut self) -> SaveRun {
        let asked = self.session.query("file.questions", &json!({"command": self.command, "params": self.params}));
        // What can't be asked about, the command itself refuses with a reason.
        let questions = asked.ok().and_then(|reply| reply.get("questions").and_then(Value::as_array).cloned()).unwrap_or_default();
        if !questions.is_empty() {
            return SaveRun::Asks(questions);
        }
        let result = self.session.execute(&self.command, &self.params);
        let copied = self.session.recovery_lent(self.before.id);
        let after = self.session.docs.pop();
        let SaveBeside { before, command, params, saving, .. } = self;
        SaveRun::Ended(Box::new(SaveEnded { after, before, command, params, result, copied, _saving: saving }))
    }
}

impl Session {
    /// Begins to save the active document with `command` (`file.save` or `file.saveAs`). `None` where only the session itself
    /// can save it: a format module reads its file, or something is being changed.
    pub fn begin_save(&mut self, command: &str, params: &Value) -> Option<SaveBeside> {
        let doc = self.active()?.clone();
        if !self.can_end_save() || doc.ext::<crate::OpenedThrough>().is_some() {
            return None;
        }
        let mut session = self.without_documents();
        session.versions_dir = self.versions_dir.clone();
        session.always_versions = self.always_versions;
        session.assets.cache = Arc::clone(&self.assets.cache);
        session.assets.memory = self.assets.memory.clone();
        let saving = self.recovery_lend(&mut session, doc.id);
        session.docs.push(doc.clone());
        session.active = Some(0);
        Some(SaveBeside { session, before: doc, command: command.to_owned(), params: params.clone(), saving })
    }

    /// Whether [`Session::end_save`] can be called now: not in the middle of a drag, a batch or a dialog.
    pub fn can_end_save(&self) -> bool {
        self.depth == 0 && self.batch.is_none() && self.interaction.is_none() && self.dialog_in_the_way().is_none()
    }

    /// Takes over what a save made of the document. Gives the reply of the command, or why it failed.
    pub fn end_save(&mut self, ended: SaveEnded) -> Result<Value> {
        let SaveEnded { after, before, command, params, result, copied, _saving } = ended;
        self.recovery_returned(before.id, copied);
        let fonts: Vec<(u64, Arc<Font>)> = self.docs.iter().map(|doc| (doc.id, doc.font.clone())).collect();
        let result = match (self.docs.iter_mut().find(|doc| doc.id == before.id), after) {
            (Some(doc), Some(after)) => take(doc, &before, after, params.as_object().is_none_or(|params| params.is_empty()), result),
            // The document was closed meanwhile.
            _ => result,
        };
        if let Some(path) = result.as_ref().ok().and_then(|reply| reply.get("path")).and_then(Value::as_str)
            && let Err(e) = self.settings.remember_document(std::path::Path::new(path))
        {
            ::log::warn!("recent documents: {e}");
        }
        self.log_command(&command, result.as_ref().map(drop).map_err(ToString::to_string), &fonts);
        result
    }
}

/// Gives `doc` what a save made of `before`. `plain`: it was saved to its own file, and nothing else was asked of the save.
fn take(doc: &mut DocState, before: &DocState, after: DocState, plain: bool, result: Result<Value>) -> Result<Value> {
    // What the save noted about files counts also when it failed: some of them may be new.
    let own = doc.exts.clone();
    doc.exts.take_changes(&before.exts, &after.exts);
    let reply = result?;
    let unchanged = doc.revision == before.revision
        && Arc::ptr_eq(&doc.font, &before.font)
        && doc.history.undo.len() == before.history.undo.len()
        && doc.history.redo.len() == before.history.redo.len();
    if unchanged {
        *doc = DocState { exts: doc.exts.clone(), glyph_data: doc.glyph_data.clone(), filter_files: Arc::clone(&doc.filter_files), ..after };
        return Ok(reply);
    }
    if !plain || doc.path != after.path {
        // The document stays with its own file, and the pictures in the other one are not those of its saved font.
        doc.exts.take_back::<crate::scan_view::Whole>(&own);
        let why = "the font was changed while it was saved: the file is written, but holds the font as it was before; save again";
        return Err(EngineError::Input(why.into()));
    }
    // The steps taken back and made since the save began, for the renames since the saved font.
    let made = |steps: &[HistoryEntry]| steps.iter().map(|step| (step.step, Arc::clone(&step.renames))).collect::<Vec<_>>();
    let (old, new) = (made(&before.history.undo), made(&doc.history.undo));
    // The oldest steps may have been given up since.
    let given_up = doc.history.dropped.saturating_sub(before.history.dropped).min(old.len());
    let old = old.get(given_up..).unwrap_or_default();
    let same = old.iter().zip(&new).take_while(|(old, new)| old.0 == new.0 && Arc::ptr_eq(&old.1, &new.1)).count();
    doc.ids.go_on_past(&after.font, &doc.font);
    doc.set_saved(Arc::clone(&after.saved));
    for (_, renames) in old.iter().skip(same).rev() {
        doc.note_renames(&reversed(renames));
    }
    for (_, renames) in new.iter().skip(same) {
        doc.note_renames(renames);
    }
    // The font that was saved is unchanged again after an undo back to it.
    let home = Home { path: doc.image_base(), ufo: glyphcraft_model::is_ufo_family(doc.file_format()) };
    let made = MadeBySave::new(Arc::clone(&before.font), Arc::clone(&after.font), home.clone(), home.clone());
    let font = made.on(&doc.font, home.path.as_deref());
    match font.filter(|_| doc.history.take_save(&made)) {
        Some(font) => doc.font = font,
        None => {
            let steps = doc.history.undo.iter_mut().chain(&mut doc.history.redo).map(|step| &mut step.font);
            for font in steps.chain([&mut doc.font]).filter(|font| Arc::ptr_eq(font, &before.font)) {
                *font = Arc::clone(&after.font);
            }
        }
    }
    doc.stamp = after.stamp;
    doc.recovered = after.recovered;
    Ok(reply)
}
