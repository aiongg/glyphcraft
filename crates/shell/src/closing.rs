//! 23.5.7 Unsaved changes, and 23.5.9 Revert: what is asked before work is lost. One question for each font, in craft's
//! own dialog. The answers are followed only when the last one is given, so Cancel keeps every font as it is.

use craft::quit::{CloseAnswer, CloseGuard, CloseScope, GuardStep};
use craft::ui::dialog::UnsavedChangesDialog;
use egui::{Context, Ui, ViewportCommand, ViewportId};
use glyphcraft_kit::{Value, json};

use crate::app::App;

/// What happens once every question is answered.
#[derive(Clone)]
pub enum Then {
    Quit,
    /// A command brings another font in the place of this one.
    Font(&'static str, Value),
    /// The font goes back to its last save.
    Revert,
}

pub struct Closing {
    guard: CloseGuard<u64>,
    then: Then,
    /// Why the last save failed.
    reason: Option<String>,
    /// A font is being saved; a file window or a question about it may be open.
    saving: bool,
}

impl App {
    /// Does `then` once nothing unsaved is lost by it: at once, or after the questions.
    pub(crate) fn leave(&mut self, then: Then) {
        if self.closing.is_some() || self.asking.is_some() {
            return;
        }
        if self.files.is_open() {
            "Close the file window first.".clone_into(&mut self.window.say);
            return;
        }
        let scope = match then {
            Then::Quit => CloseScope::Quit,
            Then::Font(..) => CloseScope::Close,
            Then::Revert => CloseScope::Revert,
        };
        let modified: Vec<u64> = self.session.documents().iter().filter(|doc| doc.modified()).map(|doc| doc.id).collect();
        let step = modified.first().map_or(GuardStep::Finished, |id| GuardStep::Ask(*id));
        self.closing = Some(Closing { guard: CloseGuard::new(scope, modified), then, reason: None, saving: false });
        self.follow(step);
    }

    /// The font whose question is open.
    pub(crate) fn asked_about(&self) -> Option<String> {
        let closing = self.closing.as_ref().filter(|closing| !closing.saving)?;
        let id = closing.guard.current()?;
        self.session.documents().iter().find(|doc| doc.id == *id).map(|doc| doc.shown_name())
    }

    fn follow(&mut self, mut step: GuardStep<u64>) {
        loop {
            let Some(closing) = &mut self.closing else { return };
            closing.saving = false;
            step = match step {
                GuardStep::Ask(_) => return,
                GuardStep::Discard(_) => closing.guard.discarded(),
                GuardStep::Save(id) => {
                    closing.saving = true;
                    closing.reason = None;
                    if self.in_front(id) {
                        self.save();
                    } else {
                        self.after_save(Err("The font is no longer open.".to_owned()));
                    }
                    return;
                }
                GuardStep::Cancelled => {
                    self.closing = None;
                    return;
                }
                GuardStep::Finished => {
                    let then = closing.then.clone();
                    self.closing = None;
                    self.finish(then);
                    return;
                }
            };
        }
    }

    /// Goes on after a font was saved, or could not be.
    pub(crate) fn after_save(&mut self, result: Result<(), String>) {
        let Some(closing) = self.closing.as_mut().filter(|closing| closing.saving) else {
            if let Err(e) = result {
                self.window.say = e;
            }
            return;
        };
        let step = match result {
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

    fn finish(&mut self, then: Then) {
        match then {
            Then::Quit => {
                self.gone = true;
                self.ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
            }
            Then::Font(command, params) => self.show_font(command, &params),
            Then::Revert => {
                if let Err(e) = self.session.execute("file.revertToSaved", &json!({})) {
                    self.window.say = e.to_string();
                }
            }
        }
    }
}

/// Shows the question that is open.
pub fn show(ui: &mut Ui, app: &mut App) {
    let Some(name) = app.asked_about() else { return };
    let Some(closing) = &mut app.closing else { return };
    let mut dialog = UnsavedChangesDialog::new(closing.guard.scope(), name).remaining(closing.guard.remaining());
    if closing.guard.scope() == CloseScope::Revert {
        dialog = dialog.title("Revert");
    }
    if let Some(reason) = &closing.reason {
        dialog = dialog.reason(reason.clone());
    }
    let Some(given) = dialog.show(ui).answer else { return };
    let step = match given.answer {
        answer if given.apply_to_all && answer != CloseAnswer::Cancel => closing.guard.answer_all(answer),
        answer => closing.guard.answer(answer),
    };
    app.follow(step);
}

/// Asks the window to close; the questions come from [`App::leave`].
pub fn quit(ctx: &Context) {
    ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
}
