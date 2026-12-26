//! The question before a save or a UFO export that leaves data out (`app/file_questions.rs`): the list by kind, Save
//! Anyway (Export Anyway), Cancel and, for a UFO, whether smart components are drawn as outlines. An answer posts
//! `window.fileQuestion`.
//!
//! The kinds are numbered, and each row has the width of the window. Glyphs and files stand behind their kind; an item is
//! a sentence of its own and has a row under it (`2.1`, `2.2`).

use std::sync::Arc;

use craft::behavior::{ColumnKey, ColumnWidth};
use craft::ui::choice::Checkbox;
use craft::ui::contract::{Bind, ColumnSpec, Props as _, Show as _};
use craft::ui::dialog::{DialogHost, DialogId, DialogResult, DialogStack, StackDialog, dialog_id};
use craft::ui::display::{Shade, Text};
use craft::ui::patterns::form_dialogs::FormDialog;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Ui, Vec2, vec2};
use glyphcraft_model::Font;
use serde_json::{Value, json};

use super::report_list::{self, Height, Line};
use super::windows;
use crate::app::file_questions::{self, Loss, LossQuestion, Question};
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::app::{GlyphCraftApp, Msg};

craft::ui::words! {
    /// The words of the question before a save that leaves data out.
    pub struct LossQuestionWords {
        title: "glyphcraftLossQuestion.title" = "Some Data Will Be Left Out";
        /// `{title}` is the document's, `{format}` the name of the format, or [`LossQuestionWords::versioned`].
        cannot_hold: template "glyphcraftLossQuestion.cannotHold" = "{title} has data that cannot be kept in this format: {format}";
        versioned: template "glyphcraftLossQuestion.versioned" = "{format}, version {version}";
        kept: "glyphcraftLossQuestion.kept" = "The open document keeps it until it is closed.";
        list: "glyphcraftLossQuestion.list" = "Data left out";
        number: "glyphcraftLossQuestion.number" = "No.";
        what: "glyphcraftLossQuestion.what" = "Left out";
        /// `{what}` is a kind of data, `{count}` how many of it are lost, `{names}` the glyphs or files that lose it.
        counted: template "glyphcraftLossQuestion.counted" = "{what} ({count})";
        named: template "glyphcraftLossQuestion.named" = "{what} ({count}): {names}";
        /// `{count}`: how many more there are than the list names.
        more: template "glyphcraftLossQuestion.more" = "and {count} more";
        /// `{count}`: how many there are.
        outlines: template "glyphcraftLossQuestion.outlines" = "Draw smart components as outlines ({count})";
        save: "glyphcraftLossQuestion.save" = "Save Anyway";
        export: "glyphcraftLossQuestion.export" = "Export Anyway";
    }
}

/// The question, with the number `app/file_questions.rs` gave it.
pub struct LossDialog {
    id: DialogId,
    serial: u64,
    /// The serial as text: the host keeps it with a Cancel ([`DialogHost::take_keyed`]).
    key: String,
    question: LossQuestion,
    /// The document's, whose names stand for its ids.
    font: Option<Arc<Font>>,
    outlines: bool,
    /// The question was answered elsewhere: the next pass ends the dialog.
    closing: bool,
    open: bool,
}

impl LossDialog {
    pub fn new(serial: u64, question: LossQuestion, font: Option<Arc<Font>>) -> LossDialog {
        let outlines = question.outlines;
        LossDialog { id: dialog_id("glyphcraft.lossQuestion"), serial, key: serial.to_string(), question, font, outlines, closing: false, open: true }
    }
}

const NUMBER: ColumnKey = ColumnKey::new("number");
const WHAT: ColumnKey = ColumnKey::new("what");
/// How large the window opens.
const SIZE: Vec2 = vec2(640.0, 380.0);

/// The format `question` is about, as a person knows it.
fn format_name(words: &LossQuestionWords, t: &Tongue, question: &LossQuestion) -> String {
    let name = match question.format.as_str() {
        "ufo" => "UFO",
        "ufoz" => "UFOZ",
        // The report's version is that of its UFOs.
        "designspace" => return ".designspace".to_owned(),
        "glyphs" => ".glyphs",
        "glyphspackage" => ".glyphspackage",
        "glyphcraft" => return ".glyphcraft".to_owned(),
        other => return other.to_owned(),
    };
    match question.version.and_then(|v| usize::try_from(v).ok()) {
        Some(version) => words.versioned.fill(&[("format", name), ("version", &t.count(version))]),
        None => name.to_owned(),
    }
}

/// The rows of the list: the number of each and its text.
fn rows(words: &LossQuestionWords, t: &Tongue, losses: &[Loss], font: Option<&Font>) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (i, loss) in losses.iter().enumerate() {
        let number = t.count(i.saturating_add(1));
        let what = plain_text::refusal(t, &loss.what, None);
        let count = usize::try_from(loss.entries).map_or_else(|_| loss.entries.to_string(), |n| t.count(n));
        let more = (loss.more > 0).then(|| words.more.fill(&[("count", &t.count(loss.more))]));
        if loss.items {
            // No count: an item can stand for many values ("783 more values of ...").
            out.push((number.clone(), what));
            let items = loss.named.iter().map(|item| plain_text::refusal(t, item, font)).chain(more);
            out.extend(items.enumerate().map(|(at, item)| (format!("{number}.{}", t.count(at.saturating_add(1))), item)));
        } else if loss.named.is_empty() {
            out.push((number, words.counted.fill(&[("what", &what), ("count", &count)])));
        } else {
            let names = loss.named.iter().cloned().chain(more).collect::<Vec<_>>().join(", ");
            out.push((number, words.named.fill(&[("what", &what), ("count", &count), ("names", &names)])));
        }
    }
    out
}

