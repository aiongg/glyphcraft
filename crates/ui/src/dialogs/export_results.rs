//! The Export Results window (`app/export_results.rs`): errors, skipped fonts, warnings and files of the last export,
//! in that order. It leaves the rest of the window usable, so the rows can be worked through one by one.
//!
//! | Control | Does |
//! |---|---|
//! | Show, double press or Enter on a row | `file.exportResults {reveal}`: the glyph in a new tab, the feature code in Font Info |
//! | Reveal | the same for a file: shows it in the system's file manager |
//! | Copy All | puts the whole list on the clipboard as text |

use std::cell::Cell;

use craft::behavior::{ColumnKey, ColumnWidth, Selection};
use craft::ui::buttons::Button;
use craft::ui::contract::{Bind, ColumnSpec, Props as _, Show as _, ShowContainer as _};
use craft::ui::dialog::{Dialog, DialogHost, DialogId, DialogResult, DialogStack, StackDialog, dialog_id};
use craft::ui::display::Text;
use craft::ui::layout_components::Stack;
use craft::ui::runtime::env::Env;
use egui::{Ui, Vec2, vec2};

use super::report_list::{self, Height, Line};
use super::windows;
use crate::app::export_results::{ExportResults, Group, Row, Target, reveal_msg};
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::app::{GlyphCraftApp, Msg};

craft::ui::words! {
    /// The words of the Export Results window.
    pub struct ExportResultsWords {
        title: "glyphcraftExportResults.title" = "Export Results";
        list: "glyphcraftExportResults.list" = "Results";
        kind: "glyphcraftExportResults.kind" = "Result";
        subject: "glyphcraftExportResults.subject" = "What";
        message: "glyphcraftExportResults.message" = "Message";
        /// `{export}`: the name of the command.
        stopped: template "glyphcraftExportResults.stopped" = "{export}: Nothing was written.";
        error: "glyphcraftExportResults.error" = "Error";
        skipped: "glyphcraftExportResults.skipped" = "Skipped";
        warning: "glyphcraftExportResults.warning" = "Warning";
        file: "glyphcraftExportResults.file" = "File";
        errors: "glyphcraftExportResults.errors" = "Errors";
        all_skipped: "glyphcraftExportResults.allSkipped" = "Skipped";
        warnings: "glyphcraftExportResults.warnings" = "Warnings";
        files: "glyphcraftExportResults.files" = "Files";
        show: "glyphcraftExportResults.show" = "Show";
        show_tip: "glyphcraftExportResults.showTip" = "Show the glyph or the feature code of the selected row";
        reveal: "glyphcraftExportResults.reveal" = "Reveal";
        reveal_tip: "glyphcraftExportResults.revealTip" = "Show the file of the selected row in the file manager";
        copy: "glyphcraftExportResults.copy" = "Copy All";
    }
}

const KIND: ColumnKey = ColumnKey::new("kind");
const SUBJECT: ColumnKey = ColumnKey::new("subject");
const MESSAGE: ColumnKey = ColumnKey::new("message");

/// How large the window opens.
const SIZE: Vec2 = vec2(640.0, 360.0);
/// The most of the list's width that what a row is about takes.
const SUBJECT_SHARE: f32 = 0.35;

/// The window, with the export it lists.
pub struct ExportResultsDialog {
    id: DialogId,
    results: ExportResults,
    selected: Selection<usize>,
    /// What the person did, until the dialog module takes it.
    outbox: Vec<Msg>,
    closing: bool,
    open: bool,
}

impl ExportResultsDialog {
    pub fn new(results: ExportResults) -> Self {
        ExportResultsDialog {
            id: dialog_id("glyphcraftExportResults"),
            results,
            selected: Selection::default(),
            outbox: Vec::new(),
            closing: false,
            open: true,
        }
    }
}

impl StackDialog for ExportResultsDialog {
    type Result = ();

    fn id(&self) -> DialogId {
        self.id
    }

    fn modeless(&self) -> bool {
        true
    }

    fn show(&mut self, ui: &mut Ui, _: &DialogStack) -> Option<DialogResult<()>> {
        if self.closing {
            return Some(DialogResult::Cancel);
        }
        if windows::waits(ui, "exportResults") {
            return None;
        }
        let words = Env::of(ui).words::<ExportResultsWords>();
        let ExportResultsDialog { results, selected, outbox, open, .. } = self;
        let results = &*results;
        let chosen = Cell::new(selected.items.last().copied());
        let asked = Cell::new(None);
        let mut pressed = None;
        // The buttons stand in the footer, where the list never pushes them out of view.
        let dialog = Dialog::new(words.title.clone()).opened(Bind::bound(open)).modeless().footer(|ui, _| {
            if let Some(at) = buttons(ui, results, chosen.get()) {
                asked.set(Some(at));
            }
        });
        let shown = windows::tool_listing(ui, "exportResults", dialog, SIZE).show(ui, |ui, cx| {
            pressed = pressed.or(list(ui, results, selected));
            chosen.set(selected.items.last().copied());
            windows::own_keys(ui, cx);
        });
        outbox.extend(pressed.or(asked.get()).map(reveal_msg));
        shown.output.closed.map(|_| DialogResult::Ok(()))
    }
}

