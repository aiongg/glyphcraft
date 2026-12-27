//! 20.1.4 History: the steps of the font, the newest on top, and those taken back above them. A click goes to the font as
//! it was after that step. There is one Undo for the whole font: in a letter the steps of other letters are pale, and
//! going back takes them along.

use std::rc::Rc;

use egui::{Align2, FontId, ScrollArea, pos2, vec2};
use glyphcraft_kit::controls::{fresh, list_row, words, words_in};
use glyphcraft_kit::{Cx, Look, Part, Ui, Value, gap, json, size};
use glyphcraft_widgets::Asked;

const ROW: f32 = 26.0;
/// The most steps listed.
const MOST: usize = 500;

struct Step {
    label: String,
    glyphs: Vec<String>,
    /// How many steps to redo (above the present) or undo (below it) to get there.
    away: usize,
    taken_back: bool,
    /// The font is as this row leaves it in the file.
    saved: bool,
}

#[derive(Default)]
pub struct History {
    list: Asked,
    from: Option<Rc<Value>>,
    steps: Vec<Step>,
    /// How many of the oldest steps the app gave up to save memory.
    dropped: u64,
}

impl Part for History {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if cx.doc().is_none() {
            return;
        }
        self.read(ui, cx);
        if self.steps.len() <= 1 {
            ui.label(egui::RichText::new("No steps yet").color(Look::of(ui).quiet));
            return;
        }
        let open = cx.letter();
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        ScrollArea::vertical().auto_shrink(false).show_rows(ui, ROW, self.steps.len() + usize::from(self.dropped > 0), |ui, seen| {
            for at in seen {
                let Some(step) = self.steps.get(at) else {
                    let say = if self.dropped == 1 { "1 older step dropped".to_owned() } else { format!("{} older steps dropped", self.dropped) };
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), egui::Sense::hover());
                    words(ui, rect.shrink2(vec2(gap::S, 0.0)), &say, Look::of(ui).quiet);
                    continue;
                };
                let present = step.away == 0 && !step.taken_back;
                let (rect, response) = list_row(ui, ("step", at), present, ROW);
                let look = Look::of(ui);
                let elsewhere = open.is_some_and(|open| !step.glyphs.is_empty() && !step.glyphs.iter().any(|glyph| glyph == open));
                let colour = if step.taken_back || elsewhere { look.quiet } else { look.text };
                // At the right the glyph of the step, and before it a dot for the saved state.
                let what = match step.glyphs.as_slice() {
                    [] => String::new(),
                    [one] => one.clone(),
                    [first, rest @ ..] => format!("{first} +{}", rest.len()),
                };
                let font = FontId::proportional(size::SMALL);
                let wide = ui.painter().layout_no_wrap(what.clone(), font.clone(), look.quiet).size().x.min(rect.width() * 0.4);
                words_in(ui, rect.with_min_x(rect.right() - wide), &what, font, look.quiet, Align2::RIGHT_CENTER);
                let mut end = rect.right() - wide - gap::S;
                if step.saved {
                    let dot = pos2(end - 3.0, rect.center().y);
                    ui.painter().circle_filled(dot, 3.0, look.hold);
                    let hover = ui.interact(egui::Rect::from_center_size(dot, vec2(10.0, ROW)), ui.scope_id().with("saved"), egui::Sense::hover());
                    hover.on_hover_text("Saved");
                    end -= 6.0 + gap::S;
                }
                words(ui, rect.with_max_x(end), &step.label, colour);
                if response.clicked() && fresh(ui) && !present {
                    let command = if step.taken_back { "edit.redo" } else { "edit.undo" };
                    cx.run(command, json!({"steps": step.away}));
                }
            }
        });
    }
}

impl History {
    fn read(&mut self, ui: &Ui, cx: &Cx<'_>) {
        // A drag changes the font in each step of the pointer.
        if self.from.is_some() && ui.input(|input| input.pointer.any_down()) {
            return;
        }
        let Some(answer) = self.list.get(ui, cx, "edit.history", &json!({"limit": MOST})) else { return };
        if self.from.as_ref().is_some_and(|from| Rc::ptr_eq(from, &answer.value)) {
            return;
        }
        let list = |key: &str| answer[key].as_array().map(Vec::as_slice).unwrap_or_default();
        let (done, taken_back) = (list("steps"), list("redo"));
        // Where the saved font is: `current`, or the step that keeps it.
        let saved = answer["savedAt"].as_str().unwrap_or_default();
        let kept = |key: &str| saved.strip_prefix(key).and_then(|at| at.parse::<usize>().ok());
        let glyphs = |step: &Value| -> Vec<String> {
            step["changes"]["glyphs"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
        };
        let label = |step: &Value| step["label"].as_str().unwrap_or_default().to_owned();
        self.steps.clear();
        for (at, step) in taken_back.iter().enumerate().rev() {
            let saved = kept("redo:") == Some(at);
            self.steps.push(Step { label: label(step), glyphs: glyphs(step), away: at + 1, taken_back: true, saved });
        }
        // The row of a step stands for the font after it. An undo step keeps the font before it, so a saved one marks the
        // row below.
        for (at, step) in done.iter().enumerate() {
            let saved = if at == 0 { saved == "current" } else { kept("undo:") == Some(at - 1) };
            self.steps.push(Step { label: label(step), glyphs: glyphs(step), away: at, taken_back: false, saved });
        }
        // The font before the first step, where all of them are listed.
        let count = answer["undoCount"].as_u64().unwrap_or(0);
        let all = usize::try_from(count).ok() == Some(done.len());
        self.dropped = if all { answer["dropped"].as_u64().unwrap_or(0) } else { 0 };
        if all && self.dropped == 0 {
            let saved = if done.is_empty() { saved == "current" } else { kept("undo:") == Some(done.len() - 1) };
            self.steps.push(Step { label: "Opened".to_owned(), glyphs: Vec::new(), away: done.len(), taken_back: false, saved });
        }
        self.from = Some(answer.value);
    }
}
