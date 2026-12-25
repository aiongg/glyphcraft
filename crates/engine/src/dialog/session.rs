//! The open dialog: `dialog.open`, `dialog.set`, `dialog.tab`, `dialog.confirm` and `dialog.cancel` (`crate::cmd::dialog`
//! reads their parameters).
//!
//! One dialog is open at a time, on the document that was active when it opened. A [`Mode::Preview`] dialog holds the
//! session's interaction: every value set previews the command on the font as it was when the dialog opened, confirming
//! keeps the last preview as one undo step, and cancelling puts back that very font. A [`Mode::RunOnOk`] dialog holds
//! no interaction and runs its command when it is confirmed.
//!
//! The dialog owns its interaction. [`Session::begin`], [`Session::preview`] and [`Session::commit`] are refused while
//! a dialog is open, and [`Session::cancel`] closes the dialog too, so a host that cancels what a lost client left
//! running needs to know nothing about dialogs.
//!
//! These commands run outside [`Session::execute`]'s own bookkeeping, because an interaction cannot begin inside a
//! command: the previews and the run of OK are top-level commands, with the file checks, the journal and the events
//! those have.

use std::collections::HashMap;

use serde_json::{Map, Value, json};

use super::form::{self, Built, FieldErrors, ShownTab};
use super::spec::{DialogSpec, Fields, Mode};
use crate::file_access::Reader;
use crate::{EngineError, Result, Session, changes, extensions, guard, work};

/// Most dialogs whose last values are kept.
const MAX_REMEMBERED: usize = 256;

/// The key of [`OpenDialog::saved`] that holds the values of the tab shown last, for a tab shown for the first time.
const CARRY: &str = "";

/// The dialog state of a session.
#[derive(Default)]
pub(crate) struct Dialogs {
    open: Option<OpenDialog>,
    /// Counts the dialogs opened: the number of the newest.
    opened: u64,
    /// The values of each filter dialog's last OK, by dialog id: it opens with them again.
    remembered: HashMap<String, Map<String, Value>>,
}

/// A dialog that is open.
struct OpenDialog {
    /// Who gave it its values, which can name files. The person works on any dialog, a confined request on its own.
    reader: Reader,
    /// The number its client names it by.
    number: u64,
    /// The document it acts on.
    doc: u64,
    built: Built,
    /// More sets of targets, when the command runs once for each.
    also: Vec<Map<String, Value>>,
    /// The current master it was opened with.
    master: Option<String>,
    /// The values of the tabs shown before, by the tab's dialog id.
    saved: Map<String, Value>,
    /// Why OK has nothing to run: values that do not fit together, or the message of the preview that failed.
    errors: FieldErrors,
    /// The preview on screen is the one of the present values.
    shown: bool,
}

/// What `dialog.open` opens.
pub(crate) struct Opening {
    pub(crate) spec: DialogSpec,
    pub(crate) tabs: Option<ShownTab>,
    pub(crate) given: Map<String, Value>,
    pub(crate) master: Option<String>,
    pub(crate) also: Vec<Map<String, Value>>,
}

/// The reply of a confirmed dialog, and the question its result asks.
type Confirmed = (Map<String, Value>, Option<(DialogSpec, Map<String, Value>)>);

fn bad(command: &str, message: impl Into<String>) -> EngineError {
    EngineError::BadParams { command: command.into(), message: message.into() }
}

fn no_dialog(number: u64) -> EngineError {
    EngineError::Interaction(format!("no dialog with session {number} is open"))
}

fn errors_json(errors: &FieldErrors) -> Value {
    Value::Array(errors.iter().map(|(key, text)| json!({"key": key, "text": text})).collect())
}

/// The command and parameters of a `{command, params}` object.
fn run_in(value: &Value) -> Result<(String, Value)> {
    let command = value.get("command").and_then(Value::as_str);
    let command = command.ok_or_else(|| EngineError::Internal("a dialog's run names no command".into()))?;
    Ok((command.to_string(), value.get("params").cloned().unwrap_or(Value::Null)))
}