/// The export and its rows. Returns the row that was double-pressed or answered with Enter, when it shows something.
fn list(ui: &mut Ui, results: &ExportResults, selected: &mut Selection<usize>) -> Option<usize> {
    let (words, t) = (Env::of(ui).words::<ExportResultsWords>(), Tongue::of(ui));
    let mut pressed = None;
    Stack::new().show(ui, |ui, _| {
        let stopped = results.rows.iter().any(|r| r.group == Group::Error);
        let title = t.name(&results.title).into_owned();
        Text::new(if stopped { words.stopped.fill(&[("export", &title)]) } else { title }).show(ui);
        let columns = vec![
            ColumnSpec::new(KIND, words.kind.clone(), ColumnWidth::Content),
            ColumnSpec::new(SUBJECT, words.subject.clone(), ColumnWidth::Content).at_most(SUBJECT_SHARE),
            ColumnSpec::new(MESSAGE, words.message.clone(), ColumnWidth::fill(1.0)),
        ];
        let lines: Vec<Line> = results
            .rows
            .iter()
            .map(|row| {
                let kind = match row.group {
                    Group::Error => words.error.as_str(),
                    Group::Skipped => words.skipped.as_str(),
                    Group::Warning => words.warning.as_str(),
                    Group::File => words.file.as_str(),
                };
                Line::new(kind).cell(SUBJECT, row.subject.clone()).cell(MESSAGE, text_of(&t, row))
            })
            .collect();
        let row = report_list::show(ui, words.list.clone(), columns, &lines, Some(&mut *selected), Height::Rows);
        pressed = pressed.or(row).filter(|at| target(results, *at).is_some());
    });
    pressed
}

/// The text of `row`: what is wrong in the language of `t`, or the folder of a file.
fn text_of(t: &Tongue, row: &Row) -> String {
    if row.group == Group::File { row.text.clone() } else { plain_text::refusal(t, &row.text, None) }
}

/// What the row `at` shows when asked.
fn target(results: &ExportResults, at: usize) -> Option<&Target> {
    results.rows.get(at)?.target.as_ref()
}

/// Show or Reveal for the row `chosen`, and Copy All. Returns the row to show when that was pressed.
fn buttons(ui: &mut Ui, results: &ExportResults, chosen: Option<usize>) -> Option<usize> {
    let words = Env::of(ui).words::<ExportResultsWords>();
    let is_file = chosen.and_then(|at| target(results, at)).map(|t| matches!(t, Target::File(_)));
    let (label, tip) =
        if is_file == Some(true) { (words.reveal.clone(), words.reveal_tip.clone()) } else { (words.show.clone(), words.show_tip.clone()) };
    let shown = Button::new(label).tooltip(tip).id_salt("glyphcraftExportResults.show").enabled(is_file.is_some()).show(ui);
    if Button::new(words.copy.clone()).show(ui).clicked() {
        let t = Tongue::of(ui);
        let mut told = results.clone();
        for row in &mut told.rows {
            row.text = text_of(&t, row);
        }
        let text = told.text(|group| {
            let name = match group {
                Group::Error => &words.errors,
                Group::Skipped => &words.all_skipped,
                Group::Warning => &words.warnings,
                Group::File => &words.files,
            };
            name.as_str().to_string()
        });
        ui.ctx().copy_text(text);
    }
    chosen.filter(|_| shown.clicked() && is_file.is_some())
}

/// Keeps the window in step with the app's state.
pub fn run(host: &mut DialogHost, app: &mut GlyphCraftApp) {
    if host.take::<ExportResultsDialog>().is_some() {
        app.view.export_results.open = false;
        return;
    }
    let results = &app.view.export_results;
    match host.get_mut::<ExportResultsDialog>() {
        Some(dialog) => {
            app.sent.append(&mut dialog.outbox);
            dialog.closing = !results.open;
            if results.open && dialog.results.serial != results.serial {
                dialog.results = results.clone();
                dialog.selected = Selection::default();
            }
        }
        None if results.open => {
            host.open(ExportResultsDialog::new(results.clone()));
        }
        None => {}
    }
}
