//! 23.5.7 Unsaved changes, and 23.5.9 Revert: what is asked before work is lost. One question for each font. The answers are followed only when the last one is given, so Cancel keeps every font as it is.

use std::time::{SystemTime, UNIX_EPOCH};

use craft::i18n::{DateTime, TimeZone};
use craft::keymap::{Chord, Key, Mods};
use craft::quit::{CloseAnswer, CloseGuard, CloseScope, GuardStep};
use craft::ui::runtime::keys;
use egui::{Id, Ui, ViewportCommand, ViewportId};
use glyphcraft_kit::controls;
use glyphcraft_kit::dialog::{Button, Dialog, Given, QUESTION, Role};
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::list::{self, Kind};
use glyphcraft_kit::{Asked, json, told_as};

use crate::app::App;
use crate::asking::{SAVE_AS, dialog, paragraph};
use crate::files::Whose;

/// What happens once every question is answered.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Then {
    Quit,
    /// The window closes, and its font with it when no other window shows it.
    Close(u64),
    /// The font goes back to its last save.
    Revert(u64),
}

pub struct Closing {
    guard: CloseGuard<u64>,
    then: Then,
    /// The window the question shows in: one of the font it is about.
    window: u64,
    /// Why the last save failed.
    reason: Option<String>,
    /// The answer counts for all fonts that are left.
    for_all: bool,
    /// A font is being saved; a file window or a question about it may be open.
    saving: bool,
    /// What stands in the question about Revert.
    body: Option<Box<dyn Asked>>,
    /// When the font to revert to was saved.
    saved: Option<String>,
}

/// The question before the window of a part closes over work that is in no font ([`glyphcraft_kit::Part::asks_to_close`]).
pub struct Losing {
    /// The font's window the part belongs to.
    window: u64,
    part: &'static str,
    /// What goes on once the part is closed.
    then: Option<Then>,
    /// The answer was Close.
    sure: bool,
}

impl App {
    /// Whether a part has to ask before it closes. Its window shows the question.
    pub(crate) fn asks_to_close(&mut self, part: &'static str) -> bool {
        let here = self.window.id;
        let same = |losing: &Losing| losing.window == here && losing.part == part;
        let asks = self.window.open.contains(&part) && self.window.parts.held(part).is_some_and(|held| held.asks_to_close().is_some());
        if !asks || self.losing.as_ref().is_some_and(|losing| same(losing) && losing.sure) {
            return false;
        }
        // One that is open already keeps what comes after it.
        if !self.losing.as_ref().is_some_and(same) {
            self.losing = Some(Losing { window: here, part, then: None, sure: false });
        }
        self.show_asking(part);
        true
    }

    fn show_asking(&self, part: &'static str) {
        if let Some(at) = self.window.viewports.get(part) {
            self.ctx.send_viewport_cmd_to(*at, ViewportCommand::Focus);
            self.ctx.request_repaint_of(*at);
        }
    }

    /// Brings the question that waits for an answer to the front. `false` when there is none.
    pub(crate) fn show_question(&mut self) -> bool {
        let asks = |part: &&str| list::surface(part).is_some_and(|surface| surface.kind == Kind::Question);
        let losing = self.losing.as_ref().filter(|losing| !losing.sure);
        if let Some((window, part)) = losing.map(|losing| (losing.window, losing.part))
            && let Some(at) = self.all().find(|other| other.id == window).and_then(|other| other.viewports.get(part))
        {
            self.ctx.send_viewport_cmd_to(*at, ViewportCommand::Focus);
            return true;
        }
        let window = self
            .closing
            .as_ref()
            .filter(|closing| !closing.saving)
            .map(|closing| closing.window)
            .or_else(|| self.asking.first().map(|asking| asking.whose.window))
            .or_else(|| self.all().find(|window| window.open.iter().any(asks)).map(|window| window.id))
            .or_else(|| {
                let here = self.workspaces.asks() || self.services.has_question();
                here.then_some(self.window.id)
            });
        let Some(window) = window else { return false };
        self.bring(window);
        true
    }