impl OpenDialog {
    fn previews(&self) -> bool {
        self.built.spec.mode == Mode::Preview
    }

    /// The `dialog.describe` reply with the session's number, the errors and what the preview changed.
    fn describe(&self, preview: Option<Value>) -> Value {
        let mut out = self.built.describe();
        if let Some(m) = out.as_object_mut() {
            m.insert("session".into(), json!(self.number));
            m.insert("errors".into(), errors_json(&self.errors));
            if let Some(changes) = preview {
                m.insert("preview".into(), changes);
            }
        }
        out
    }

    /// The `dialog.set` reply.
    fn values(&self, errors: &FieldErrors, preview: Option<Value>) -> Value {
        let mut out = Map::new();
        out.insert("values".into(), Value::Object(self.built.values.clone()));
        out.insert("errors".into(), errors_json(errors));
        if let Some(changes) = preview {
            out.insert("preview".into(), changes);
        }
        Value::Object(out)
    }
}

impl Session {
    /// The open dialog; `None` when its document has closed under it.
    fn open_dialog(&self) -> Option<&OpenDialog> {
        self.slot::<Dialogs>()?.open.as_ref().filter(|d| self.position_of(d.doc).is_some())
    }

    /// `{session, id, title, document}` of the open dialog: the number `dialog.set` and its siblings take, the
    /// dialog's id and title, and the id of the document it acts on.
    pub fn dialog_state(&self) -> Option<Value> {
        self.open_dialog().map(|d| json!({"session": d.number, "id": d.built.id, "title": d.built.title, "document": d.doc}))
    }

    /// What an interaction or an editing command waits for while a dialog is open.
    pub(crate) fn dialog_in_the_way(&self) -> Option<String> {
        self.open_dialog().map(|d| format!("the dialog `{}` is open (session {}): confirm or cancel it first", d.built.title, d.number))
    }

    /// Forgets the open dialog. True when it was one whose document is still open.
    pub(crate) fn forget_dialog(&mut self) -> bool {
        let live = self.open_dialog().is_some();
        if self.slot::<Dialogs>().is_some_and(|d| d.open.is_some()) {
            self.slot_mut::<Dialogs>().open = None;
        }
        live
    }

    /// Runs `f`, which only reads, as a query named `id` runs: what it runs are steps of a command, and a panic is an
    /// error. While an interaction runs, `f` reads the font the interaction began from.
    fn reading<T>(&mut self, id: &str, f: impl FnOnce(&mut Session) -> Result<T>) -> Result<T> {
        work::check()?;
        let began = self.interaction.as_ref().map(|it| (it.doc, it.before.clone(), it.revision));
        let shown = began.and_then(|(id, before, revision)| {
            let i = self.position_of(id)?;
            let doc = self.docs.get_mut(i)?;
            Some((i, std::mem::replace(&mut doc.font, before), std::mem::replace(&mut doc.revision, revision)))
        });
        let level = work::enter();
        let modules = extensions::ModuleScope::enter(&self.extensions);
        self.depth = 1;
        let out = guard::catch_panic_in(id, || f(self));
        self.depth = 0;
        drop((modules, level));
        if let Some((i, font, revision)) = shown
            && let Some(doc) = self.docs.get_mut(i)
        {
            (doc.font, doc.revision) = (font, revision);
        }
        out.unwrap_or_else(|panic| Err(EngineError::Internal(format!("`{id}` failed unexpectedly: {panic}"))))
    }