impl StackDialog for LossDialog {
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
        let (words, t) = (Env::of(ui).words::<LossQuestionWords>(), Tongue::of(ui));
        let count = |n: u64| usize::try_from(n).map_or_else(|_| n.to_string(), |n| t.count(n));
        let LossDialog { question, font, outlines, open, .. } = self;
        let question = &*question;
        let message = words.cannot_hold.fill(&[("title", &question.title), ("format", &format_name(&words, &t, question))]);
        let ok = if question.export() { words.export.clone() } else { words.save.clone() };
        let shown = FormDialog::new(words.title.clone(), Bind::bound(outlines))
            .shaped(windows::filled_listing(ui, "lossQuestion", SIZE))
            .collection_body(true)
            .opened(Bind::bound(open))
            .ok_label(ok)
            .show(ui, |ui, _, outlines| {
                Text::new(message.clone()).show(ui);
                Text::new(words.kept.clone()).shade(Shade::Muted).show(ui);
                // Above the list, which takes the rest of the window.
                if question.smart > 0 {
                    let label = words.outlines.fill(&[("count", &count(question.smart))]);
                    let _ = Checkbox::new(Bind::bound(outlines)).label(label).show(ui);
                }
                let columns = vec![
                    ColumnSpec::new(NUMBER, words.number.clone(), ColumnWidth::Content),
                    ColumnSpec::new(WHAT, words.what.clone(), ColumnWidth::fill(1.0)),
                ];
                let rows = rows(&words, &t, &question.losses, font.as_deref());
                let lines: Vec<Line> = rows.into_iter().map(|(number, text)| Line::new(number).cell(WHAT, text)).collect();
                let _ = report_list::show(ui, words.list.clone(), columns, &lines, None, Height::Fill);
                true
            });
        match (shown.accepted, shown.closed) {
            (Some(outlines), _) => {
                let mut answer = json!({ "answer": "proceed" });
                if self.question.smart > 0
                    && let Some(map) = answer.as_object_mut()
                {
                    map.insert("smartComponents".into(), json!(if outlines { "outlines" } else { "components" }));
                }
                Some(DialogResult::Ok(answer))
            }
            (None, Some(_)) => Some(DialogResult::Cancel),
            (None, None) => None,
        }
    }
}

/// Opens the question while it is the first one waiting, and posts its answer.
pub fn run(host: &mut DialogHost, app: &mut GlyphCraftApp) {
    file_questions::prune(app);
    let first = app.view.file_questions.first().map(|(serial, q)| (*serial, matches!(q, Question::Losses(_))));
    if let Some((result, key)) = host.take_keyed::<LossDialog>() {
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
    match host.get_mut::<LossDialog>() {
        Some(dialog) => dialog.closing = first != Some((dialog.serial, true)),
        None => {
            if let Some((serial, Question::Losses(q))) = app.view.file_questions.first() {
                let font = app.session.documents().iter().find(|d| d.id == q.doc()).map(|d| d.font.clone());
                host.open(LossDialog::new(*serial, q.clone(), font));
            }
        }
    }
}

/// Posts the answer `params` to the first question.
pub(super) fn post(app: &mut GlyphCraftApp, params: Value) {
    app.sent.push(Msg::Shell(CommandRef::with_params("window.fileQuestion", params)));
}

/// Whether an answer was posted that the app has not taken yet.
pub(super) fn pending(app: &GlyphCraftApp) -> bool {
    crate::app::front::waiting(app).any(|m| matches!(m, Msg::Shell(c) if c.id == "window.fileQuestion"))
}

#[cfg(test)]
mod tests {
    use craft::ui::runtime::env::WordSet as _;

    use super::*;

    /// Items have rows of their own, glyphs and files stand behind their kind, and a list that is cut says so.
    #[test]
    fn every_kind_is_numbered_and_every_item_has_a_row() {
        let loss = |what: &str, entries, named: &[&str], items, more| Loss {
            what: what.into(),
            entries,
            details: String::new(),
            named: named.iter().map(|n| (*n).to_owned()).collect(),
            items,
            more,
        };
        let losses = [
            loss("keys this format has no place for", 4, &["A", "a"], false, 2),
            loss("font information", 3, &["master `Bold`: name parts", "metrics: different"], true, 1),
            loss("kept dates", 1, &[], false, 0),
        ];
        let rows = rows(&LossQuestionWords::english(), &Tongue::default(), &losses, None);
        let rows: Vec<(&str, &str)> = rows.iter().map(|(number, text)| (number.as_str(), text.as_str())).collect();
        assert_eq!(
            rows,
            [
                ("1", "Keys this format has no place for (4): A, a, and 2 more"),
                ("2", "Font information"),
                ("2.1", "Master “Bold”: name parts"),
                ("2.2", "metrics: different"),
                ("2.3", "and 1 more"),
                ("3", "Kept dates (1)"),
            ]
        );
    }
}
