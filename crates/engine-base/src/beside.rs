//! A command on a thread of its own, for a window that goes on meanwhile. Auto Kern takes seconds for a font with thousands of
//! glyphs.
//!
//! [`Session::begin_beside`] copies the active document; fonts are shared, so that takes no time. [`Beside::run`] runs commands
//! on the copy. [`Session::end_beside`] gives the document the state they made of the copy, with their steps of Undo, or leaves
//! it as it is when they failed or were stopped ([`crate::work`]).
//!
//! In between the document is away: it can be read, but every command and every edit that would change, save or close it fails
//! with [`AWAY`] and changes nothing. Other documents are free. Its tabs and view can change; they stay as they are then.
//!
//! Work that changes no document takes nothing away: it gets a copy of the whole session ([`Session::aside`]).

use std::collections::BTreeSet;
use std::sync::Arc;

use glyphcraft_model::{Font, side_group};
use serde_json::Value;

use crate::cmd::CommandSpec;
use crate::font_changes::FontChange;
use crate::macros::Recording;
use crate::{DocState, EngineError, Result, Session, cmd, doc_ref, extensions, guard, work};

/// Why a document can't be changed while a command works on a copy of it.
pub const AWAY: &str = "a command is running on this font: it can be changed when that is done";

/// Commands that write no file and would still take the document from under the one that runs.
const KEPT_OFF: [&str; 6] = ["file.close", "file.revertToSaved", "file.revertTo", "edit.undo", "edit.redo", "edit.clearHistory"];

/// A copy of a document for a command: hand it to another thread and [`run`](Beside::run) it there.
pub struct Beside {
    /// Holds the copy alone.
    session: Session,
    before: DocState,
    command: &'static str,
}

/// A command that has ended on a copy.
pub struct BesideEnded {
    before: DocState,
    after: Option<DocState>,
    command: &'static str,
    /// The commands that ran, with their parameters.
    ran: Vec<(String, Value)>,
    result: Result<Value>,
}

impl Beside {
    /// The document it is a copy of.
    pub fn document(&self) -> u64 {
        self.before.id
    }

    /// Runs `f` on the copy. What it made counts only as a whole: an error, a panic or a stop before the end gives it up.
    /// `several`: `f` runs more than one command, so that none of them alone says how far the work is or that it is done.
    pub fn run(mut self, several: bool, f: impl FnOnce(&mut Session) -> Result<Value>) -> BesideEnded {
        let level = several.then(work::enter);
        let result = guard::catch_panic_in(self.command, || f(&mut self.session))
            .unwrap_or_else(|panic| Err(EngineError::Internal(format!("`{}` failed unexpectedly: {panic}", self.command))));
        drop(level);
        let result = work::or_cancelled(result).and_then(|reply| work::seal().map(|()| reply));
        let id = self.before.id;
        BesideEnded {
            before: self.before,
            after: self.session.docs.into_iter().find(|doc| doc.id == id),
            command: self.command,
            ran: std::mem::take(&mut self.session.journal),
            result,
        }
    }
}

impl BesideEnded {
    pub fn document(&self) -> u64 {
        self.before.id
    }
}

impl Session {
    /// Takes the active document away for `command`. Fails in the middle of a command, a drag or a dialog, and while another
    /// command has the document.
    pub fn begin_beside(&mut self, command: &'static str) -> Result<Beside> {
        let doc = self.doc()?.clone();
        self.not_away(doc.id)?;
        if self.depth > 0 || self.batch.is_some() {
            return Err(EngineError::Internal(format!("`{command}` cannot run beside a command it is part of")));
        }
        if self.interaction.as_ref().is_some_and(|it| it.doc == doc.id) || self.dialog_in_the_way().is_some() {
            return Err(EngineError::Interaction("an interaction is running: commit or cancel it first".into()));
        }
        let mut session = self.for_another_thread();
        session.docs.push(doc.clone());
        session.active = Some(0);
        self.away.push(doc.id);
        Ok(Beside { session, before: doc, command })
    }