    /// `opening` built and its values checked, as dialog `number` of document `doc`. `saved`: the values of the tabs
    /// shown before.
    fn make_dialog(&mut self, id: &str, number: u64, doc: u64, opening: Opening, saved: Map<String, Value>) -> Result<OpenDialog> {
        let Opening { spec, tabs, given, master, also } = opening;
        if !spec.through.is_empty() && !also.is_empty() {
            return Err(bad(id, format!("`also` does not apply: {} takes one set of targets", spec.through)));
        }
        let mut built = self.reading(id, |s| form::build(s, spec, tabs, &given, master.as_deref()).map_err(|e| bad(id, e)))?;
        let last = self.slot::<Dialogs>().and_then(|d| d.remembered.get(&built.id)).filter(|_| matches!(spec.fields, Fields::Filter));
        let earlier = saved.get(&built.id).or_else(|| saved.get(CARRY)).and_then(Value::as_object);
        for values in [last, earlier].into_iter().flatten() {
            for f in &built.fields {
                if given.get(&f.key).is_some_and(|v| !v.is_null()) {
                    continue;
                }
                if let Some(v) = values.get(&f.key).and_then(|v| f.check(v).ok()) {
                    built.values.insert(f.key.clone(), v);
                }
            }
        }
        let mut d = OpenDialog { reader: Reader::here(), number, doc, built, also, master, saved, errors: Vec::new(), shown: false };
        self.settle(id, &mut d, &Map::new(), None)?;
        if d.built.needs_targets() {
            return Err(bad(id, format!("{}: select a glyph first", d.built.title)));
        }
        Ok(d)
    }

    /// Takes `changes` into the dialog's values and checks them all.
    fn settle(&mut self, id: &str, d: &mut OpenDialog, changes: &Map<String, Value>, changed: Option<&str>) -> Result<()> {
        d.shown = false;
        d.errors = self.reading(id, |s| Ok(d.built.apply(s, changes, changed)))?;
        Ok(())
    }

    /// The command OK runs. A dialog that names a planning query ([`DialogSpec::through`]) runs what that query replies.
    fn dialog_run(&mut self, id: &str, d: &OpenDialog) -> Result<(String, Value)> {
        let (command, params) = run_in(&d.built.run(&d.also))?;
        if d.built.spec.through.is_empty() {
            return Ok((command, params));
        }
        let plan = self.reading(id, |s| s.query(&command, &params))?;
        run_in(&plan)
    }

    /// Previews the dialog's values → what they change against the font the dialog opened on; `None` when nothing was
    /// previewed. A command that fails leaves the preview before it on screen and its message in the dialog's errors.
    /// The error is a cancelled request's.
    fn preview_dialog(&mut self, id: &str, d: &mut OpenDialog) -> Result<Option<Value>> {
        if !d.previews() || !d.errors.is_empty() {
            return Ok(None);
        }
        let run = self.dialog_run(id, d);
        match run.and_then(|(command, params)| self.preview_now(&command, &params)) {
            Ok(_) => {
                d.shown = true;
                let font = self.active().map(|doc| doc.font.clone());
                let began = self.interaction.as_ref().map(|it| it.before.clone());
                Ok(began.zip(font).map(|(before, font)| changes::between(&before, &font).to_json()))
            }
            Err(EngineError::Cancelled) => Err(EngineError::Cancelled),
            Err(e) => {
                d.errors.push((None, e.to_string()));
                Ok(None)
            }
        }
    }

    /// `dialog.open` → the `dialog.describe` reply with `session`, `errors` and `preview`. A dialog that cannot open
    /// changes nothing.
    pub(crate) fn open_dialog_session(&mut self, id: &str, opening: Opening) -> Result<Value> {
        if let Some(why) = self.dialog_in_the_way() {
            return Err(EngineError::Interaction(why));
        }
        if self.interaction.is_some() || self.batch.is_some() {
            return Err(EngineError::Interaction("an interaction is running: commit or cancel it first".into()));
        }
        let doc = self.doc()?.id;
        let number = self.slot::<Dialogs>().map_or(0, |d| d.opened).saturating_add(1);
        let mut d = self.make_dialog(id, number, doc, opening, Map::new())?;
        if d.previews() {
            self.begin_now(&d.built.title)?;
        }
        let preview = match self.preview_dialog(id, &mut d) {
            Ok(preview) => preview,
            Err(e) => {
                self.cancel_now()?;
                return Err(e);
            }
        };
        let reply = d.describe(preview);
        let dialogs = self.slot_mut::<Dialogs>();
        dialogs.opened = number;
        dialogs.open = Some(d);
        Ok(reply)
    }

