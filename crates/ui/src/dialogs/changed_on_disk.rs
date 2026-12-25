//! Save: the file changed on disk. Asked when `file.save` refuses because another program changed the document's
//! file since it was read. Review… lists what that program changed (`dialog.externalChanges`), to take in before the next
//! save; Replace runs the save again with `force: "changed"` and the document it was asked for, which still stops at a
//! UFO that is not the document's; Save As… asks for another file; Cancel leaves the file and the document as they are.
//! An answer is about the document asked about, whichever is in front by then. When that one was closed meanwhile,
//! nothing is saved and the status line says so.
//!
//! A file that holds the same as before is not asked about ([`only_touched`]).

use craft::ui::contract::{Bind, Show as _};
use craft::ui::dialog::{DialogHost, DialogId, DialogResult, DialogStack, StackDialog, dialog_id};
use craft::ui::display::{Shade, Text};
use craft::ui::patterns::form_dialogs::FormDialog;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use craft::ui::sections::{DialogRole, FooterButton};
use egui::Ui;
use glyphcraft_engine::doc_ref;
use serde_json::{Map, Value, json};

use super::windows;
use crate::app::about::About;
use crate::app::{GlyphCraftApp, Msg};
use crate::shell::external_changes::COMMAND as REVIEW;

craft::ui::words! {
    /// The words of the question.
    pub struct ChangedOnDiskWords {
        title: "glyphcraftChangedOnDisk.title" = "File Changed";
        /// `{title}` is the document's.
        message: template "glyphcraftChangedOnDisk.message" = "Another program changed “{title}” after it was opened or saved here.";
        detail: "glyphcraftChangedOnDisk.detail" = "Review the changes to keep both, or press Replace to overwrite them.";
        review: "glyphcraftChangedOnDisk.review" = "Review…";
        replace: "glyphcraftChangedOnDisk.replace" = "Replace";
        save_as: "glyphcraftChangedOnDisk.saveAs" = "Save As…";
    }
}

/// The start of `file.save`'s refusal when the file changed on disk.
const REFUSAL: &str = "changed on disk since it was opened";
/// The places of the buttons after OK and Cancel.
const REPLACE: usize = 2;
const SAVE_AS: usize = 3;

/// The question waiting to be asked or answered: the document's title and the save to run on Replace.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Asked {
    pub title: String,
    pub params: Map<String, Value>,
    pub shown: bool,
}

/// An answer that does something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Review,
    Replace,
    SaveAs,
}

fn refused(command: &str, error: &str) -> bool {
    command == "file.save" && error.contains(REFUSAL)
}

/// Whether `file.save` with `request` failed with `error` over a file that holds the same as before: a copy put back, or
/// a drive that writes the date down later. The review takes its new date, so the save can run again.
pub fn only_touched(app: &mut GlyphCraftApp, command: &str, request: &Value, error: &str) -> bool {
    let of_active = request.get("document").is_none_or(|d| d.is_null() || d.as_u64() == app.session.active().map(|doc| doc.id));
    refused(command, error)
        && of_active
        && app.session.execute("file.reviewExternalChanges", &json!({})).is_ok_and(|report| {
            let says = |key: &str| report.get(key).and_then(Value::as_bool);
            says("changed") == Some(false) && says("saveNeedsForce") == Some(false)
        })
}

/// After `file.save` ran with `request` and failed with `error`: the refusal for a file changed on disk asks the
/// question about the active document. Returns whether it does.
pub fn after_error(app: &mut GlyphCraftApp, command: &str, request: &Value, error: &str) -> bool {
    if !refused(command, error) {
        return false;
    }
    let Some(doc) = app.session.active() else { return false };
    let mut params = request.as_object().cloned().unwrap_or_default();
    params.insert("force".into(), json!("changed"));
    if params.get("document").is_none_or(Value::is_null) {
        params.insert("document".into(), json!(doc.id));
    }
    app.view.changed_on_disk = Some(Asked { title: doc.title.clone(), params, shown: false });
    true
}

