//! The unsaved-changes question (`app/close.rs`): one document at a time, Save, Don't Save or Cancel, with "Apply to
//! All" while more documents are left. An answer posts `window.closePrompt` as from the question's own buttons, so
//! Save may open the save picker. With "Apply to All" the same answer goes to each document left without asking.

use craft::quit::{CloseAnswer, CloseScope};
use craft::ui::dialog::{DialogHost, DialogResult, HostedUnsavedChangesDialog, UnsavedChangesDialog};
use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::file_access::{self, Scope};
use serde_json::json;

use crate::app::close::{Answer, Item, Purpose};
use crate::app::{GlyphCraftApp, Msg};

/// The question as the dialog shows it: the document and how many are left.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shown(Option<(Item, usize)>);

/// Answers the question for `whose`.
fn post(app: &mut GlyphCraftApp, answer: Answer, whose: Scope) {
    let word = match answer {
        Answer::Save => "save",
        Answer::DontSave => "dontSave",
        Answer::Cancel => "cancel",
    };
    app.closing.from_window = Some(whose);
    app.sent.push(Msg::Shell(CommandRef::with_params("window.closePrompt", json!({ "answer": word }))));
}

pub fn run(host: &mut DialogHost, app: &mut GlyphCraftApp) {
    if let Some(result) = host.take::<HostedUnsavedChangesDialog>() {
        app.view.unsaved_shown = Shown::default();
        let answer = match result {
            DialogResult::Ok(given) => {
                let answer = match given.answer {
                    CloseAnswer::Save => Answer::Save,
                    CloseAnswer::DontSave => Answer::DontSave,
                    _ => Answer::Cancel,
                };
                if given.apply_to_all && answer != Answer::Cancel {
                    app.closing.apply_all = Some((answer, file_access::scope()));
                }
                answer
            }
            _ => Answer::Cancel,
        };
        post(app, answer, file_access::scope());
        return;
    }
    let pending = app.sent.iter().any(|m| matches!(m, Msg::Shell(c) if c.id == "window.closePrompt"));
    let current = if app.closing.saving() || pending { None } else { app.closing.current(&app.session) };
    let Some((item, name, left)) = current else { return };
    if let Some((answer, whose)) = app.closing.apply_all.clone() {
        post(app, answer, whose);
        return;
    }
    let shown = Shown(Some((item, left)));
    if app.view.unsaved_shown == shown && host.is_open::<HostedUnsavedChangesDialog>() {
        return;
    }
    let scope = if app.closing.purpose() == Some(Purpose::Close) { CloseScope::Close } else { CloseScope::Quit };
    if !host.is_open::<HostedUnsavedChangesDialog>() {
        host.open(HostedUnsavedChangesDialog::new(UnsavedChangesDialog::new(scope, name).remaining(left + 1)));
        app.view.unsaved_shown = shown;
    }
}