    /// A session without documents for the work of this one on another thread.
    fn for_another_thread(&self) -> Session {
        let mut session = self.without_documents();
        session.assets.cache = Arc::clone(&self.assets.cache);
        session.assets.memory = self.assets.memory.clone();
        session.assets.looks = crate::kept_files::KeptLooks::telling(self.assets.looks.written());
        session.assets.facts = Arc::clone(&self.assets.facts);
        session.export_outside = self.export_outside;
        session.view_switches = self.view_switches;
        session.tool_state = self.tool_state.clone();
        session.working.clone_from(&self.working);
        session.through.clone_from(&self.through);
        session.undo_budget = self.undo_budget;
        // Filters can be modules.
        session.extensions.registry = self.extensions.registry.clone();
        session.extensions.safe_mode = self.extensions.safe_mode;
        session
    }

    /// Lets `copy` record what it runs for the macro that is being recorded here ([`Session::end_recorded`]).
    fn lend_recording(&self, copy: &mut Session, lend: fn(&Recording) -> Recording) {
        copy.extensions.recording = self.extensions.recording.as_ref().map(lend);
        copy.extensions.choice.clone_from(&self.extensions.choice);
    }

    /// Takes what `copy` recorded.
    fn end_recorded(&mut self, copy: &mut Session) {
        if let (Some(here), Some(lent)) = (&mut self.extensions.recording, copy.extensions.recording.take()) {
            here.take_back(lent);
            if let Some(left_out) = copy.extensions.take_left_out() {
                self.events.error(&left_out);
            }
        }
    }

    /// A copy with all documents as they are now, for what changes none of them, such as an export: this session goes on
    /// meanwhile, and its documents can be changed. Fails in the middle of a command, a drag or a dialog. Hand what it did to
    /// [`Session::end_aside`].
    pub fn aside(&self) -> Result<Session> {
        if self.depth > 0 || self.batch.is_some() {
            return Err(EngineError::Internal("a copy of the session was asked for in the middle of a command".into()));
        }
        if self.interaction.is_some() || self.dialog_in_the_way().is_some() {
            return Err(EngineError::Interaction("an interaction is running: commit or cancel it first".into()));
        }
        let mut session = self.for_another_thread();
        session.docs.clone_from(&self.docs);
        session.active = self.active;
        // A command works on these: here they are as they were before it.
        session.away.clone_from(&self.away);
        self.lend_recording(&mut session, Recording::lend);
        Ok(session)
    }

    /// Takes over what the work on a copy ([`Session::aside`]) leaves besides its files: its lines in the log and, when it was
    /// `done`, its steps in the macro that is being recorded and the fonts of the last export. What it changed in the documents goes
    /// with it.
    pub fn end_aside(&mut self, copy: &mut Session, done: bool) {
        self.end_log(copy, &self.fonts_now());
        if !done {
            return;
        }
        self.end_recorded(copy);
        for (command, params) in std::mem::take(&mut copy.journal) {
            self.keep_in_journal(&command, &params);
        }
        if copy.slot::<cmd::text_preview_fonts::LastExport>().is_some_and(|last| !last.files.is_empty()) {
            *self.slot_mut::<cmd::text_preview_fonts::LastExport>() = std::mem::take(copy.slot_mut::<cmd::text_preview_fonts::LastExport>());
        }
    }

    /// A session without documents, to open a font in on another thread while this one goes on. Hand it to
    /// [`Session::end_opening`].
    pub fn for_opening(&self) -> Session {
        let mut session = self.for_another_thread();
        // It becomes the active font when it is taken over: the steps before that are for another one.
        self.lend_recording(&mut session, Recording::lend_for_later);
        session
    }

    /// Takes over the font that was opened in `copy` ([`Session::for_opening`]), as the active document, and gives its number.
    /// `None`: none was opened, and only the lines of the log are taken. Not to be called where [`Session::can_end_beside`] says no,
    /// nor during an interaction.
    pub fn end_opening(&mut self, mut copy: Session) -> Option<u64> {
        let fonts = self.fonts_now();
        let Some(mut doc) = copy.active.take().filter(|at| *at < copy.docs.len()).map(|at| copy.docs.swap_remove(at)) else {
            self.end_log(&copy, &fonts);
            return None;
        };
        self.observe_events();
        let old = doc.id;
        self.next_id = self.next_id.saturating_add(1);
        doc.id = self.next_id;
        if let Some(props) = copy.props.remove(&old) {
            self.props.insert(doc.id, props);
        }
        if let Some(path) = doc.path.as_deref()
            && let Err(e) = self.settings.remember_document(path)
        {
            log::warn!("recent documents: {e}");
        }
        self.docs.push(doc);
        self.active = Some(self.docs.len().saturating_sub(1));
        // The files beside the font.
        self.glyph_data_revision = self.glyph_data_revision.wrapping_add(1);
        self.end_log(&copy, &fonts);
        self.end_recorded(&mut copy);
        for (command, params) in std::mem::take(&mut copy.journal) {
            self.keep_in_journal(&command, &params);
        }
        Some(self.next_id)
    }

