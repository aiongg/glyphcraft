//! 20.1.4 History: the steps of the font, the newest on top, and those taken back above them. A click goes to the font as
//! it was after that step. In an open letter it lists the steps of that letter, and a click leaves all other letters alone.

use std::collections::HashSet;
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
    /// What it changed, as it stands at the right.
    what: String,
    /// How many steps to redo (above the present) or undo (below it) to get there.
    away: usize,
    taken_back: bool,
    /// The font is as this row leaves it in the file.
    saved: bool,
    /// Taken back for the whole font, in the list of a letter.
    of_font: bool,
}

#[derive(Default)]
pub struct History {
    list: Asked,
    from: Option<Rc<Value>>,
    /// The letter whose steps these are; `None` for those of the whole font.
    letter: Option<String>,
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
            let say = if self.letter.is_some() { "No steps in this letter yet" } else { "No steps yet" };
            ui.label(egui::RichText::new(say).color(Look::of(ui).quiet));
            return;
        }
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
                let colour = if step.taken_back { look.quiet } else { look.text };
                // At the right what the step changed, and before it a dot for the saved state.
                let font = FontId::proportional(size::SMALL);
                let wide = ui.painter().layout_no_wrap(step.what.clone(), font.clone(), look.quiet).size().x.min(rect.width() * 0.4);
                words_in(ui, rect.with_min_x(rect.right() - wide), &step.what, font, look.quiet, Align2::RIGHT_CENTER);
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
                    // A step of the font that Redo brings back in a letter is none of the letter's own.
                    let own = self.letter.as_ref().filter(|_| !step.of_font);
                    let params = own.map_or_else(|| json!({"steps": step.away}), |letter| json!({"steps": step.away, "glyph": letter}));
                    cx.run(command, params);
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
        let letter = cx.letter_with_steps();
        let asked = letter.map_or_else(|| json!({"limit": MOST}), |letter| json!({"limit": MOST, "glyph": letter}));
        let Some(answer) = self.list.get(ui, cx, "edit.history", &asked) else { return };
        // The last answer stands until the one for another letter is there.
        if *answer.asked != asked || self.from.as_ref().is_some_and(|from| Rc::ptr_eq(from, &answer.value)) {
            return;
        }
        self.letter = letter.map(str::to_owned);
        if self.letter.is_some() {
            self.read_letter(&answer, cx);
        } else {
            self.read_font(&answer);
        }
        self.from = Some(answer.value);
    }

    /// The steps of the open letter. Those taken back that Redo can't bring back any more are left out.
    fn read_letter(&mut self, answer: &Value, cx: &Cx<'_>) {
        let list = |key: &str| answer[key].as_array().map(Vec::as_slice).unwrap_or_default();
        let label = |step: &Value| step["label"].as_str().unwrap_or_default().to_owned();
        let what = |whole: bool| if whole { "Whole font".to_owned() } else { String::new() };
        let is = |step: &Value, key: &str| step[key].as_bool() == Some(true);
        self.steps.clear();
        let taken_back = list("redo");
        for (at, step) in taken_back.iter().enumerate().rev() {
            self.steps.push(Step { label: label(step), what: String::new(), away: at + 1, taken_back: true, saved: false, of_font: false });
        }
        if let Some(entry) = cx.font_redo().filter(|_| taken_back.is_empty()) {
            let label = entry.label.to_string();
            self.steps.push(Step { label, what: what(entry.whole), away: 1, taken_back: true, saved: false, of_font: true });
        }
        // Such as a kerning value: a change of the font that belongs to this letter.
        let undo = cx.doc().into_iter().flat_map(|doc| &doc.history.undo);
        let made_here: HashSet<u64> = undo.filter(|entry| entry.made_in.is_some()).map(|entry| entry.step).collect();
        let done = list("steps");
        for (at, step) in done.iter().filter(|step| !is(step, "takenBack")).enumerate() {
            let what = what(is(step, "whole") && !step["step"].as_u64().is_some_and(|step| made_here.contains(&step)));
            self.steps.push(Step { label: label(step), what, away: at, taken_back: false, saved: false, of_font: false });
        }
        self.dropped = if done.len() < MOST { answer["dropped"].as_u64().unwrap_or(0) } else { 0 };
        if done.len() < MOST && self.dropped == 0 {
            let away = done.iter().filter(|step| !is(step, "takenBack")).count();
            self.steps.push(Step { label: "Opened".to_owned(), what: String::new(), away, taken_back: false, saved: false, of_font: false });
        }
    }

    fn read_font(&mut self, answer: &Value) {
        let list = |key: &str| answer[key].as_array().map(Vec::as_slice).unwrap_or_default();
        let (done, taken_back) = (list("steps"), list("redo"));
        // Where the saved font is: `current`, or the step that keeps it.
        let saved = answer["savedAt"].as_str().unwrap_or_default();
        let kept = |key: &str| saved.strip_prefix(key).and_then(|at| at.parse::<usize>().ok());
        let what = |step: &Value| {
            let glyphs: Vec<&str> = step["changes"]["glyphs"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            match glyphs.as_slice() {
                [] => String::new(),
                [one] => (*one).to_owned(),
                [first, rest @ ..] => format!("{first} +{}", rest.len()),
            }
        };
        let label = |step: &Value| step["label"].as_str().unwrap_or_default().to_owned();
        self.steps.clear();
        for (at, step) in taken_back.iter().enumerate().rev() {
            let saved = kept("redo:") == Some(at);
            self.steps.push(Step { label: label(step), what: what(step), away: at + 1, taken_back: true, saved, of_font: false });
        }
        // The row of a step stands for the font after it. An undo step keeps the font before it, so a saved one marks the
        // row below.
        for (at, step) in done.iter().enumerate() {
            let saved = if at == 0 { saved == "current" } else { kept("undo:") == Some(at - 1) };
            self.steps.push(Step { label: label(step), what: what(step), away: at, taken_back: false, saved, of_font: false });
        }
        // The font before the first step, where all of them are listed.
        let count = answer["undoCount"].as_u64().unwrap_or(0);
        let all = usize::try_from(count).ok() == Some(done.len());
        self.dropped = if all { answer["dropped"].as_u64().unwrap_or(0) } else { 0 };
        if all && self.dropped == 0 {
            let saved = if done.is_empty() { saved == "current" } else { kept("undo:") == Some(done.len() - 1) };
            self.steps.push(Step { label: "Opened".to_owned(), what: String::new(), away: done.len(), taken_back: false, saved, of_font: false });
        }
    }
}