    /// What waited for the part that was just closed.
    pub(crate) fn after_losing(&mut self, part: &'static str) -> Option<Then> {
        let here = self.window.id;
        self.losing.take_if(|losing| losing.window == here && losing.part == part)?.then
    }

    /// Asks about the first part that would go with `then` and has work in it.
    fn loses_part(&mut self, then: Then) -> bool {
        let goes = |window: &&crate::window::Window| match then {
            Then::Quit => true,
            Then::Close(id) => window.id == id,
            Then::Revert(_) => false,
        };
        let found = self.all().filter(goes).find_map(|window| Some((window.id, window.parts.first_that_asks()?)));
        let Some((window, part)) = found else { return false };
        self.losing = Some(Losing { window, part, then: Some(then), sure: false });
        let here = self.window.id;
        if self.turn_to(window) {
            self.show_asking(part);
        }
        self.turn_to(here);
        true
    }

    /// Shows the question in the window of `part`. `true` when the answer was Close.
    pub(crate) fn ask_to_lose(&mut self, ui: &mut Ui, part: &'static str) -> bool {
        if !self.is_losing(part) {
            return false;
        }
        let title = self.window.parts.held(part).and_then(|held| held.asks_to_close());
        let given = title.map_or(Given::Button(0), |title| {
            let buttons = vec![Button::new("Close", Role::Loses), Button::cancel()];
            dialog(ui, &Dialog::question("losing", title, QUESTION, buttons), |_| {})
        });
        match given {
            Given::Nothing => {}
            Given::Button(0) => {
                if let Some(losing) = &mut self.losing {
                    losing.sure = true;
                }
                return true;
            }
            Given::Button(_) | Given::Closed => self.losing = None,
        }
        false
    }

    pub(crate) fn is_losing(&self, part: &str) -> bool {
        self.losing.as_ref().is_some_and(|losing| losing.window == self.window.id && losing.part == part && !losing.sure)
    }

    /// Does `then` once nothing unsaved is lost by it: at once, or after the questions.
    pub(crate) fn leave(&mut self, then: Then) {
        if self.closing.is_some() || !self.asking.is_empty() {
            return;
        }
        if self.files.is_open() {
            "Close the file window first.".clone_into(&mut self.window.say);
            return;
        }
        if self.finish_first(crate::finishing::After::Leave(then)) {
            return;
        }
        if self.loses_part(then) {
            return;
        }
        self.take_back(then);
        if self.leave_later(then) {
            return;
        }
        if !self.saves.is_empty() {
            if let Some(next) = self.saves.wait_with(then) {
                self.works.leave_after(next);
            }
            return;
        }
        let (scope, only) = match then {
            Then::Quit => (CloseScope::Quit, None),
            Then::Revert(font) => (CloseScope::Revert, Some(font)),
            Then::Close(id) => {
                let font = self.window_mut(id).and_then(|window| window.font);
                let Some(font) = font.filter(|font| !self.shown_beside(*font, id)) else { return self.finish(then) };
                (CloseScope::Close, Some(font))
            }
        };
        let fonts = self.session.documents().iter().filter(|doc| doc.modified() && only.is_none_or(|only| only == doc.id));
        let modified: Vec<u64> = fonts.map(|doc| doc.id).collect();
        let step = modified.first().map_or(GuardStep::Finished, |id| GuardStep::Ask(*id));
        let reverts = matches!(then, Then::Revert(_));
        let body = self.registry.asked.filter(|_| reverts).map(|make| make(&json!({ "kind": "revert" })));
        let saved = modified.first().filter(|_| reverts).and_then(|font| self.doc_of(*font)).and_then(saved_at);
        let guard = CloseGuard::new(scope, modified);
        self.closing = Some(Closing { guard, then, window: self.window.id, reason: None, for_all: false, saving: false, body, saved });
        self.follow(step);
    }

    /// The font whose question is open.
    pub(crate) fn asked_about(&self) -> Option<String> {
        let closing = self.closing.as_ref().filter(|closing| !closing.saving)?;
        self.doc_of(*closing.guard.current()?).map(|doc| doc.shown_name())
    }