    /// Takes the lines of the log of `copy`.
    fn end_log(&mut self, copy: &Session, fonts: &[(u64, Arc<Font>)]) {
        for (command, error) in self.extensions.log.take_over(&copy.extensions.log) {
            // Questions are in the log alone.
            if cmd::registry::find(&command).is_none_or(|spec| spec.journal) {
                self.log_command(&command, error.map_or(Ok(()), Err), fonts);
            }
        }
    }

    fn fonts_now(&self) -> Vec<(u64, Arc<Font>)> {
        self.docs.iter().map(|doc| (doc.id, Arc::clone(&doc.font))).collect()
    }

    /// Whether a command works on a copy of the document `id`.
    pub fn is_away(&self, id: u64) -> bool {
        self.away.contains(&id)
    }

    /// Whether [`Session::end_beside`] can be called now: not in the middle of a command.
    pub fn can_end_beside(&self) -> bool {
        self.depth == 0 && self.batch.is_none()
    }

    /// Refuses changes of the document `id` as while a command works on a copy of it, until [`Session::forget_beside`]: a host learns
    /// what work is about by what is refused of it.
    pub fn keep_away(&mut self, id: u64) {
        if !self.is_away(id) {
            self.away.push(id);
        }
    }

    /// The command on the copy of the document `id` left no result: the document stays as it is and can be changed again.
    pub fn forget_beside(&mut self, id: u64) {
        self.away.retain(|away| *away != id);
    }

    /// Gives the document what a command made of its copy. Gives the reply of the command, or why nothing was changed: a document
    /// that is not the one the command began with any more keeps what it has, and the command counts as stopped.
    pub fn end_beside(&mut self, ended: BesideEnded) -> Result<Value> {
        let BesideEnded { before, after, command, ran, result } = ended;
        self.forget_beside(before.id);
        let fonts: Vec<(u64, Arc<Font>)> = self.docs.iter().map(|doc| (doc.id, Arc::clone(&doc.font))).collect();
        let taken = result.and_then(|reply| {
            let doc = self.docs.iter_mut().find(|doc| doc.id == before.id).ok_or(EngineError::NoDocument)?;
            if !same_state(doc, &before) || !Arc::ptr_eq(&doc.saved, &before.saved) {
                log::error!("`{command}`: the font was changed while it ran; its result is dropped");
                return Err(EngineError::Cancelled);
            }
            let mut after = after.ok_or(EngineError::NoDocument)?;
            doc.exts.take_changes(&before.exts, &after.exts);
            std::mem::swap(&mut after.exts, &mut doc.exts);
            if Arc::ptr_eq(&after.filter_files, &before.filter_files) {
                after.filter_files = Arc::clone(&doc.filter_files);
            }
            after.glyph_data = doc.glyph_data.clone();
            (after.title, after.stamp, after.recovered) = (doc.title.clone(), doc.stamp.clone(), doc.recovered);
            let steps = doc.last_step_change();
            *doc = after;
            if !Arc::ptr_eq(&doc.font, &before.font) {
                let mut renames = crate::glyph_renames::GlyphRenames::default();
                // The numbers of the steps grow along the list.
                let last = before.history.undo.last().map_or(0, |step| step.step);
                doc.history.undo.iter().filter(|step| step.step > last).for_each(|step| renames.add(&step.renames));
                self.font_changes.note(FontChange::made(doc, Arc::clone(&before.font), renames.pairs(), steps));
            }
            Ok(reply)
        });
        self.follow_instructions();
        if let Err(e) = &taken {
            self.log_command(command, Err(e.to_string()), &fonts);
            return taken;
        }
        let several = ran.len() > 1;
        for (id, params) in &ran {
            self.tell_ran(&before, id, params, several);
            self.log_command(id, Ok(()), &fonts);
        }
        if several {
            self.extensions.after_batch(&self.docs);
        }
        taken
    }

