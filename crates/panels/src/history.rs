//! 20.1.4 History: the steps of the font, the newest on top, and those taken back above them. A click goes to the font as
//! it was after that step. In an open letter it lists the steps of that letter, and a click leaves all other letters alone.
//! Each step has in front, drawn in the font, what it was about: a glyph, a kerning group, or `Aa` for more than that.

mod saved_row;

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::{Arc, Weak};

use egui::{Align2, FontId, Rect, ScrollArea, pos2, vec2};
use glyphcraft_kit::controls::{fresh, list_row, words, words_in};
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::{Cx, Look, Part, Ui, Value, Way, Whose, count, gap, icons, json, own, size, t, told_as};
use glyphcraft_widgets::Asked;
use saved_row::Listed;

const ROW: f32 = 28.0;
/// The width of the picture in front of a step.
const FRONT: f32 = 30.0;
/// The size of the letters in it.
const EM: f32 = 18.0;
/// The most steps listed.
const MOST: usize = 500;

/// What stands in front of a step.
#[derive(Default)]
enum Picture {
    /// The state the font was opened in.
    #[default]
    Opened,
    /// Glyphs side by side, with what they stand for.
    Drawn(Vec<String>, String),
    /// Words, where the font lacks a letter of them.
    Words(String),
}

#[derive(Default)]
struct Step {
    label: String,
    picture: Picture,
    /// How many steps to redo (above the present) or undo (below it) to get there: first those of the whole font, then those of
    /// the letter alone.
    of_font: usize,
    of_letter: usize,
    taken_back: bool,
    /// The file has the font, or the letter whose steps these are, as this row leaves it.
    saved: bool,
    by_script: bool,
}

/// Turns what a step was about into its picture; a letter is looked up in the font once.
struct Pictures<'a> {
    doc: &'a DocState,
    letters: HashMap<char, Option<String>>,
}

impl<'a> Pictures<'a> {
    fn new(doc: &'a DocState) -> Self {
        Pictures { doc, letters: HashMap::new() }
    }

    /// Of a step that says which glyph it was `about`, or the first side of the pair it `kerned`.
    fn of(&mut self, step: &Value) -> Picture {
        let font = &self.doc.font;
        let glyph = |name: &str| font.glyph(name).map(|_| Picture::Drawn(vec![name.to_owned()], name.to_owned()));
        if let Some(found) = step["about"].as_str().and_then(glyph) {
            return found;
        }
        if let Some(several) = step["about"].as_array() {
            let names: Vec<String> =
                several.iter().filter_map(Value::as_str).filter(|name| font.glyph(name).is_some()).take(3).map(str::to_owned).collect();
            if !names.is_empty() {
                let said = names.join(" ");
                return Picture::Drawn(names, said);
            }
        }
        match step["kerned"].as_str() {
            Some(side) => match side.strip_prefix('@') {
                Some(group) => {
                    let group = group.trim_start_matches("MMK_L_").trim_start_matches("MMK_R_");
                    self.words(&format!("@{group}"))
                }
                None => glyph(side).unwrap_or_else(|| Picture::Words(side.to_owned())),
            },
            None => self.words("Aa"),
        }
    }

    fn words(&mut self, words: &str) -> Picture {
        let font = &self.doc.font;
        let mut names = Vec::new();
        for letter in words.chars().take(4) {
            let name = self
                .letters
                .entry(letter)
                .or_insert_with(|| font.glyphs.iter().find(|glyph| glyph.unicodes.contains(&u32::from(letter))).map(|glyph| glyph.name.to_string()));
            let Some(name) = name else { return Picture::Words(words.to_owned()) };
            names.push(name.clone());
        }
        Picture::Drawn(names, words.to_owned())
    }
}

/// The glyphs a step of a letter changed when they are only ones the letter is made of: a name, or a list of several.
fn within(step: &Value) -> Vec<&str> {
    step.as_str().into_iter().chain(step.as_array().into_iter().flatten().filter_map(Value::as_str)).collect()
}

/// The glyphs of `names` side by side in the middle of `room`.
fn draw(ui: &Ui, cx: &Cx<'_>, room: Rect, names: &[String], colour: egui::Color32) {
    let Some((doc, master)) = cx.doc().zip(cx.master()) else { return };
    let width = |name: &String| doc.font.glyph(name).and_then(|glyph| glyph.layer(master)).map_or(0.0, |layer| layer.width as f32);
    let total: f32 = names.iter().map(width).sum();
    let scale = (EM / f32::from(doc.font.units_per_em.max(1))).min(room.width() / total.max(1.0));
    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(room));
    let mut at = pos2(room.center().x - total * scale / 2.0, room.center().y + EM * 0.3);
    for name in names {
        cx.letters.paint(&painter, doc, name, master, at, scale, colour);
        at.x += width(name) * scale;
    }
}

