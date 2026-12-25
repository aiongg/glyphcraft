//! The unsaved-changes question (`app/close.rs`): one document at a time, Save, Don't Save or Cancel, with "Apply to
//! All" while more documents are left. An answer posts `window.closePrompt` as from the question's own buttons, so
//! Save may open the save picker. With "Apply to All" the same answer goes to each document left without asking.
//!
//! The question can also be answered by a command. The dialog then closes, and the next document gets one of its own: an
//! answer counts only for the document that its dialog named.

use craft::quit::{CloseAnswer, CloseScope};
use craft::ui::dialog::{DialogHost, DialogResult, HostedUnsavedChangesDialog, StackDialog as _, UnsavedChangesDialog};
use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::file_access::{self, Scope};
use serde_json::json;

use crate::app::close::{Answer, Item, Purpose};
use crate::app::{GlyphCraftApp, Msg};

/// The question as the open dialog shows it: what it is asked for, the document and how many are left. Nothing while no
/// dialog is open, or the open one was told to close.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shown(Option<(Purpose, Item, usize)>);

/// Answers the question that is open now for `whose`.
fn post(app: &mut GlyphCraftApp, answer: Answer, whose: Scope) {
    let word = match answer {
        Answer::Save => "save",
        Answer::DontSave => "dontSave",
        Answer::Cancel => "cancel",
    };
    app.closing.pressed_for = app.closing.asked();
    app.closing.from_window = Some(whose);
    if let Some(ctx) = &app.window {
        ctx.request_repaint();
    }
    app.sent.push(Msg::Shell(CommandRef::with_params("window.closePrompt", json!({ "answer": word }))));
}

/// Tells the open dialog to close: what it still answers does not count.
fn close(host: &mut DialogHost, app: &mut GlyphCraftApp) {
    app.view.unsaved_shown = Shown::default();
    let Some(id) = host.get_mut::<HostedUnsavedChangesDialog>().map(|dialog| dialog.id()) else { return };
    host.close_by_id(id);
    if let Some(ctx) = &app.window {
        ctx.request_repaint();
    }
}

pub fn run(host: &mut DialogHost, app: &mut GlyphCraftApp) {
    // An answer on its way comes first: it may be for the document asked about now.
    let pending = crate::app::front::waiting(app).any(|m| matches!(m, Msg::Shell(c) if c.id == "window.closePrompt"));
    let current = if app.closing.saving() || pending { None } else { app.closing.current(&app.session) };
    let current = app.closing.purpose().zip(current);
    if let Some(result) = host.take::<HostedUnsavedChangesDialog>() {
        let Shown(shown) = std::mem::take(&mut app.view.unsaved_shown);
        let same = matches!((&shown, &current), (Some((of, item, _)), Some((purpose, (now, _, _)))) if of == purpose && item == now);
        if same {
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
    }
    if pending {
        return;
    }
    let Some((purpose, (item, name, left))) = current else {
        close(host, app);
        return;
    };
    if let Some((answer, whose)) = app.closing.apply_all.clone() {
        post(app, answer, whose);
        return;
    }
    let shown = Shown(Some((purpose, item, left)));
    if host.is_open::<HostedUnsavedChangesDialog>() {
        if app.view.unsaved_shown != shown {
            close(host, app);
        }
        return;
    }
    let scope = if purpose == Purpose::Close { CloseScope::Close } else { CloseScope::Quit };
    host.open(HostedUnsavedChangesDialog::new(UnsavedChangesDialog::new(scope, name).remaining(left + 1)));
    app.view.unsaved_shown = shown;
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use glyphcraft_engine::Session;
    use serde_json::{Value, json};

    use crate::places::testing::press;
    use crate::testing::TestApp;

    /// The window with two fonts that have unsaved changes, whose close box was pressed.
    fn asked_about_two() -> TestApp {
        let mut t = TestApp::with(Session::with_document());
        for name in ["a.one", "a.two"] {
            t.ok("engine.execute", json!({"command": "glyph.newGlyph", "params": {"name": name}}));
            if name == "a.one" {
                t.ok("engine.execute", json!({"command": "file.new", "params": {}}));
            }
        }
        let _ = crate::app::close::close_requested(&mut t.app);
        t.frames(4);
        t
    }

    /// The messages of the questions in the window.
    fn messages(t: &mut TestApp) -> Vec<String> {
        let all = t.ok("ui.elements", json!({"limit": 1000}));
        let labels = all["elements"].as_array().unwrap().iter().filter_map(|e| e["label"].as_str());
        labels.filter(|label| label.starts_with("Do you want to save")).map(str::to_string).collect()
    }

    fn by_command(t: &mut TestApp, answer: &str) {
        t.ok("engine.execute", json!({"command": "window.closePrompt", "params": {"answer": answer}}));
    }

    fn asked(t: &TestApp) -> Value {
        crate::app::close::state(&t.app)
    }

    /// The dialog names the document that is asked about, also after a command answered for the one before.
    #[test]
    fn the_dialog_follows_an_answer_given_by_a_command() {
        let mut t = asked_about_two();
        let first = asked(&t)["document"].as_str().unwrap().to_string();
        assert!(messages(&mut t).iter().any(|m| m.contains(&format!("“{first}”"))), "{first}");
        by_command(&mut t, "dontSave");
        t.frames(4);
        let second = asked(&t)["document"].as_str().unwrap().to_string();
        assert_ne!(first, second);
        let shown = messages(&mut t);
        assert!(!shown.is_empty() && shown.iter().all(|m| m.contains(&format!("“{second}”"))), "{second}: {shown:?}");

        by_command(&mut t, "cancel");
        t.frames(4);
        assert!(messages(&mut t).is_empty());
        assert!(!t.app.closing.is_open() && t.app.session.documents().len() == 2);

        // The dialog that closed answers nothing of the next question.
        let _ = crate::app::close::close_requested(&mut t.app);
        t.frames(4);
        assert_eq!(asked(&t)["remaining"].as_array().map(Vec::len), Some(1));
        assert!(!messages(&mut t).is_empty());
        press(&mut t, "Cancel");
        assert!(!t.app.closing.is_open() && messages(&mut t).is_empty());
    }

    /// Don't Save pressed in the dialog of one document says nothing of the next one, which a command moved on to meanwhile.
    #[test]
    fn an_answer_counts_only_for_the_document_its_dialog_named() {
        use craft::ui::dialog::{DialogHost, HostedUnsavedChangesDialog};

        let mut t = asked_about_two();
        let mut host = DialogHost::default();
        t.app.view.unsaved_shown = super::Shown::default();
        super::run(&mut host, &mut t.app);
        let ctx = t.app.window.clone().unwrap();
        let dialog = host.get_mut::<HostedUnsavedChangesDialog>().unwrap();
        dialog.set_answer(craft::quit::CloseAnswer::DontSave);
        assert!(host.confirm::<HostedUnsavedChangesDialog>(&ctx));
        let answered = t.app.run_now(super::Msg::Shell(super::CommandRef::with_params("window.closePrompt", json!({"answer": "dontSave"}))), false);
        answered.unwrap();
        let second = asked(&t);
        super::run(&mut host, &mut t.app);
        t.app.drain();
        assert_eq!(asked(&t), second, "the second document is still asked about");
        assert!(t.app.closing.is_open() && !t.app.closing.quitting());
        assert!(host.is_open::<HostedUnsavedChangesDialog>(), "in a dialog of its own");
    }
}