    /// Enters a command that ran on a copy into the journal, the command log and the macro that is being recorded.
    fn tell_ran(&mut self, before: &DocState, command: &str, params: &Value, in_batch: bool) {
        let marked = cmd::macro_chosen::mark(&before.font, &self.extensions, command, params);
        let marked = marked.map(|marked| doc_ref::lasting(&self.docs, command, &marked).into_owned());
        let named = doc_ref::lasting(&self.docs, command, params);
        let window = self.host_steps.is_some();
        let run = extensions::Ran { command, params: &named, docs: &self.docs, marked, journal: true, elsewhere: false, window, in_batch };
        if let Some(left_out) = self.extensions.after_command(run, &Ok(Value::Null)) {
            self.events.error(&left_out);
        }
        self.keep_in_journal(command, params);
    }

    /// Refuses while a command works on a copy of the document `id`.
    pub(crate) fn not_away(&mut self, id: u64) -> Result<()> {
        if !self.is_away(id) {
            return Ok(());
        }
        self.refused_away = self.refused_away.wrapping_add(1);
        Err(EngineError::Interaction(AWAY.into()))
    }

    /// Counts what was refused because a command works on a copy of the document: a host compares it to tell that from
    /// another failure.
    pub fn refused_away(&self) -> u64 {
        self.refused_away
    }

    /// Keeps what a refused command was about.
    pub(crate) fn note_refused(&mut self, command: &str, params: &Value) {
        self.refused_about.add(command, params);
    }

    /// Counts the commands that were refused because an interaction runs, as [`Session::refused_away`] does for the other reason.
    pub fn refused_held(&self) -> u64 {
        self.refused_held
    }

    /// What those commands were about that were refused as [`Session::refused_away`] and [`Session::refused_held`] count, since the
    /// last call. Work that stops at the first refusal says nothing of its later commands.
    pub fn take_refused_about(&mut self) -> About {
        std::mem::take(&mut self.refused_about)
    }

    /// Refuses `spec` before it starts where it would save, close or take back a document that is away.
    pub(crate) fn keep_off(&mut self, spec: &CommandSpec, params: &Value) -> Result<()> {
        if self.away.is_empty() || !spec.journal || !(spec.writes_files || KEPT_OFF.contains(&spec.id)) {
            return Ok(());
        }
        let named = params.get("document").and_then(Value::as_u64).filter(|id| self.position_of(*id).is_some());
        match named.or_else(|| self.active().map(|doc| doc.id)) {
            Some(id) => self.not_away(id),
            None => Ok(()),
        }
    }

    /// Refuses what a command did to a document that is away, by whatever way; `before` is the documents as they were.
    pub(crate) fn left_alone(&mut self, before: &[DocState]) -> Result<()> {
        let touched = before.iter().filter(|old| self.is_away(old.id)).find(|old| {
            let now = self.docs.iter().find(|doc| doc.id == old.id);
            now.is_none_or(|now| !same_state(now, old))
        });
        match touched.map(|old| old.id) {
            Some(id) => self.not_away(id),
            None => Ok(()),
        }
    }
}

/// How deep [`About::of`] looks into steps of steps.
const STEPS_DEEP: usize = 4;

/// Ends of the names of commands that give a thing another name or another place in its list, and those that do so to the lists
/// of a font ([`About::comes_last`]).
const DISPLACE: [&str; 2] = ["rename", "reorder"];
const DISPLACE_IN_FONT: [&str; 4] = ["add", "insert", "duplicate", "remove"];

fn displaces(command: &str) -> bool {
    let verb = command.rsplit('.').next().unwrap_or(command);
    let is_any = |verbs: &[&str]| verbs.iter().any(|one| verb.starts_with(one));
    is_any(&DISPLACE) || (command.starts_with("font.") && is_any(&DISPLACE_IN_FONT))
}

/// What a change is about: when something else changed the same meanwhile, the change was meant for what isn't there any more.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct About {
    glyphs: BTreeSet<String>,
    /// Kerning pairs: the two sides as commands name them, and the master, if it is about one.
    pairs: BTreeSet<(String, String, Option<String>)>,
    last: bool,
}

impl About {
    pub fn glyphs<S: Into<String>>(names: impl IntoIterator<Item = S>) -> About {
        About { glyphs: names.into_iter().map(Into::into).collect(), ..About::default() }
    }

