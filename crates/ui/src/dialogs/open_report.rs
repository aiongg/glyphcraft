//! The list of what opening a document left out or could not read (`app/open_report.rs`).

use craft::behavior::{ColumnKey, ColumnWidth};
use craft::ui::contract::{Bind, ColumnSpec, Show as _};
use craft::ui::dialog::{DialogHost, DialogId, DialogResult, DialogStack, StackDialog, dialog_id};
use craft::ui::display::Text;
use craft::ui::patterns::form_dialogs::{FormButtons, FormDialog};
use craft::ui::runtime::env::Env;
use egui::{Ui, Vec2, vec2};

use super::report_list::{self, Line};
use super::windows;
use crate::app::tongue::Tongue;
use crate::app::{GlyphCraftApp, open_report};

craft::ui::words! {
    /// The words of the open warnings' list.
    pub struct OpenReportWords {
        title: "glyphcraftOpenReport.title" = "Open Warnings";
        message: template "glyphcraftOpenReport.message" = "{title} was opened, but not everything in its file could be read:";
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
            .shaped(windows::listing(ui, "openReport", SIZE))
            .opened(Bind::bound(open))
            .buttons(FormButtons::Close)
            .cancel_label(words.close.clone())
            .show(ui, |ui, _, _| {
                Text::new(words.message.fill(&[("title", title)])).show(ui);
                let columns = vec![
                    ColumnSpec::new(NUMBER, words.number.clone(), ColumnWidth::Content),
                    ColumnSpec::new(WARNING, words.warning.clone(), ColumnWidth::fill(1.0)),
                ];
                let lines: Vec<Line> = warnings.iter().enumerate().map(|(i, w)| Line::new(t.count(i + 1)).cell(WARNING, t.message(w))).collect();
                let _ = report_list::show(ui, words.warnings.clone(), columns, &lines, None);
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
        (Some((doc, warnings)), None) => {
            let title = app.session.documents().iter().find(|d| d.id == doc).map(|d| d.title.clone()).unwrap_or_default();
            host.open(OpenReportDialog::new(doc, title, warnings));
        }
        // The list of another document, or none: this one ends first. The next pass opens the other.
        (Some(_), Some(dialog)) => dialog.closing = true,
        (None, Some(dialog)) => dialog.closing = true,
        (None, None) => {}
    }
}
