//! The middle of Export: the files, what stops them, how far an export is and what came of it.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Color32, Rect, Ui, pos2, vec2};
use serde_json::json;

use super::{ByHand, FOLDERS, Files, FilesWords, Outcome, Plan, label, listed, plan, steps, varies, version};
use crate::places::edit::checks::blending;
use crate::places::kit::panel::{self, Button, Row, Section};
use crate::places::kit::{self, Chip};
use crate::places::release::parts;
use crate::places::release::work::Running;
use crate::places::shared::line::Line;
use crate::places::shared::weights::Weight;
use crate::places::tokens::{Look, font, part};
use crate::places::weights::faults::{self, What};
use crate::places::weights::pane::tell;
use crate::places::weights::{self, WeightsWords};
use crate::places::{PlaceCx, Seen};

/// Most files, glyphs and messages a list shows.
const SHOWN: usize = 200;
const LETTERS: usize = 80;
const MESSAGES: usize = 12;
/// The letters that stand for a style, their size, and the room they have.
const SAMPLE: &str = "Ag";
const SAMPLE_SIZE: f32 = 24.0;
const SAMPLE_WIDE: f32 = 40.0;
/// The size of the glyphs that have no drawing, and of those that do not blend.
const EMPTY_GLYPH: f32 = 24.0;
const PROBLEM_GLYPH: f32 = 40.0;

impl Files {
    /// Draws the middle, and has the files worked out again when something changed.
    pub fn page(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<FilesWords>();
        let question = self.question(cx);
        let (asked, folder) = (steps(self.formats, question.vary), self.folder.clone());
        if self.running.is_none() {
            self.plan.keep(cx, ui.ctx(), &question, "release plan", move |session, desk| plan(session, desk, asked, folder));
        }
        let fresh = self.plan.fresh(&question);
        panel::body(ui, "export.page", |ui| {
            // One thing at a time: nobody has to look for a question, or for how far the files are.
            if let Some(now) = &self.running {
                ui.add_space(part::L);
                Section::bare(ui, "export.progress", |ui| progress(ui, &now.running, &words));
            } else if FOLDERS && self.asks.is_some_and(|of| of == version(cx)) {
                ui.add_space(part::L);
                Section::bare(ui, "export.empty", |ui| self.ask_empty(ui, cx, &words));
            } else {
                self.test_came(ui, cx, &words);
                self.came(ui, cx, &words);
                self.stops(ui, cx, &words, fresh);
                self.list(ui, cx, &words, fresh);
            }
        });
    }