    /// The window that shows the question about the font `id`: the one in hand if it is that font's.
    fn asks_in(&mut self, id: u64) -> Option<u64> {
        let window = self.window_of(id)?;
        if let Some(closing) = self.closing.as_mut().filter(|closing| closing.window != window) {
            closing.window = window;
        }
        if window != self.window.id {
            self.bring(window);
        }
        Some(window)
    }

    fn follow(&mut self, mut step: GuardStep<u64>) {
        loop {
            let Some(closing) = &mut self.closing else { return };
            closing.saving = false;
            step = match step {
                GuardStep::Ask(id) => {
                    self.asks_in(id);
                    return;
                }
                GuardStep::Discard(_) => closing.guard.discarded(),
                GuardStep::Save(id) => {
                    closing.saving = true;
                    closing.reason = None;
                    match self.asks_in(id) {
                        Some(window) if self.outgrew_file(id).is_some() => self.ask_save(Whose { window, font: Some(id) }, None),
                        Some(window) => self.save(Whose { window, font: Some(id) }),
                        None => self.after_save(self.window.id, Err("The font is no longer open.".to_owned())),
                    }
                    return;
                }
                GuardStep::Cancelled => {
                    self.closing = None;
                    return;
                }
                GuardStep::Finished => {
                    let then = closing.then;
                    self.closing = None;
                    self.finish(then);
                    return;
                }
            };
        }
    }

    /// Goes on after a font was saved, or could not be.
    pub(crate) fn after_save(&mut self, window: u64, result: Result<(), String>) {
        let font = self.closing.as_ref().and_then(|closing| closing.guard.current().copied());
        let modified = font.and_then(|font| self.doc_of(font)).is_some_and(DocState::modified);
        let Some(closing) = self.closing.as_mut().filter(|closing| closing.saving) else {
            if let Err(e) = result {
                // Whoever wanted to leave has to see it first.
                if self.saves.stay() {
                    self.stay_after_save();
                    self.bring(window);
                }
                self.not_saved(window, e);
            }
            return;
        };
        let step = match result {
            Ok(()) if modified => {
                closing.reason = Some("The font was changed while it was saved.".to_owned());
                closing.guard.retry_after_failure()
            }
            Ok(()) => closing.guard.saved(),
            Err(e) => {
                closing.reason = Some(e);
                closing.guard.retry_after_failure()
            }
        };
        self.follow(step);
    }

    /// The file window was closed without an answer.
    pub(crate) fn save_given_up(&mut self) {
        if let Some(closing) = self.closing.as_mut().filter(|closing| closing.saving) {
            let step = closing.guard.save_failed();
            self.follow(step);
        }
    }

    /// Whether a question before closing, quitting or reverting is open.
    pub(crate) fn asks_to_leave(&self) -> bool {
        self.closing.is_some() || self.losing.is_some()
    }

    fn finish(&mut self, then: Then) {
        // One that began while the question was open.
        if self.leave_later(then) {
            return;
        }
        match then {
            // A Mac app goes on without a window; elsewhere it ends with the last one, unless a font is on its way: the start screen
            // tells of it.
            Then::Close(id) if cfg!(target_os = "macos") || !self.is_last(id) || self.leaves_an_opening(id) => self.drop_window(id),
            Then::Quit | Then::Close(_) => {
                self.gone = true;
                self.end();
            }
            Then::Revert(font) => {
                self.session.work_in(None);
                if let Err(e) = self.execute_on(Some(font), "file.revertToSaved", &json!({})) {
                    self.window.say = e;
                }
            }
        }
    }
}

impl App {
    /// Asks for the end of the app, in every frame until it comes: craft refuses it while a dialog still counts as open,
    /// which the question that was just answered does for one frame more.
    pub(crate) fn end(&self) {
        self.ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
        self.ctx.request_repaint_of(ViewportId::ROOT);
    }
}

