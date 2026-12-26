//! The list of the warnings that came with opening a document (`app/open_report.rs`).

use craft::behavior::{ColumnKey, ColumnWidth};
use craft::ui::contract::{Bind, ColumnSpec, Show as _};
use craft::ui::dialog::{DialogHost, DialogId, DialogResult, DialogStack, StackDialog, dialog_id};
use craft::ui::display::Text;
use craft::ui::patterns::form_dialogs::{FormButtons, FormDialog};
use craft::ui::runtime::env::Env;
use egui::{Ui, Vec2, vec2};

use super::report_list::{self, Height, Line};
use super::windows;
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::app::{GlyphCraftApp, open_report};

craft::ui::words! {
    /// The words of the open warnings' list.
    pub struct OpenReportWords {
        title: "glyphcraftOpenReport.title" = "Open Warnings";
        message: template "glyphcraftOpenReport.message" = "Opening {title} gave these warnings:";
        warnings: "glyphcraftOpenReport.warnings" = "Warnings";
        number: "glyphcraftOpenReport.number" = "No.";
        warning: "glyphcraftOpenReport.warning" = "Warning";
        close: "glyphcraftOpenReport.close" = "Close";
    }
}

/// How large the window opens.
const SIZE: Vec2 = vec2(640.0, 360.0);

/// The list, with the document it is about.
pub struct OpenReportDialog {
    id: DialogId,
    doc: u64,
    title: String,
    warnings: Vec<String>,
    closing: bool,
    seen: bool,
    open: bool,
}

impl OpenReportDialog {
    pub fn new(doc: u64, title: String, warnings: Vec<String>) -> Self {
        OpenReportDialog { id: dialog_id("glyphcraft.openReport"), doc, title, warnings, closing: false, seen: true, open: true }
    }
}

const NUMBER: ColumnKey = ColumnKey::new("number");
const WARNING: ColumnKey = ColumnKey::new("warning");

impl StackDialog for OpenReportDialog {
    type Result = ();

    fn id(&self) -> DialogId {
        self.id
    }

    fn show(&mut self, ui: &mut Ui, _: &DialogStack) -> Option<DialogResult<()>> {
        if self.closing {
            return Some(DialogResult::Cancel);
        }
        let (words, t) = (Env::of(ui).words::<OpenReportWords>(), Tongue::of(ui));
        let OpenReportDialog { title, warnings, seen, open, .. } = self;
        let warnings = &*warnings;
        let shown = FormDialog::new(words.title.clone(), Bind::bound(seen))
            .shaped(windows::filled_listing(ui, "openReport", SIZE))
            .collection_body(true)
            .opened(Bind::bound(open))
            .buttons(FormButtons::Close)
            .cancel_label(words.close.clone())
            .show(ui, |ui, _, _| {
                Text::new(words.message.fill(&[("title", title)])).show(ui);
                let columns = vec![
                    ColumnSpec::new(NUMBER, words.number.clone(), ColumnWidth::Content),
                    ColumnSpec::new(WARNING, words.warning.clone(), ColumnWidth::fill(1.0)),
                ];
                let lines: Vec<Line> =
                    warnings.iter().enumerate().map(|(i, w)| Line::new(t.count(i + 1)).cell(WARNING, plain_text::refusal(&t, w, None))).collect();
                let _ = report_list::show(ui, words.warnings.clone(), columns, &lines, None, Height::Fill);
                true
            });
        (shown.accepted.is_some() || shown.closed.is_some()).then_some(DialogResult::Cancel)
    }
}

/// Keeps the list in step with the app's state.
pub fn run(host: &mut DialogHost, app: &mut GlyphCraftApp) {
    open_report::prune(app);
    if host.take::<OpenReportDialog>().is_some() {
        app.view.open_report.close();
        return;
    }
    let shown = app.view.open_report.list().map(|(doc, warnings)| (doc, warnings.to_vec()));
    match (shown, host.get_mut::<OpenReportDialog>()) {
        (Some((doc, _)), Some(dialog)) if dialog.doc == doc => {}
        // The list of another document takes this one's place, and the answer of the replaced one goes with it.
        (Some((doc, warnings)), _) => {
            let title = app.session.documents().iter().find(|d| d.id == doc).map(|d| d.title.clone()).unwrap_or_default();
            host.open(OpenReportDialog::new(doc, title, warnings));
            let _ = host.take::<OpenReportDialog>();
        }
        (None, Some(dialog)) => dialog.closing = true,
        (None, None) => {}
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::sync::Arc;

    use craft::host::Host;
    use craft::ui::runtime::commands::CommandRef;
    use glyphcraft_engine::Session;
    use serde_json::json;

    use super::*;
    use crate::app::{APP, Msg};

    /// Asking for another document's list while one is open shows that one.
    #[test]
    fn the_list_of_another_document_takes_over() {
        let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
        let mut host = DialogHost::new();
        let report = |app: &mut GlyphCraftApp| {
            crate::app::open_report::after_run(app, "file.open", &json!({"viewOnly": false, "warnings": ["a thing"]}));
            app.run_now(Msg::Shell(CommandRef::new("file.openReport")), false).unwrap();
        };
        report(&mut app);
        run(&mut host, &mut app);
        app.run_now(Msg::run("file.new", json!({})), false).unwrap();
        report(&mut app);
        let second = app.session.active().unwrap().id;
        run(&mut host, &mut app);
        run(&mut host, &mut app);
        assert_eq!(app.view.open_report.list().map(|(doc, _)| doc), Some(second));
        assert_eq!(host.get_mut::<OpenReportDialog>().map(|dialog| dialog.doc), Some(second));
    }
}
