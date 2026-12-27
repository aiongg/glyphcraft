//! 23.5.5 What Is Missing: what didn't come in when the font was opened. It opens by itself after a finished font or a file
//! with something left out, and again with File › What Is Missing….

use std::cell::RefCell;
use std::rc::Rc;

use egui::{Label, RichText, ScrollArea};
use glyphcraft_kit::controls::Heading;
use glyphcraft_kit::{Cx, Look, Part, Room, Ui, Value, gap, json, plain, sentence, size};
use glyphcraft_widgets::form;

const USUAL_NAMES: &str = "Use the Usual Names";

#[derive(Default)]
pub struct Lost {
    /// The font the engine was asked about.
    asked: Option<u64>,
    lines: Rc<RefCell<Option<Result<Vec<String>, String>>>>,
}

/// Whether the font was opened from a finished one and has no source file yet.
fn finished(cx: &Cx<'_>) -> bool {
    cx.doc().is_some_and(|doc| doc.view_only())
}

/// What no finished font of its kind holds.
fn never_there(cx: &Cx<'_>) -> Vec<&'static str> {
    let mut lines = vec!["Guides, notes, links between letters and automatic features are not in a finished font. Hints come in only partly."];
    let ending = cx.doc().and_then(|doc| Some(doc.path.as_ref()?.extension()?.to_str()?.to_ascii_lowercase()));
    match ending.as_deref() {
        Some("otf") => lines.push("Accented letters are plain shapes, without components or anchors."),
        Some("ttf") => lines.push("The curves stay TrueType curves."),
        _ => {}
    }
    lines
}

impl Lost {
    fn look(&mut self, ui: &Ui, cx: &Cx<'_>) {
        let Some(doc) = cx.doc().map(|doc| doc.id).filter(|doc| self.asked != Some(*doc)) else { return };
        self.asked = Some(doc);
        self.lines = Rc::default();
        let lines = Rc::clone(&self.lines);
        cx.work(move |session, _, _| {
            let report = session.query("document.openReport", &json!({ "document": doc })).map_err(|e| plain(&e));
            let warnings = |report: Value| {
                let warnings = report.get("warnings").and_then(Value::as_array).cloned().unwrap_or_default();
                warnings.iter().filter_map(Value::as_str).map(sentence).collect()
            };
            *lines.borrow_mut() = Some(report.map(warnings));
            None
        });
        ui.ctx().request_repaint();
    }
}

impl Part for Lost {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        self.look(ui, cx);
        let look = Look::of(ui);
        let lines = self.lines.borrow();
        let lines = match lines.as_ref() {
            None => return,
            Some(Err(problem)) => return form::warn(ui, problem),
            Some(Ok(lines)) => lines,
        };
        let say = |ui: &mut Ui, words: &str| {
            ui.add(Label::new(RichText::new(words).size(size::WORDS).color(look.text)).wrap());
            ui.add_space(gap::S);
        };
        let finished = finished(cx);
        if lines.is_empty() && !finished {
            return say(ui, "Nothing is missing. All of the file came in.");
        }
        ScrollArea::vertical().id_salt("missing").auto_shrink([false, true]).show(ui, |ui| {
            if finished {
                never_there(cx).into_iter().for_each(|line| say(ui, line));
            }
            if !lines.is_empty() {
                Heading::new("In This File").count(lines.len()).show(ui, |ui| lines.iter().for_each(|line| say(ui, line)));
            }
        });
    }

    fn room(&self) -> Room {
        Room::Size([460.0, 360.0])
    }

    fn label(&self, button: &str, cx: &Cx<'_>) -> Option<String> {
        (button == USUAL_NAMES && !finished(cx)).then(String::new)
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button == USUAL_NAMES {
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
        true
    }
}