/// Shows the question that is open.
pub fn show(ui: &mut Ui, app: &mut App) {
    let Some(name) = app.asked_about() else { return };
    let Some(mut closing) = app.closing.take_if(|closing| closing.window == app.window.id) else { return };
    let reverts = closing.guard.scope() == CloseScope::Revert;
    let left = if reverts { 1 } else { closing.guard.remaining() };
    let outgrew = closing.guard.current().filter(|_| !reverts).and_then(|font| app.outgrew_file(*font));
    let (asked, answers): (Dialog, &[CloseAnswer]) = if reverts {
        let buttons = vec![Button::new("Revert", Role::Loses), Button::action("Keep")];
        let title = match &closing.saved {
            Some(at) => glyphcraft_kit::fill!("Revert to {at}?", at),
            None => glyphcraft_kit::fill!("Revert “{name}” to the last save?", name),
        };
        (Dialog::question("revert", title, QUESTION, buttons), &[CloseAnswer::DontSave, CloseAnswer::Cancel])
    } else {
        let buttons =
            vec![Button::new("Don’t Save", Role::Loses), Button::cancel(), Button::action(if outgrew.is_some() { SAVE_AS } else { "Save" })];
        let title = glyphcraft_kit::fill!("Save “{name}”?", name);
        (Dialog::question("unsaved", title, QUESTION, buttons), &[CloseAnswer::DontSave, CloseAnswer::Cancel, CloseAnswer::Save])
    };
    let (reason, for_all, body) = (closing.reason.as_deref().or(outgrew.as_deref()), &mut closing.for_all, &mut closing.body);
    let given = dialog(ui, &asked, |ui| {
        if let Some(body) = body {
            app.with_cx(|cx| body.show(ui, cx));
        }
        if let Some(reason) = reason {
            paragraph(ui, told_as(reason));
        }
        if left > 1
            && let Some(on) = controls::check(ui, glyphcraft_kit::fill!("The same for all {left} fonts", left), *for_all)
        {
            *for_all = on;
        }
    });
    let answer = match given {
        Given::Button(at) => answers.get(at).copied(),
        Given::Closed => Some(CloseAnswer::Cancel),
        Given::Nothing => Some(CloseAnswer::DontSave).filter(|_| !reverts && dont_save(ui)),
    };
    let closing = app.closing.insert(closing);
    let Some(answer) = answer else { return };
    let step =
        if closing.for_all && left > 1 && answer != CloseAnswer::Cancel { closing.guard.answer_all(answer) } else { closing.guard.answer(answer) };
    app.follow(step);
}

/// When the files of a font were last written, as `14:32`, with the day when that isn't today.
fn saved_at(doc: &DocState) -> Option<String> {
    // A save may rewrite one file deep in a folder, which leaves the date of the folder as it was.
    let mut left = doc.stamped_files();
    let mut written: Option<SystemTime> = None;
    while let Some(path) = left.pop() {
        let Ok(found) = std::fs::metadata(&path) else { continue };
        if found.is_dir() {
            let inside = std::fs::read_dir(&path).into_iter().flatten().filter_map(Result::ok);
            let inside = inside.filter(|entry| !entry.file_name().as_encoded_bytes().starts_with(b"."));
            left.extend(inside.filter(|entry| entry.file_type().is_ok_and(|kind| !kind.is_symlink())).map(|entry| entry.path()));
        } else {
            written = written.max(found.modified().ok());
        }
    }
    let written = written?;
    let local = |time: SystemTime| {
        let seconds = time.duration_since(UNIX_EPOCH).ok()?.as_secs();
        Some(DateTime::from_unix(i64::try_from(seconds).ok()?, TimeZone::Local))
    };
    let (at, now) = (local(written)?, local(SystemTime::now())?);
    let clock = format!("{:02}:{:02}", at.hour, at.minute);
    if (at.date.year, at.date.month, at.date.day) == (now.date.year, now.date.month, now.date.day) {
        return Some(clock);
    }
    Some(format!("{:04}-{:02}-{:02} {clock}", at.date.year, at.date.month, at.date.day))
}

/// Whether ⌘D was pressed, the key of *Don’t Save* in every app of a Mac.
fn dont_save(ui: &Ui) -> bool {
    let (owner, key) = (Id::unique("don't save"), Chord::new(Mods::CMD, Key::D));
    keys::capture(ui.ctx(), owner, key);
    keys::take_claimed(ui.ctx(), owner, key)
}