/// The question about the document `title`.
pub struct ChangedOnDiskDialog {
    id: DialogId,
    title: String,
    open: bool,
}

impl ChangedOnDiskDialog {
    fn new(title: String) -> ChangedOnDiskDialog {
        ChangedOnDiskDialog { id: dialog_id("glyphcraft.changedOnDisk"), title, open: true }
    }
}

impl StackDialog for ChangedOnDiskDialog {
    type Result = Answer;

    fn id(&self) -> DialogId {
        self.id
    }

    fn show(&mut self, ui: &mut Ui, _: &DialogStack) -> Option<DialogResult<Answer>> {
        let words = Env::of(ui).words::<ChangedOnDiskWords>();
        let ChangedOnDiskDialog { title, open, .. } = self;
        let mut value = false;
        let shown = FormDialog::new(words.title.clone(), Bind::bound(&mut value))
            .shaped(windows::question(ui))
            .opened(Bind::bound(open))
            .ok_label(words.review.clone())
            .extra_buttons([
                FooterButton::new(words.replace.clone(), DialogRole::Destructive),
                FooterButton::new(words.save_as.clone(), DialogRole::Alternative),
            ])
            .show(ui, |ui, _, _| {
                Text::new(words.message.fill(&[("title", title)])).show(ui);
                Text::new(words.detail.clone()).shade(Shade::Muted).show(ui);
                true
            });
        match shown.picked {
            Some(REPLACE) => Some(DialogResult::Ok(Answer::Replace)),
            Some(SAVE_AS) => Some(DialogResult::Ok(Answer::SaveAs)),
            _ if shown.accepted.is_some() => Some(DialogResult::Ok(Answer::Review)),
            _ => shown.closed.map(|_| DialogResult::Cancel),
        }
    }
}

pub fn run(host: &mut DialogHost, app: &mut GlyphCraftApp) {
    let Some(asked) = app.view.changed_on_disk.as_mut() else { return };
    if !asked.shown {
        asked.shown = true;
        host.open(ChangedOnDiskDialog::new(asked.title.clone()));
        // An earlier question this one takes the place of was not answered.
        let _ = host.take::<ChangedOnDiskDialog>();
        return;
    }
    let Some(answer) = host.take::<ChangedOnDiskDialog>() else { return };
    let (DialogResult::Ok(answer), Some(asked)) = (answer, app.view.changed_on_disk.take()) else { return };
    let Some(id) = asked.params.get("document").and_then(Value::as_u64) else { return };
    let about = About::Font { id, title: asked.title };
    let msg = match answer {
        Answer::Review => {
            if app.session.position_of(id).is_none() {
                app.status = about.closed();
                return;
            }
            Msg::Shell(CommandRef::with_params(REVIEW.id, json!({ "font": doc_ref::of(id) })))
        }
        Answer::Replace => Msg::For(about, Box::new(Msg::run("file.save", Value::Object(asked.params)))),
        Answer::SaveAs => Msg::For(about, Box::new(Msg::run("file.saveAs", json!({})))),
    };
    app.sent.push(msg);
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use craft::host::Host;
    use glyphcraft_engine::Session;

    use super::*;
    use crate::app::APP;

    /// A second refused save while the question is open leaves a question that can still be answered.
    #[test]
    fn a_second_question_replaces_the_first() {
        let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
        let mut host = DialogHost::new();
        let ask = |app: &mut GlyphCraftApp, title: &str| {
            app.view.changed_on_disk = Some(Asked { title: title.into(), params: Map::new(), shown: false });
        };
        ask(&mut app, "First");
        run(&mut host, &mut app);
        ask(&mut app, "Second");
        run(&mut host, &mut app);
        run(&mut host, &mut app);
        assert!(app.view.changed_on_disk.is_some());
    }
}
