//! 20.1.4 History: the steps of the font, the newest on top, and those taken back above them. A click goes to the font as
//! it was after that step. In an open letter it lists the steps of that letter, and a click leaves all other letters alone.

use std::collections::HashSet;
use std::rc::Rc;

use egui::{Align2, FontId, ScrollArea, pos2, vec2};
use glyphcraft_kit::controls::{fresh, list_row, words, words_in};
use glyphcraft_kit::{Cx, Look, Part, Ui, Value, Whose, gap, json, size};
use glyphcraft_widgets::Asked;

const ROW: f32 = 26.0;
/// The most steps listed.
const MOST: usize = 500;

struct Step {
    label: String,
    /// What it changed, as it stands at the right.
    what: String,
    /// How many steps to redo (above the present) or undo (below it) to get there: first those of the whole font, then those of
    /// the letter alone.
    of_font: usize,
    of_letter: usize,
    taken_back: bool,
    /// The font is as this row leaves it in the file.
    saved: bool,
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
                let present = step.of_font + step.of_letter == 0;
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
                    if step.of_font > 0 {
                        cx.run(command, json!({"steps": step.of_font}));
                    }
                    if let Some(letter) = self.letter.as_ref().filter(|_| step.of_letter > 0) {
                        cx.run(command, json!({"steps": step.of_letter, "glyph": letter}));
                    }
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
        let whose = letter.map_or(Whose::All, |letter| Whose::Letter(letter.to_owned()));
        let asked = whose.with(json!({ "limit": MOST }));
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
        let (Some(doc), Some(letter)) = (cx.doc(), self.letter.clone()) else { return };
        let list = |key: &str| answer[key].as_array().map(Vec::as_slice).unwrap_or_default();
        let label = |step: &Value| step["label"].as_str().unwrap_or_default().to_owned();
        let what = |whole: bool| if whole { "Whole font".to_owned() } else { String::new() };
        let is = |step: &Value, key: &str| step[key].as_bool() == Some(true);
        self.steps.clear();
        let font_redo = Whose::Letter(letter).font_redo(doc);
        for (at, step) in list("redo").iter().enumerate().rev() {
            let (of_font, of_letter) = (font_redo.len(), at + 1);
            self.steps.push(Step { label: label(step), what: String::new(), of_font, of_letter, taken_back: true, saved: false });
        }
        for (at, entry) in font_redo.iter().enumerate().rev() {
            let (label, what) = (entry.label.to_string(), what(entry.whole && entry.made_in.is_none()));
            self.steps.push(Step { label, what, of_font: at + 1, of_letter: 0, taken_back: true, saved: false });
        }
        // Such as a kerning value: a change of the font that belongs to this letter.
        let made_here: HashSet<u64> = doc.history.undo.iter().filter(|entry| entry.made_in.is_some()).map(|entry| entry.step).collect();
        // The newest step of the font goes as a whole when it can't go for this letter alone.
        let whole_first = usize::from(answer["blocked"].is_object() && is(&answer["next"], "newest"));
        let done = list("steps");
        let live: Vec<&Value> = done.iter().filter(|step| !is(step, "takenBack")).collect();
        let away = |at: usize| (at.min(whole_first), at.saturating_sub(whole_first));
        for (at, step) in live.iter().enumerate() {
            let what = what(is(step, "whole") && !step["step"].as_u64().is_some_and(|step| made_here.contains(&step)));
            let (of_font, of_letter) = away(at);
            self.steps.push(Step { label: label(step), what, of_font, of_letter, taken_back: false, saved: false });
        }
        self.dropped = if done.len() < MOST { answer["dropped"].as_u64().unwrap_or(0) } else { 0 };
        if done.len() < MOST && self.dropped == 0 {
            let (of_font, of_letter) = away(live.len());
            self.steps.push(Step { label: "Opened".to_owned(), what: String::new(), of_font, of_letter, taken_back: false, saved: false });
        }
    }

    fn read_font(&mut self, answer: &Value) {
        let list = |key: &str| answer[key].as_array().map(Vec::as_slice).unwrap_or_default();
        let (done, taken_back) = (list("steps"), list("redo"));
        let gone = |step: &Value| step["takenBack"].as_bool() == Some(true);
        // Where the saved font is: `current`, or the step that keeps it. A row is no state the font has been in once a letter
        // took back a step below it.
        let saved = answer["savedAt"].as_str().unwrap_or_default();
        let in_turn = !done.iter().any(gone);
        let kept = |key: &str| saved.strip_prefix(key).filter(|_| in_turn).and_then(|at| at.parse::<usize>().ok());
        let what = |step: &Value| {
            let glyphs: Vec<&str> = step["changes"]["glyphs"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            match glyphs.as_slice() {
                [] => String::new(),
                [one] => (*one).to_owned(),
                [first, rest @ ..] => format!("{first} +{}", rest.len()),
            }
        };
        let label = |step: &Value| step["label"].as_str().unwrap_or_default().to_owned();
        let row = |label, what, away, taken_back, saved| Step { label, what, of_font: away, of_letter: 0, taken_back, saved };
        self.steps.clear();
        for (at, step) in taken_back.iter().enumerate().rev() {
            self.steps.push(row(label(step), what(step), at + 1, true, kept("redo:") == Some(at)));
        }
        // The row of a step stands for the font after it. An undo step keeps the font before it, so a saved one marks the
        // row below.
        let marked = |at: usize| if at == 0 { saved == "current" } else { kept("undo:") == Some(at - 1) };
        let live: Vec<&Value> = done.iter().filter(|step| !gone(step)).collect();
        for (at, step) in live.iter().enumerate() {
            self.steps.push(row(label(step), what(step), at, false, marked(at)));
        }
        // The font before the first step, where all of them are listed.
        let count = answer["undoCount"].as_u64().unwrap_or(0);
        let all = usize::try_from(count).ok() == Some(done.len());
        self.dropped = if all { answer["dropped"].as_u64().unwrap_or(0) } else { 0 };
        if all && self.dropped == 0 {
            self.steps.push(row("Opened".to_owned(), String::new(), live.len(), false, marked(live.len())));
        }
    }
}
