//! 23.5.5 What Is Missing: what didn't come in when the font was opened. It opens by itself when something is known to be left
//! out, and again with File › What Is Missing…, where a finished font also shows what it can't tell.

use std::cell::RefCell;
use std::rc::Rc;

use glyphcraft_kit::engine::model::noun;
use glyphcraft_kit::{Cx, Label, Part, Room, Ui, Value, controls, is_code_name, json, plain, sentence, size, t, told};
use glyphcraft_widgets::blocks::{Has, SignedRow, signed_rows_told};
use glyphcraft_widgets::form;

const RENAME: &str = "Rename Glyphs";

/// What a finished font never holds, whether its source had it or not.
const NOT_KNOWN: [&str; 3] = ["Guides and notes", "Linked spacing", "Automatic features"];

#[derive(Default)]
pub struct Lost {
    /// The font the engine was asked about.
    asked: Option<u64>,
    warnings: Rc<RefCell<Option<Result<Vec<String>, String>>>>,
    /// A glyph that still has a name made of its code, such as `uni0416`, in the font at this revision.
    coded: Option<(u64, u64, Option<String>)>,
}

/// Whether the font was opened from a finished one and has no source file yet.
fn finished(cx: &Cx<'_>) -> bool {
    cx.doc().is_some_and(|doc| doc.view_only())
}

fn file(cx: &Cx<'_>) -> Option<String> {
    Some(cx.doc()?.path.as_ref()?.file_name()?.to_string_lossy().into_owned())
}

/// The most letters of a warning that a row shows whole.
const WHOLE: usize = 60;

/// What a row says of a warning: a long one up to its details, which stand under the pointer.
fn short(warning: &str) -> &str {
    let end = [": ", " (", "; "].iter().filter_map(|sign| warning.find(sign)).min().filter(|_| warning.chars().count() > WHOLE);
    end.and_then(|end| warning.get(..end)).unwrap_or(warning)
}

/// What the pointer finds out over the rows: the warnings that [`short`] cuts.
fn tips(warnings: &[String]) -> Vec<String> {
    warnings.iter().map(|warning| if short(warning) == warning { String::new() } else { warning.clone() }).collect()
}

impl Lost {
    fn look(&mut self, ui: &Ui, cx: &Cx<'_>) {
        let Some(doc) = cx.doc() else { return };
        if self.coded.as_ref().is_none_or(|(id, revision, _)| (*id, *revision) != (doc.id, doc.revision)) {
            let coded = doc.font.glyphs.iter().find(|glyph| is_code_name(&glyph.name)).map(|glyph| glyph.name.to_string());
            self.coded = Some((doc.id, doc.revision, coded));
        }
        let doc = doc.id;
        if self.asked == Some(doc) {
            return;
        }
        self.asked = Some(doc);
        self.warnings = Rc::default();
        let warnings = Rc::clone(&self.warnings);
        // A dialog has a window of its own, which is drawn anew only when it is asked for.
        let (ctx, asking) = (ui.ctx().clone(), ui.ctx().viewport_id());
        cx.look(move |session, _, _| {
            let report = session.query("document.openReport", &json!({ "document": doc })).map_err(|e| plain(&e));
            let listed = |report: Value| {
                let listed = report.get("warnings").and_then(Value::as_array).cloned().unwrap_or_default();
                listed.iter().filter_map(Value::as_str).map(sentence).collect()
            };
            *warnings.borrow_mut() = Some(report.map(listed));
            ctx.request_repaint_of(asking);
            None
        });
        ui.ctx().request_repaint();
    }

    fn coded(&self) -> Option<&str> {
        self.coded.as_ref().and_then(|(_, _, coded)| coded.as_deref())
    }

    fn rows(&self, cx: &Cx<'_>, warnings: &[String]) -> Vec<SignedRow> {
        let row = |has, words: &str, note: &str| SignedRow { has, words: words.to_owned(), note: note.to_owned() };
        let mut rows: Vec<SignedRow> = warnings.iter().map(|words| row(Has::Partly, short(words), "")).collect();
        if finished(cx) {
            rows.extend(self.coded().map(|name| row(Has::Partly, "Glyph names", name)));
            rows.extend(NOT_KNOWN.map(|words| row(Has::No, words, t("Not known"))));
        }
        if rows.is_empty() {
            rows.push(row(Has::All, "Nothing missing", ""));
        }
        rows
    }
}

impl Part for Lost {
    fn title(&mut self, cx: &Cx<'_>) -> Option<Label<'static>> {
        file(cx).map(|file| glyphcraft_kit::fill!("Missing from {file}", file))
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        self.look(ui, cx);
        match self.warnings.borrow().as_ref() {
            None => {}
            Some(Err(problem)) => form::warn(ui, problem),
            Some(Ok(warnings)) => {
                // The catalogs know a warning only whole: it is looked up before it is cut.
                let warnings: Vec<String> = warnings.iter().map(|warning| told(warning)).collect();
                // The warnings are the first rows.
                signed_rows_told(ui, &self.rows(cx, &warnings), &tips(&warnings), size::LISTED);
            }
        }
    }

    fn options(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if !(finished(cx) && self.coded().is_some() && controls::button(ui, RENAME)) {
            return;
        }
        cx.work_then(
            |session, _, _| session.execute("font.renameGlyphsByNamelist", &json!({ "namelist": "nice" })).map_err(|e| plain(&e)),
            |cx, renamed| match renamed.map(|answer| answer.get("renamed").and_then(Value::as_array).map_or(0, Vec::len)) {
                Ok(0) => cx.say("The glyphs have their usual names already."),
                Ok(count) => {
                    let words = format!("{count} {}", noun(count, "glyph has its usual name now.", "glyphs have their usual names now."));
                    cx.say_with(words, "Undo", |cx| cx.row("edit.undo"));
                }
                Err(why) => cx.say(why),
            },
        );
    }

    fn room(&self) -> Room {
        Room::Size([360.0, 520.0])
    }
}