    /// What becomes of the glyphs without a drawing.
    fn ask_empty(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &FilesWords) {
        let (empty, in_code) = self.plan.last().map(|plan| (plan.empty.clone(), plan.in_code.clone())).unwrap_or_default();
        panel::over_list(ui, &words.empty.fill(&[("n", empty.len().to_string().as_str())]), "");
        let chips: Vec<Chip> = empty.iter().take(LETTERS).map(|name| chip(cx, name)).collect();
        let picked = kit::chips(ui, "release.empty", &cx.view, cx.ink, &chips, EMPTY_GLYPH, |_| ());
        and_more(ui, empty.len(), LETTERS, words);
        if !in_code.is_empty() {
            parts::note(ui, &words.in_code.fill(&[("letters", listed(&cx.view.doc, &in_code, words).as_str())]));
        }
        let mut buttons: Vec<(Option<bool>, Button<'_>)> = Vec::new();
        if in_code.is_empty() {
            buttons.push((Some(true), Button::new(words.leave_out.as_str()).main()));
        } else if in_code.len() < empty.len() {
            buttons.push((Some(true), Button::new(words.leave_others.as_str()).main()));
        }
        buttons.push((Some(false), Button::new(words.export_anyway.as_str())));
        buttons.push((None, Button::new(words.cancel.as_str())));
        let pressed = side_by_side(ui, buttons.iter().map(|(_, button)| *button)).and_then(|nth| buttons.get(nth)).map(|(leave_out, _)| *leave_out);
        if let Some(answer) = pressed {
            self.asks = None;
            if let Some(leave_out) = answer {
                self.decided = Some((version(cx), leave_out));
                self.write(ui, cx);
            }
        } else if let Some(name) = picked {
            cx.open_in_edit(Seen::letter(&name));
        }
    }

    /// What came of the last test font.
    fn test_came(&self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &FilesWords) {
        let Some(last) = self.tested.as_ref().filter(|l| l.of.0 == cx.view.doc.id) else { return };
        let out = &last.outcome;
        if out.stopped && out.installed.is_empty() {
            return;
        }
        Section::new("export.test", words.test.as_str()).show(ui, cx, |ui, cx| {
            let head = match out.installed.is_empty() {
                true => words.not_installed.as_str().to_string(),
                false => words.installed.fill(&[("font", cx.view.doc.font.family_name.as_str())]),
            };
            came_of(ui, out, &head, words);
            show_folder(ui, cx, out.installed.first(), words);
        });
    }

    /// What came of the last export.
    fn came(&self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &FilesWords) {
        let Some(last) = self.last.as_ref().filter(|l| l.of.0 == cx.view.doc.id) else { return };
        let out = &last.outcome;
        Section::new("export.last", words.last.as_str()).show(ui, cx, |ui, cx| {
            came_of(ui, out, &words.exported.fill(&[("n", out.files.len().to_string().as_str())]), words);
            if out.stopped {
                parts::note(ui, words.stopped.as_str());
            }
            if last.of != version(cx) {
                parts::note(ui, words.changed.as_str());
            }
            show_folder(ui, cx, out.files.first().map(|file| &file.path), words);
        });
    }

    /// What stops files from being written, and the ways out of it. The number of errors is in the panel. `fresh`: that is
    /// known of the font as it is now.
    fn stops(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &FilesWords, fresh: bool) {
        let Some(plan) = self.plan.last().filter(|p| !p.blockers.is_empty()) else { return };
        let by_hand = &mut self.by_hand;
        Section::new("export.problems", words.problems.as_str()).show(ui, cx, |ui, cx| {
            let letters = plan.letters();
            if !letters.is_empty() {
                unblended(ui, cx, plan, letters, by_hand, words, fresh);
            }
            let messages = plan.messages();
            for message in messages.iter().take(MESSAGES) {
                parts::lines(ui, message, font(part::TEXT), Look::of(ui).bad);
            }
            and_more(ui, messages.len(), MESSAGES, words);
        });
    }

    /// The files, each with a sample of its style, and its size once it was written. One that is not written stays, quiet,
    /// with the reason in place of its size.
    fn list(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &FilesWords, fresh: bool) {
        let doc = Rc::clone(&cx.view.doc);
        let family = self.family.of(&doc);
        let asked = !steps(self.formats, varies(cx)).is_empty();
        let written = self.last.as_ref().filter(|last| last.of == version(cx)).map(|last| last.outcome.files.as_slice()).unwrap_or_default();
        let (plan, folder, failure) = (self.plan.last(), &self.folder, self.plan.failure());
        let count = plan.map_or(0, |plan| plan.written().count());
        Section::new("export.files", words.files.as_str()).count(count).show(ui, cx, |ui, cx| {
            if !asked {
                panel::empty(ui, words.no_format.as_str());
                return;
            }
            if let Some(why) = failure {
                parts::told(ui, "check", why, font(part::TEXT), Look::of(ui).bad);
                return;
            }
            let Some(plan) = plan else {
                panel::empty(ui, words.checking.as_str());
                return;
            };
            if plan.files.is_empty() {
                panel::empty(ui, if fresh { words.no_files.as_str() } else { words.checking.as_str() });
                return;
            }
            if let Some(folder) = folder {
                let there = if plan.there > 0 { words.there.fill(&[("n", plan.there.to_string().as_str())]) } else { String::new() };
                panel::over_list(ui, &folder.to_string_lossy(), &there);
            }
            let letters = parts::own_letters(&doc, SAMPLE).unwrap_or_else(|| vec![Arc::clone(&cx.focus.glyph)]);
            panel::list(ui, |ui| {
                for (nth, file) in plan.files.iter().take(SHOWN).enumerate() {
                    let of = |style: &&weights::family::Style| {
                        let instance = style.instance.and_then(|index| Some((index, doc.font.instances.get(index)?)));
                        instance.is_some_and(|(index, instance)| label(index, instance) == file.style)
                    };
                    let weight = family.styles.iter().find(of).map(|style| &style.weight).or(cx.view.weight());
                    let look = Look::of(ui);
                    let ink = if file.why.is_none() { look.ink } else { look.quiet };
                    let paint = |ui: &Ui, room: Rect| {
                        if let Some(weight) = weight {
                            sample(ui, cx, weight, &letters, room, ink);
                        }
                    };
                    let name = match (file.name.as_str(), file.style.as_str()) {
                        ("", "") => words.variable.as_str(),
                        ("", style) => style,
                        (name, _) => name,
                    };
                    let why = file.why.as_ref().map(|why| why.says(&doc, words));
                    let said = why.as_deref().unwrap_or_default();
                    let size = written.iter().find(|one| one.name == *name).filter(|_| why.is_none()).map(|one| weigh(one.bytes)).unwrap_or_default();
                    let face = font(part::TEXT);
                    let wide = kit::lay(ui.painter(), said, face.clone(), ink).size().x.ceil().min(ui.available_width() / 2.0);
                    let named = |ui: &Ui, room: Rect| kit::lay_line(ui, room.left_center(), name, face.clone(), ink, room.width());
                    let reason = |ui: &Ui, room: Rect| kit::lay_line(ui, room.left_center(), said, face.clone(), ink, room.width());
                    let mut row = Row::new(("file", nth), name).high(part::file()).paint(SAMPLE_WIDE, &paint).quiet(&size);
                    if why.is_some() {
                        row = row.writes(&named).end(wide + part::XS, &reason);
                    }
                    let response = row.show(ui).0;
                    if why.is_some() {
                        let _ = response.on_hover_text(said);
                    }
                }
            });
            and_more(ui, plan.files.len(), SHOWN, words);
        });
    }
}

/// The glyphs that do not blend: each leads to its drawing or to what is wrong, and one button repairs those that need
/// nobody to draw.
fn unblended(ui: &mut Ui, cx: &mut PlaceCx<'_>, plan: &Plan, letters: Vec<Arc<str>>, by_hand: &mut Option<ByHand>, words: &FilesWords, fresh: bool) {
    panel::over_list(ui, words.blend.as_str(), "");
    let chips: Vec<Chip> = letters.iter().take(LETTERS).map(|name| chip(cx, name)).collect();
    if let Some(name) = kit::chips(ui, "release.stops", &cx.view, cx.ink, &chips, PROBLEM_GLYPH, |_| ()) {
        cx.open_in_edit(Seen::letter(&name));
    }
    and_more(ui, letters.len(), LETTERS, words);
    let doc = Rc::clone(&cx.view.doc);
    let (repaired, left): (Vec<Arc<str>>, Vec<Arc<str>>) = letters.into_iter().partition(|name| plan.matchable.contains(name));
    let known = by_hand.take().filter(|known| Arc::ptr_eq(&known.font, &doc.font) && known.of == left);
    let known = known.unwrap_or_else(|| {
        let told = what_is_wrong(cx, &left, &Env::of(ui).words::<WeightsWords>());
        ByHand { font: Arc::clone(&doc.font), of: left, told }
    });
    panel::list(ui, |ui| {
        for (name, why) in known.told.iter().take(MESSAGES) {
            let text = words.why.fill(&[("letter", doc.show(name).as_str()), ("why", why.as_str())]);
            if Row::new(("why", &**name), &text).show(ui).1.is_some() {
                cx.go(weights::DEF.id, json!({ "glyph": &**name, "view": "letter" }));
            }
        }
    });
    and_more(ui, known.told.len(), MESSAGES, words);
    blending::button(ui, cx, &repaired, false, fresh);
    *by_hand = Some(known);
}

/// What is wrong with each of `letters`, which no order and no first point makes match.
fn what_is_wrong(cx: &mut PlaceCx<'_>, letters: &[Arc<str>], words: &WeightsWords) -> Vec<(Arc<str>, String)> {
    let doc = Rc::clone(&cx.view.doc);
    let mut out = Vec::new();
    for name in letters.iter().take(LETTERS) {
        let Some(glyph) = doc.font.glyph(name) else { continue };
        let faults = faults::of_one(cx, glyph);
        let worst = faults.iter().find(|f| f.begins_again() || matches!(f.what, What::Anchors(_))).or_else(|| faults.first());
        if let Some(fault) = worst {
            out.push((Arc::clone(name), tell(words, &doc, fault)));
        }
    }
    out
}

fn chip(cx: &PlaceCx<'_>, name: &Arc<str>) -> Chip {
    Chip { name: Arc::clone(name), under: cx.view.doc.show(name), loose: true, tip: name.to_string(), ..Chip::default() }
}

/// `letters` at `weight`, from the left of `room`.
fn sample(ui: &Ui, cx: &PlaceCx<'_>, weight: &Weight, letters: &[Arc<str>], room: Rect, colour: Color32) {
    parts::set(ui, cx, &Line::at(&cx.view, weight, letters), room, SAMPLE_SIZE, colour);
}

/// The size of a file in words.
fn weigh(bytes: u64) -> String {
    let kb = bytes as f64 / 1_000.0;
    if kb < 1_000.0 { format!("{:.0} KB", kb.max(1.0)) } else { format!("{:.1} MB", kb / 1_000.0) }
}

/// Buttons beside each other from the left, each as wide as its words. Gives the place of the one that was pressed.
fn side_by_side<'a>(ui: &mut Ui, all: impl Iterator<Item = Button<'a>>) -> Option<usize> {
    let row = panel::one(ui);
    let (mut left, mut pressed) = (row.left(), None);
    for (nth, button) in all.enumerate() {
        let at = Rect::from_min_size(pos2(left, row.top()), vec2(button.width(ui), row.height()));
        left = at.right() + part::S;
        if button.show(ui, at).clicked() {
            pressed = Some(nth);
        }
    }
    pressed
}