/// A sign at the end of a row, whose right is at `end`, counted from the left; returns where the next one ends.
fn sign(ui: &Ui, row: Rect, end: f32, icon: &str, say: &'static str) -> f32 {
    let place = Rect::from_center_size(pos2(end - size::ICON / 2.0, row.center().y), vec2(size::ICON, size::ICON));
    let place = Way::of(row).rect(place);
    icons::paint(ui.painter(), place.center(), icon, size::ICON, Look::of(ui).icon);
    let id = ui.scope_id().with((icon, row.top().to_bits()));
    ui.interact(place, id, egui::Sense::hover()).on_hover_text(t(say));
    end - size::ICON - gap::xs()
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
    /// The font in the file when the steps were asked for, and the newest step.
    saved: Weak<Font>,
    newest: Option<u64>,
}

impl Part for History {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if cx.doc().is_none() {
            return;
        }
        self.read(ui, cx);
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        ScrollArea::vertical().auto_shrink(false).show_rows(ui, size::row(ROW), self.steps.len() + usize::from(self.dropped > 0), |ui, seen| {
            for at in seen {
                let Some(step) = self.steps.get(at) else {
                    let dropped = usize::try_from(self.dropped).unwrap_or(usize::MAX);
                    let say = count!(dropped, "{n} older step dropped", "{n} older steps dropped");
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::row(ROW)), egui::Sense::hover());
                    words(ui, rect.shrink2(vec2(gap::s(), 0.0)), say, Look::of(ui).quiet);
                    continue;
                };
                let present = step.of_font + step.of_letter == 0;
                let (rect, response) = list_row(ui, ("step", at), present, size::row(ROW));
                let way = Way::of(rect);
                let label = told_as(&step.label);
                response.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, present, label.shown()));
                let look = Look::of(ui);
                let (colour, ink) = if step.taken_back { (look.quiet, look.quiet) } else { (look.text, look.ink) };
                let front = way.rect(rect.with_max_x(rect.left() + FRONT));
                match &step.picture {
                    Picture::Opened => icons::paint(ui.painter(), front.center(), "folder", size::ICON, look.icon),
                    Picture::Drawn(names, about) => {
                        draw(ui, cx, front, names, ink);
                        ui.interact(front, ui.scope_id().with(("front", at)), egui::Sense::hover()).on_hover_text(about);
                    }
                    Picture::Words(words) => words_in(ui, front, own(words), FontId::proportional(size::WORDS), colour, Align2::CENTER_CENTER),
                }
                let mut end = rect.right();
                if step.saved {
                    end = sign(ui, rect, end, "save", "Saved");
                }
                if step.by_script {
                    end = sign(ui, rect, end, "script", "By a script or an agent");
                }
                words(ui, way.rect(rect.with_min_x(rect.left() + FRONT + gap::s()).with_max_x(end)), &label, colour);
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
        // Saving is no new state of the font, but another step has the sign then. Nor is the end of a dialog, whose preview
        // becomes a step.
        if let Some(doc) = cx.doc() {
            let newest = doc.history.undo.last().map(|entry| entry.step);
            if newest != self.newest || !std::ptr::eq(self.saved.as_ptr(), Arc::as_ptr(&doc.saved)) {
                (self.saved, self.newest) = (Arc::downgrade(&doc.saved), newest);
                self.list.forget();
            }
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
            self.read_font(&answer, cx);
        }
        self.from = Some(answer.value);
    }

    /// The steps of the open letter. Those taken back that Redo can't bring back any more are left out.
    fn read_letter(&mut self, answer: &Value, cx: &Cx<'_>) {
        let (Some(doc), Some(letter)) = (cx.doc(), self.letter.clone()) else { return };
        let list = |key: &str| answer[key].as_array().map(Vec::as_slice).unwrap_or_default();
        let label = |step: &Value| step["label"].as_str().unwrap_or_default().to_owned();
        let is = |step: &Value, key: &str| step[key].as_bool() == Some(true);
        let mut pictures = Pictures::new(doc);
        let own = json!({ "about": letter });
        // A step that changed only glyphs this letter is made of is about those.
        let about = |step: &Value| step.get("in").map_or_else(|| own.clone(), |other| json!({ "about": other }));
        self.steps.clear();
        let font_redo = Whose::Letter(letter.clone()).font_redo(doc);
        let done = list("steps");
        let live: Vec<&Value> = done.iter().filter(|step| !is(step, "takenBack")).collect();
        let number = |step: &Value| step["step"].as_u64();
        // What Redo of the whole font brings back is in the letter's own list too.
        let redo: Vec<&Value> = list("redo").iter().filter(|step| !font_redo.iter().any(|entry| Some(entry.step) == number(step))).collect();
        let again = font_redo.iter().map(|entry| entry.step).chain(redo.iter().filter_map(|step| number(step)));
        let listed = Listed {
            letter: &letter,
            own: done.iter().filter_map(|step| Some((number(step)?, within(&step["in"])))).collect(),
            rows: live.iter().rev().filter_map(|step| number(step)).chain(again).collect(),
            done: live.len(),
        };
        let saved = listed.saved(doc);
        // How many rows there are below one that Redo brings back.
        let below = |at: usize| live.len() + at;
        for (at, step) in redo.iter().copied().enumerate().rev() {
            let (of_font, of_letter) = (font_redo.len(), at + 1);
            let by_script = is(step, "byScript");
            self.steps.push(Step {
                label: label(step),
                picture: pictures.of(&about(step)),
                of_font,
                of_letter,
                taken_back: true,
                saved: saved == Some(below(of_font + of_letter)),
                by_script,
            });
        }
        for (at, entry) in font_redo.iter().enumerate().rev() {
            let whole = entry.whole && entry.made_in.is_none();
            let picture = pictures.of(if whole { &Value::Null } else { &own });
            let by_script = doc.history.outside.contains(&entry.step);
            let saved = saved == Some(below(at + 1));
            self.steps.push(Step { label: entry.label.to_string(), picture, of_font: at + 1, of_letter: 0, taken_back: true, saved, by_script });
        }
        // Such as a kerning value: a change of the font that belongs to this letter.
        let made_here: HashSet<u64> = doc.history.undo.iter().filter(|entry| entry.made_in.is_some()).map(|entry| entry.step).collect();
        // The newest step of the font goes as a whole when it can't go for this letter alone.
        let whole_first = usize::from(answer["blocked"].is_object() && is(&answer["next"], "newest"));
        let away = |at: usize| (at.min(whole_first), at.saturating_sub(whole_first));
        for (at, step) in live.iter().enumerate() {
            let whole = is(step, "whole") && !step["step"].as_u64().is_some_and(|step| made_here.contains(&step));
            let picture = pictures.of(&if whole && step["in"].is_null() { Value::Null } else { about(step) });
            let (of_font, of_letter) = away(at);
            let (saved, by_script) = (saved == Some(live.len() - at), is(step, "byScript"));
            self.steps.push(Step { label: label(step), picture, of_font, of_letter, taken_back: false, saved, by_script });
        }
        self.dropped = if done.len() < MOST { answer["dropped"].as_u64().unwrap_or(0) } else { 0 };
        if done.len() < MOST && self.dropped == 0 {
            let (of_font, of_letter) = away(live.len());
            // The row stands for all that the font has been until the first step of this letter.
            self.steps.push(Step { label: "Opened".to_owned(), of_font, of_letter, saved: saved == Some(0), ..Step::default() });
        }
    }

    fn read_font(&mut self, answer: &Value, cx: &Cx<'_>) {
        let Some(doc) = cx.doc() else { return };
        let list = |key: &str| answer[key].as_array().map(Vec::as_slice).unwrap_or_default();
        let (done, taken_back) = (list("steps"), list("redo"));
        let gone = |step: &Value| step["takenBack"].as_bool() == Some(true);
        // Where the saved font is: `current`, or the step that keeps it. A row is no state the font has been in once a letter
        // took back a step below it, but for those above the place where it did so.
        let saved = answer["savedAt"].as_str().unwrap_or_default();
        let mut since = doc.history.undo.iter().rev().take_while(|entry| entry.takes_back.is_some() || !Arc::ptr_eq(&entry.font, &doc.saved));
        let in_turn = !done.iter().any(gone) || since.all(|entry| entry.takes_back.is_none());
        let kept = saved.strip_prefix("undo:").filter(|_| in_turn).and_then(|at| at.parse::<usize>().ok());
        let mut pictures = Pictures::new(doc);
        let mut row = |step: &Value, of_font, taken_back, saved| {
            let label = step["label"].as_str().unwrap_or_default().to_owned();
            let by_script = step["byScript"].as_bool() == Some(true);
            Step { label, picture: pictures.of(step), of_font, of_letter: 0, taken_back, saved, by_script }
        };
        self.steps.clear();
        for (at, step) in taken_back.iter().enumerate().rev() {
            // Redo leads to the very font its step keeps.
            self.steps.push(row(step, at + 1, true, saved != "current" && step["saved"].as_bool() == Some(true)));
        }
        // The row of a step stands for the font after it. An undo step keeps the font before it, so a saved one marks the
        // row below.
        let live: Vec<(usize, &Value)> = done.iter().enumerate().filter(|(_, step)| !gone(step)).collect();
        let marked = |at: usize| match at.checked_sub(1) {
            None => saved == "current",
            Some(above) => kept.is_some() && live.get(above).map(|(place, _)| *place) == kept,
        };
        for (at, (_, step)) in live.iter().enumerate() {
            self.steps.push(row(step, at, false, marked(at)));
        }
        // The font before the first step, where all of them are listed.
        let count = answer["undoCount"].as_u64().unwrap_or(0);
        let all = usize::try_from(count).ok() == Some(done.len());
        self.dropped = if all { answer["dropped"].as_u64().unwrap_or(0) } else { 0 };
        if all && self.dropped == 0 {
            let saved = marked(live.len());
            self.steps.push(Step { label: "Opened".to_owned(), of_font: live.len(), saved, ..Step::default() });
        }
    }
}
