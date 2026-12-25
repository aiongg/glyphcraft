//! The question before a save or a close that typed text can't go along with (`app/file_questions.rs`, `app/typed.rs`): each
//! text with the reason, the unsaved scripts quitting loses, Go On Without It and Cancel. An answer posts
//! `window.fileQuestion`.

use craft::theme::variant::Tone;
use craft::ui::contract::{Bind, Show as _};
use craft::ui::dialog::{DialogHost, DialogId, DialogResult, DialogStack, StackDialog, dialog_id};
use craft::ui::display::Text;
use craft::ui::patterns::form_dialogs::FormDialog;
use craft::ui::runtime::env::Env;
use egui::Ui;
use serde_json::{Value, json};

use super::loss_question::{pending, post};
use super::windows;
use crate::app::GlyphCraftApp;
use crate::app::file_questions::{Question, TypedQuestion};
use crate::app::notices::counted;
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::panels::font_info::code_editor::{CodeEditorWords, unnamed};
use crate::places::edit::panels::scripts::{ScriptWords, title};

craft::ui::words! {
    /// The words of the question about typed text.
    pub struct TypedQuestionWords {
        title: "glyphcraftTypedQuestion.title" = "Go On Without the Typed Text?";
        /// Before the names.
        message: "glyphcraftTypedQuestion.message" = "This text can't be kept:";
        /// How many texts are not named.
        more: count "glyphcraftTypedQuestion.more" = "and {n} more" | "and {n} more";
        go_on: "glyphcraftTypedQuestion.goOn" = "Go On Without It";
        /// The title and the button when it is about scripts alone.
        quit_title: "glyphcraftTypedQuestion.quitTitle" = "Quit Without These Scripts?";
        quit: "glyphcraftTypedQuestion.quit" = "Quit Anyway";
        /// Before the names.
        scripts: "glyphcraftTypedQuestion.scripts" = "These scripts are not saved, and there is no room to keep them for the next start. If you quit, the text typed in them is lost:";
    }
}

/// Most texts, and most scripts, the question names.
const NAMED: usize = 12;

/// The question, with the number `app/file_questions.rs` gave it.
pub struct TypedDialog {
    id: DialogId,
    serial: u64,
    /// The serial as text: the host keeps it with a Cancel ([`DialogHost::take_keyed`]).
    key: String,
    question: TypedQuestion,
    /// The question was answered elsewhere: the next pass ends the dialog.
    closing: bool,
    open: bool,
}

impl TypedDialog {
    pub fn new(serial: u64, question: TypedQuestion) -> TypedDialog {
        TypedDialog { id: dialog_id("glyphcraft.typedQuestion"), serial, key: serial.to_string(), question, closing: false, open: true }
    }
}

impl StackDialog for TypedDialog {
    /// `window.fileQuestion`'s parameters.
    type Result = Value;

    fn id(&self) -> DialogId {
        self.id
    }

    fn key(&self) -> Option<&str> {
        Some(&self.key)
    }

    fn show(&mut self, ui: &mut Ui, _: &DialogStack) -> Option<DialogResult<Value>> {
        if self.closing {
            return Some(DialogResult::Cancel);
        }
        let (words, t) = (Env::of(ui).words::<TypedQuestionWords>(), Tongue::of(ui));
        let TypedDialog { question, open, .. } = self;
        let kinds = Env::of(ui).words::<CodeEditorWords>();
        let names = Env::of(ui).words::<ScriptWords>();
        let (texts, scripts) = (&question.texts, &question.scripts);
        let quits = texts.is_empty() && !scripts.is_empty();
        let (heading, go_on) = if quits { (&words.quit_title, &words.quit) } else { (&words.title, &words.go_on) };
        let more = |ui: &mut Ui, all: usize| {
            let more = all.saturating_sub(NAMED);
            if more > 0 {
                Text::new(counted(&t, &words.more, more)).show(ui);
            }
        };
        let mut value = false;
        let shown = FormDialog::new(heading.clone(), Bind::bound(&mut value))
            .shaped(windows::question(ui))
            .opened(Bind::bound(open))
            .ok_label(go_on.clone())
            .show(ui, |ui, _, _| {
                if !quits {
                    Text::new(words.message.clone()).show(ui);
                }
                for text in texts.iter().take(NAMED) {
                    let name = text.named(|kind| unnamed(&kinds, kind));
                    Text::new(format!("{name}: {}", plain_text::refusal(&t, &text.why, None))).tone(Tone::Bad).show(ui);
                }
                more(ui, texts.len());
                if !scripts.is_empty() {
                    Text::new(words.scripts.clone()).show(ui);
                }
                for script in scripts.iter().take(NAMED) {
                    Text::new(title(&script.which, &script.header, &names)).tone(Tone::Bad).show(ui);
                }
                more(ui, scripts.len());
                true
            });
        if shown.accepted.is_some() { Some(DialogResult::Ok(json!({ "answer": "proceed" }))) } else { shown.closed.map(|_| DialogResult::Cancel) }
    }
}

/// Opens the question while it is the first one waiting, and posts its answer.
pub fn run(host: &mut DialogHost, app: &mut GlyphCraftApp) {
    let first = app.view.file_questions.first().map(|(serial, q)| (*serial, matches!(q, Question::Typed(_))));
    if let Some((result, key)) = host.take_keyed::<TypedDialog>() {
        // A dialog that ended because its question was answered elsewhere posts nothing.
        if key.is_some() && key == first.map(|(serial, _)| serial.to_string()) {
            post(
                app,
                match result {
                    DialogResult::Ok(answer) => answer,
                    _ => json!({ "answer": "cancel" }),
                },
            );
        }
        return;
    }
    if pending(app) {
        return;
    }
    match host.get_mut::<TypedDialog>() {
        Some(dialog) => dialog.closing = first != Some((dialog.serial, true)),
        None => {
            if let Some((serial, Question::Typed(q))) = app.view.file_questions.first() {
                host.open(TypedDialog::new(*serial, q.clone()));
            }
        }
    }
}
