//! 23.5.5 What Is Missing: what didn't come in when the font was opened. It opens by itself after a finished font or a file
//! with something left out, and again with File › What Is Missing….

use std::cell::RefCell;
use std::rc::Rc;

use glyphcraft_kit::engine::model::{Font, Shape};
use glyphcraft_kit::{Cx, Part, Room, Ui, Value, controls, json, plain, sentence, size};
use glyphcraft_widgets::blocks::{Has, SignedRow, signed_rows};
use glyphcraft_widgets::form;

const RENAME: &str = "Rename Glyphs";

/// What the font itself tells.
#[derive(Clone, Default)]
struct Facts {
    components: bool,
    anchors: bool,
    /// A glyph that still has a name made of its code, such as `uni0416`.
    coded: Option<String>,
}

#[derive(Default)]
pub struct Lost {
    /// The font the engine was asked about.
    asked: Option<u64>,
    warnings: Rc<RefCell<Option<Result<Vec<String>, String>>>>,
    /// Of the font at this revision.
    facts: Option<(u64, u64, Facts)>,
}

/// Whether the font was opened from a finished one and has no source file yet.
fn finished(cx: &Cx<'_>) -> bool {
    cx.doc().is_some_and(|doc| doc.view_only())
}

fn file(cx: &Cx<'_>) -> Option<String> {
    Some(cx.doc()?.path.as_ref()?.file_name()?.to_string_lossy().into_owned())
}

fn coded(name: &str) -> bool {
    let digits = name.strip_prefix("uni").or_else(|| name.strip_prefix('u')).unwrap_or_default();
    (4..=6).contains(&digits.len()) && digits.bytes().all(|byte| byte.is_ascii_digit() || (b'A'..=b'F').contains(&byte))
}

fn facts(font: &Font) -> Facts {
    let layers = || font.glyphs.iter().flat_map(|glyph| glyph.layers.iter());
    Facts {
        components: layers().any(|layer| layer.shapes.iter().any(|shape| matches!(shape, Shape::Component(_)))),
        anchors: layers().any(|layer| !layer.anchors.is_empty()),
        coded: font.glyphs.iter().find(|glyph| coded(&glyph.name)).map(|glyph| glyph.name.to_string()),
    }
}

impl Lost {
    fn look(&mut self, ui: &Ui, cx: &Cx<'_>) {
        let Some(doc) = cx.doc() else { return };
        if self.facts.as_ref().is_none_or(|(id, revision, _)| (*id, *revision) != (doc.id, doc.revision)) {
            self.facts = Some((doc.id, doc.revision, facts(&doc.font)));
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
        cx.work(move |session, _, _| {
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

    fn rows(&self, cx: &Cx<'_>, warnings: &[String]) -> Vec<SignedRow> {
        let row = |has, words: &str, note: &str| SignedRow { has, words: words.to_owned(), note: note.to_owned() };
        let mut rows = Vec::new();
        if let Some((_, _, facts)) = self.facts.as_ref().filter(|_| finished(cx)) {
            rows.extend(["Guides", "Notes", "Linked spacing", "Automatic features"].map(|words| row(Has::No, words, "")));
            if !facts.components {
                rows.push(row(Has::No, "Components", ""));
            }
            if !facts.anchors {
                rows.push(row(Has::No, "Anchors", ""));
            }
            rows.push(row(Has::Partly, "Hints", ""));
            if file(cx).is_some_and(|file| file.to_ascii_lowercase().ends_with(".ttf")) {
                rows.push(row(Has::Partly, "Cubic curves", "TrueType"));
            }
            if let Some(name) = &facts.coded {
                rows.push(row(Has::Partly, "Glyph names", name));
            }
        }
        rows.extend(warnings.iter().map(|words| row(Has::Partly, words, "")));
        if rows.is_empty() {
            rows.push(row(Has::All, "Nothing missing", ""));
        }
        rows
    }
}

impl Part for Lost {
    fn title(&mut self, cx: &Cx<'_>) -> Option<String> {
        file(cx).map(|file| format!("Missing from {file}"))
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        self.look(ui, cx);
        match self.warnings.borrow().as_ref() {
            None => {}
            Some(Err(problem)) => form::warn(ui, problem),
            Some(Ok(warnings)) => signed_rows(ui, &self.rows(cx, warnings), size::LISTED),
        }
    }

    fn options(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let coded = self.facts.as_ref().is_some_and(|(_, _, facts)| facts.coded.is_some());
        if !(finished(cx) && coded && controls::button(ui, RENAME)) {
            return;
        }
        cx.work_then(
            |session, _, _| session.execute("font.renameGlyphsByNamelist", &json!({ "namelist": "nice" })).map_err(|e| plain(&e)),
            |cx, renamed| match renamed.map(|answer| answer.get("renamed").and_then(Value::as_array).map_or(0, Vec::len)) {
                Ok(0) => cx.say("The glyphs have their usual names already."),
                Ok(1) => cx.say_with("1 glyph has its usual name now.", "Undo", |cx| cx.row("edit.undo")),
                Ok(count) => cx.say_with(format!("{count} glyphs have their usual names now."), "Undo", |cx| cx.row("edit.undo")),
                Err(why) => cx.say(why),
            },
        );
    }

    fn room(&self) -> Room {
        Room::Size([360.0, 520.0])
    }
}