    /// Takes the open dialog `number` out to work on it. An error leaves a dialog whose document is open where it is.
    fn take_dialog(&mut self, number: u64) -> Result<OpenDialog> {
        let open = &mut self.slot_mut::<Dialogs>().open;
        if open.as_ref().is_some_and(|d| d.number == number && !d.reader.tells_here()) {
            return Err(EngineError::Interaction("the open dialog is the person's at the computer: they confirm or cancel it".into()));
        }
        let mut d = open.take_if(|d| d.number == number).ok_or_else(|| no_dialog(number))?;
        // What the person does to a request's dialog is not that request's to see.
        d.reader = Reader::here();
        match self.position_of(d.doc) {
            Some(i) if self.active == Some(i) => Ok(d),
            Some(_) => {
                self.slot_mut::<Dialogs>().open = Some(d);
                Err(EngineError::Interaction("the dialog's document is no longer the active one: make it active again, or cancel the dialog".into()))
            }
            None => {
                if self.interaction.as_ref().is_some_and(|it| it.doc == d.doc) {
                    self.cancel_now()?;
                }
                Err(EngineError::Interaction("the dialog's document was closed, and the dialog with it".into()))
            }
        }
    }

    /// Runs `f` on the open dialog `number`, which stays open whatever comes of it.
    fn with_dialog(&mut self, number: u64, f: impl FnOnce(&mut Session, &mut OpenDialog) -> Result<Value>) -> Result<Value> {
        let mut d = self.take_dialog(number)?;
        let out = f(self, &mut d);
        self.slot_mut::<Dialogs>().open = Some(d);
        out
    }

    /// `dialog.set`: gives field `key` the value and previews → `{values, errors, preview?}`. A value the field does
    /// not take leaves the values and the preview as they were.
    pub(crate) fn set_dialog_value(&mut self, id: &str, number: u64, key: &str, value: &Value) -> Result<Value> {
        self.with_dialog(number, |s, d| {
            if let Err(e) = d.built.field(key).and_then(|f| f.check(&d.built.settled(s, key, value)?)) {
                let mut errors = vec![(Some(key.to_string()), e)];
                errors.extend(d.errors.iter().cloned());
                return Ok(d.values(&errors, None));
            }
            let before = (d.built.clone(), d.errors.clone(), d.shown);
            let change = Map::from_iter([(key.to_string(), value.clone())]);
            match s.settle(id, d, &change, Some(key)).and_then(|()| s.preview_dialog(id, d)) {
                Ok(preview) => Ok(d.values(&d.errors, preview)),
                Err(e) => {
                    (d.built, d.errors, d.shown) = before;
                    Err(e)
                }
            }
        })
    }

    /// `dialog.tab`: shows another tab → the `dialog.open` reply. A tab shown before has its values back; one shown
    /// first takes the values of the fields it shares with the tab before it. A tab that cannot open leaves the
    /// present one showing.
    pub(crate) fn show_dialog_tab(&mut self, id: &str, number: u64, tab: &Value) -> Result<Value> {
        self.with_dialog(number, |s, d| {
            let Some((list, active)) = d.built.tabs else { return Err(bad(id, format!("`{}` has no tabs", d.built.title))) };
            let at = form::tab_at(list, &d.built.title, tab).map_err(|e| bad(id, e))?;
            if at == active {
                return Ok(d.describe(None));
            }
            let spec = list.get(at).map(|t| t.dialog).ok_or_else(|| bad(id, "there is no such tab"))?;
            let mut saved = d.saved.clone();
            for key in [d.built.id.as_str(), CARRY] {
                saved.insert(key.into(), Value::Object(d.built.values.clone()));
            }
            let opening = Opening { spec, tabs: Some((list, at)), given: d.built.targets.clone(), master: d.master.clone(), also: d.also.clone() };
            let next = s.make_dialog(id, d.number, d.doc, opening, saved)?;
            if d.previews() {
                s.cancel_now()?;
            }
            *d = next;
            if d.previews() {
                s.begin_now(&d.built.title)?;
            }
            let preview = s.preview_dialog(id, d)?;
            Ok(d.describe(preview))
        })
    }

