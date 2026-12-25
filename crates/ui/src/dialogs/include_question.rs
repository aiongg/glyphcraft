//! The question before a save that leaves files the feature code includes unwritten
//! (`app/file_questions.rs`): the files by name, Write, Font Only and Cancel. An answer posts `window.fileQuestion`.

use craft::theme::variant::Tone;
use craft::ui::contract::{Bind, Show as _};
use craft::ui::dialog::{DialogHost, DialogId, DialogResult, DialogStack, StackDialog, dialog_id};
use craft::ui::display::Text;
use craft::ui::patterns::form_dialogs::FormDialog;
use craft::ui::runtime::env::Env;
use craft::ui::sections::{DialogRole, FooterButton};
use egui::Ui;
use serde_json::{Value, json};

use super::loss_question::{pending, post};
use super::windows;
use crate::app::GlyphCraftApp;
use crate::app::file_questions::{IncludesQuestion, Question};
use crate::app::notices::counted;
use crate::app::tongue::Tongue;

craft::ui::words! {
    /// The words of the question about included files.
    pub struct IncludeQuestionWords {
        title: "glyphcraftIncludeQuestion.title" = "Write Included Files?";
        /// Before the names; `{title}` is the document's.
        message: template "glyphcraftIncludeQuestion.message" = "Files {title} includes:";
        /// After the name of a file that is not as it was read.
        conflict: "glyphcraftIncludeQuestion.conflict" = "changed on disk too";
        /// After the name of a file that goes along into another folder.
        taken: "glyphcraftIncludeQuestion.taken" = "a different file is there";
        /// After the whole path of a file the font does not read from where it is now.
        elsewhere: "glyphcraftIncludeQuestion.elsewhere" = "not read by this font any more";
        /// How many files are not named.
        more: count "glyphcraftIncludeQuestion.more" = "and {n} more" | "and {n} more";
        write: "glyphcraftIncludeQuestion.write" = "Write";
        font_only: "glyphcraftIncludeQuestion.fontOnly" = "Font Only";
        font_only_tip: "glyphcraftIncludeQuestion.fontOnlyTip" = "These files stay unsaved";
    }
}

/// Most files the question names.
const NAMED: usize = 12;
/// The place of Font Only among the buttons: after OK and Cancel.
const FONT_ONLY: usize = 2;

/// The question, with the number `app/file_questions.rs` gave it.
pub struct IncludeDialog {
    id: DialogId,
    serial: u64,
    /// The serial as text: the host keeps it with a Cancel ([`DialogHost::take_keyed`]).
    key: String,
    question: IncludesQuestion,
    /// The question was answered elsewhere: the next pass ends the dialog.
    closing: bool,
    open: bool,
}

impl IncludeDialog {
    pub fn new(serial: u64, question: IncludesQuestion) -> IncludeDialog {
        IncludeDialog { id: dialog_id("glyphcraft.includeQuestion"), serial, key: serial.to_string(), question, closing: false, open: true }
    }
}

impl StackDialog for IncludeDialog {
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
        let (words, t) = (Env::of(ui).words::<IncludeQuestionWords>(), Tongue::of(ui));
        let IncludeDialog { question, open, .. } = self;
        let question = &*question;
        let mut value = false;
        let shown = FormDialog::new(words.title.clone(), Bind::bound(&mut value))
            .shaped(windows::question(ui))
            .opened(Bind::bound(open))
            .ok_label(words.write.clone())
            .extra_buttons([FooterButton::new(words.font_only.clone(), DialogRole::Other).tooltip(words.font_only_tip.clone())])
            .show(ui, |ui, _, _| {
                Text::new(words.message.fill(&[("title", &question.title)])).show(ui);
                for file in question.files.iter().take(NAMED) {
                    let signs = [(file.elsewhere, &words.elsewhere), (file.taken, &words.taken), (file.conflict, &words.conflict)];
                    let what: Vec<&str> = signs.into_iter().filter(|(is, _)| *is).map(|(_, words)| words.as_str()).collect();
                    if what.is_empty() {
                        Text::new(file.name.clone()).show(ui);
                    } else {
                        Text::new(format!("{}: {}", file.name, what.join(", "))).tone(Tone::Bad).show(ui);
                    }
                }
                let more = question.files.len().saturating_sub(NAMED);
                if more > 0 {
                    Text::new(counted(&t, &words.more, more)).show(ui);
                }
                true
            });
        if shown.picked == Some(FONT_ONLY) {
            Some(DialogResult::Ok(json!({ "answer": "fontOnly" })))
        } else if shown.accepted.is_some() {
            Some(DialogResult::Ok(json!({ "answer": "proceed" })))
        } else {
            shown.closed.map(|_| DialogResult::Cancel)
        }
    }
}

/// Opens the question while it is the first one waiting, and posts its answer.
pub fn run(host: &mut DialogHost, app: &mut GlyphCraftApp) {
    let first = app.view.file_questions.first().map(|(serial, q)| (*serial, matches!(q, Question::Includes(_))));
    if let Some((result, key)) = host.take_keyed::<IncludeDialog>() {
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
    match host.get_mut::<IncludeDialog>() {
        Some(dialog) => dialog.closing = first != Some((dialog.serial, true)),
        None => {
            if let Some((serial, Question::Includes(q))) = app.view.file_questions.first() {
                host.open(IncludeDialog::new(*serial, q.clone()));
            }
        }
    }
}