fn and_more(ui: &mut Ui, count: usize, shown: usize, words: &FilesWords) {
    if count > shown {
        parts::note(ui, &words.more.fill(&[("n", (count - shown).to_string().as_str())]));
    }
}

/// The styles that are not among the files.
fn left_out(ui: &mut Ui, styles: &[String], words: &FilesWords) {
    if !styles.is_empty() {
        parts::note(ui, &words.left_out.fill(&[("styles", styles.join(", ").as_str())]));
    }
}

/// `head`, which says how it ended, then the errors, the styles that were left out and the warnings.
fn came_of(ui: &mut Ui, out: &Outcome, head: &str, words: &FilesWords) {
    let look = Look::of(ui);
    parts::told(ui, "head", head, font(part::TEXT), look.text);
    for (nth, error) in out.errors.iter().take(MESSAGES).enumerate() {
        parts::told(ui, nth, error, font(part::TEXT), look.bad);
    }
    and_more(ui, out.errors.len(), MESSAGES, words);
    left_out(ui, &out.left_out, words);
    for warning in out.warnings.iter().take(MESSAGES) {
        parts::note(ui, warning);
    }
    and_more(ui, out.warnings.len(), MESSAGES, words);
}

/// The button that shows the folder `file` is in, where the system can.
fn show_folder(ui: &mut Ui, cx: &mut PlaceCx<'_>, file: Option<&PathBuf>, words: &FilesWords) {
    let Some(file) = file.filter(|_| cx.old_window().opener.can_reveal()) else { return };
    let pressed = side_by_side(ui, std::iter::once(Button::new(words.show.as_str()))).is_some();
    if pressed && let Err(why) = cx.old_window().opener.reveal(file) {
        cx.say(why);
    }
}

/// How far the files are.
fn progress(ui: &mut Ui, running: &Running<Outcome>, words: &FilesWords) {
    let now = running.desk.progress();
    let said = if now.what.is_empty() { words.exporting.as_str().to_string() } else { words.exporting_what.fill(&[("what", now.what.as_str())]) };
    parts::lines(ui, &said, font(part::TEXT), Look::of(ui).text);
    parts::bar(ui, words.exporting.as_str(), now.part());
    if side_by_side(ui, std::iter::once(Button::new(words.stop.as_str()).off(running.desk.stopped()))).is_some() {
        running.desk.stop();
    }
}