    /// What a command and its parameters say, those of its steps too. Only the keys that always stand for glyphs count: a `name` can
    /// be that of a feature, a layer or an anchor.
    pub fn of(command: &str, params: &Value) -> About {
        let mut about = About::default();
        about.add(command, params);
        about
    }

    /// For what is about the outcome of a change that is about `before`, and nothing else.
    pub fn following(before: &About) -> About {
        About { last: before.last, ..About::default() }
    }

    /// Whether the change gives something another name or place. Of several changes that were all asked for while one saw the old
    /// names it is done last, as the others go by those.
    pub fn comes_last(&self) -> bool {
        self.last
    }

    pub fn is_empty(&self) -> bool {
        self.glyphs.is_empty() && self.pairs.is_empty()
    }

    pub fn append(&mut self, mut other: About) {
        self.glyphs.append(&mut other.glyphs);
        self.pairs.append(&mut other.pairs);
        self.last |= other.last;
    }

    fn add(&mut self, command: &str, params: &Value) {
        self.add_in(command, params, STEPS_DEEP);
    }

    fn add_in(&mut self, command: &str, params: &Value, deep: usize) {
        self.last |= displaces(command);
        let of = |key: &str| params.get(key).and_then(Value::as_array).into_iter().flatten();
        let text = |value: &Value, key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
        self.glyphs.extend(text(params, "glyph"));
        self.glyphs.extend(of("glyphs").filter_map(Value::as_str).map(str::to_owned));
        let master = text(params, "master");
        let pair = |value: &Value| Some((text(value, "left")?, text(value, "right")?, master.clone()));
        self.pairs.extend(std::iter::once(params).chain(of("pairs")).filter_map(pair));
        if let Some(deeper) = deep.checked_sub(1) {
            for step in of("steps") {
                let command = step.get("command").and_then(Value::as_str).unwrap_or_default();
                self.add_in(command, step.get("params").unwrap_or(&Value::Null), deeper);
            }
        }
    }

    /// The first of it that `after` has otherwise than `before`, by its name.
    pub fn changed(&self, before: &Font, after: &Font) -> Option<String> {
        let same = |name: &&String| match (before.glyph(name), after.glyph(name)) {
            (Some(old), Some(new)) => Arc::ptr_eq(old, new),
            (None, None) => true,
            _ => false,
        };
        if let Some(name) = self.glyphs.iter().find(|name| !same(name)) {
            return Some(name.clone());
        }
        if Arc::ptr_eq(&before.kerning, &after.kerning) {
            return None;
        }
        let same = |(left, right, master): &&(String, String, Option<String>)| {
            kerned(before, left, right, master.as_deref()) == kerned(after, left, right, master.as_deref())
        };
        self.pairs.iter().find(|pair| !same(pair)).map(|(left, right, _)| format!("{left} {right}"))
    }
}

/// The values a pair has in the tables of the font, by the direction and the master.
fn kerned<'a>(font: &'a Font, left: &str, right: &str, master: Option<&str>) -> Vec<(usize, &'a str, f64)> {
    let mut out = Vec::new();
    for (at, table) in [&font.kerning.ltr, &font.kerning.rtl, &font.kerning.vertical].into_iter().enumerate() {
        for of in table.0.iter().filter(|of| master.is_none_or(|master| of.master == master)) {
            for first in of.firsts.iter().filter(|first| is_side(&first.first, left)) {
                let values = first.seconds.iter().filter(|(second, _)| is_side(second, right));
                out.extend(values.map(|(_, value)| (at, of.master.as_str(), *value)));
            }
        }
    }
    out
}

/// Whether the side a font stores is the one a command calls `name`, which is `@A` for a group.
fn is_side(stored: &str, name: &str) -> bool {
    stored == name || name.strip_prefix('@').is_some_and(|group| side_group(stored) == Some(group))
}

/// Whether `now` has the font, the steps and the included files that `old` has.
fn same_state(now: &DocState, old: &DocState) -> bool {
    Arc::ptr_eq(&now.font, &old.font)
        && now.revision == old.revision
        && now.history.undo.len() == old.history.undo.len()
        && now.history.redo.len() == old.history.redo.len()
        && now.path == old.path
        && now.changed_includes() == old.changed_includes()
}