    /// `dialog.confirm`: OK, or the third button. The last preview becomes one undo step, or the command runs; the
    /// dialog closes and the question the result asks opens. An error keeps the dialog open.
    pub(crate) fn confirm_dialog(&mut self, id: &str, number: u64, button: &str) -> Result<Value> {
        let mut d = self.take_dialog(number)?;
        let (mut reply, next) = match self.run_dialog(id, &mut d, button) {
            Ok(done) => done,
            Err(e) => {
                self.slot_mut::<Dialogs>().open = Some(d);
                return Err(e);
            }
        };
        if matches!(d.built.spec.fields, Fields::Filter) {
            let remembered = &mut self.slot_mut::<Dialogs>().remembered;
            if remembered.len() < MAX_REMEMBERED || remembered.contains_key(&d.built.id) {
                remembered.insert(d.built.id, d.built.values);
            }
        }
        if let Some((spec, given)) = next {
            let opening = Opening { spec, tabs: None, given, master: d.master, also: Vec::new() };
            // The command has run: a question that cannot open is reported beside its result.
            match self.open_dialog_session(id, opening) {
                Ok(open) => reply.insert("next".into(), open),
                Err(e) => reply.insert("nextError".into(), json!(e.to_string())),
            };
        }
        Ok(Value::Object(reply))
    }

    /// What confirming does → the reply, and the question it asks.
    fn run_dialog(&mut self, id: &str, d: &mut OpenDialog, button: &str) -> Result<Confirmed> {
        if let Some((key, value)) = d.built.answer(button).map_err(|e| bad(id, e))?
            && d.built.values.get(key).and_then(Value::as_str) != Some(value)
        {
            self.settle(id, d, &Map::from_iter([(key.to_string(), json!(value))]), Some(key))?;
        }
        if !d.shown {
            self.preview_dialog(id, d)?;
        }
        if let Some((_, text)) = d.errors.first() {
            return Err(bad(id, text.clone()));
        }
        if let Some(key) = d.built.needs_destination().first() {
            return Err(bad(id, format!("`{key}` needs a path: give it one with dialog.set")));
        }
        let (command, params) = self.dialog_run(id, d)?;
        let mut reply = Map::new();
        reply.insert("confirmed".into(), json!(true));
        let mut next = None;
        if d.previews() {
            match self.commit_now() {
                Ok(changed) => reply.insert("changed".into(), json!(changed)),
                Err(e) => {
                    // Unless it goes on, the interaction ended with the font put back; the open dialog needs one.
                    if self.interaction.is_none() {
                        d.shown = false;
                        self.begin_now(&d.built.title)?;
                    }
                    return Err(e);
                }
            };
            if let Some(result) = self.committed() {
                reply.insert("result".into(), result.clone());
            }
        } else {
            let result = self.execute(&command, &params)?;
            next = super::after(&command, &params, &result);
            reply.insert("result".into(), result);
        }
        reply.insert("command".into(), json!(command));
        reply.insert("params".into(), params);
        Ok((reply, next))
    }

    /// `dialog.cancel`: closes dialog `number`; the font is the one it opened on.
    pub(crate) fn cancel_dialog(&mut self, number: u64) -> Result<Value> {
        let d = self.slot_mut::<Dialogs>().open.take_if(|d| d.number == number).ok_or_else(|| no_dialog(number))?;
        // Only the dialog's own interaction: after its document closed another one may run.
        if self.interaction.as_ref().is_some_and(|it| d.previews() && it.doc == d.doc) {
            self.cancel_now()?;
        }
        Ok(json!({"cancelled": true}))
    }
}
