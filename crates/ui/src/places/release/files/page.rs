//! The middle of Export: the files, how far an export is and what came of it.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use craft::i18n::Lang;
use craft::ui::runtime::env::Env;
use egui::{Color32, Rect, Ui, pos2, vec2};
use glyphcraft_engine::cmd::web_page;

use super::stops::head;
use super::{FOLDERS, Files, FilesWords, Outcome, STALE, breaks, label, plan, steps, varies, version};
use crate::app::plain_text;
use crate::app::tongue::{Tongue, host_of};
use crate::places::kit::panel::{self, Button, Row, Section};
use crate::places::kit::{self, Chip, Icon, Way};
use crate::places::release::parts;
use crate::places::release::work::Running;
use crate::places::shared::line::Line;
use crate::places::shared::weights::Weight;
use crate::places::tokens::{Look, font, part};
use crate::places::weights;
use crate::places::{PlaceCx, Seen};

/// Most files, glyphs and messages a list shows.
const SHOWN: usize = 200;
const LETTERS: usize = 80;
const MESSAGES: usize = 12;
/// The letters that stand for a style, their size, and the room they have.
const SAMPLE: &str = "Ag";
const SAMPLE_SIZE: f32 = 24.0;
const SAMPLE_WIDE: f32 = 40.0;
/// The size of the glyphs that have no drawing.
const EMPTY_GLYPH: f32 = 24.0;

impl Files {
    /// Draws the middle, and has the files worked out again when something changed.
    pub fn page(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<FilesWords>();
        let question = self.question(cx);
        let (asked, styles, folder) = (steps(self.formats, question.vary), question.styles.clone(), self.folder.clone());
        if self.running.is_none() {
            self.plan.keep(cx, ui.ctx(), &question, "release plan", move |session, desk| plan(session, desk, asked, &styles, folder));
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
                self.list(ui, cx, &words, fresh);
            }
        });
    }

    /// What becomes of the glyphs without a drawing.
    fn ask_empty(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &FilesWords) {
        let empty = self.plan.last().map(|plan| plan.empty.clone()).unwrap_or_default();
        panel::over_list(ui, &words.empty.fill(&[("n", Tongue::of(ui).count(empty.len()).as_str())]), "");
        let chips: Vec<Chip> = empty.iter().take(LETTERS).map(|name| chip(cx, name)).collect();
        let picked = kit::chips(ui, "release.empty", &cx.view, cx.ink, &chips, EMPTY_GLYPH, |_| ());
        and_more(ui, empty.len(), LETTERS, words);
        let buttons: [(Option<bool>, Button<'_>); 3] = [
            (Some(true), Button::new(words.leave_out.as_str()).main()),
            (Some(false), Button::new(words.export_anyway.as_str())),
            (None, Button::new(words.cancel.as_str())),
        ];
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
            let ended = match out.installed.is_empty() {
                true => words.not_installed.as_str().to_string(),
                false => words.installed.fill(&[("font", cx.view.doc.font.family_name.as_str())]),
            };
            came_of(ui, out, &ended, words);
            ways_on(ui, cx, out.installed.first(), None, words);
        });
    }

    /// What came of the last export.
    fn came(&self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &FilesWords) {
        let Some(last) = self.last.as_ref().filter(|l| l.of.0 == cx.view.doc.id) else { return };
        let out = &last.outcome;
        Section::new("export.last", words.last.as_str()).show(ui, cx, |ui, cx| {
            came_of(ui, out, &words.exported.fill(&[("n", Tongue::of(ui).count(out.files.len()).as_str())]), words);
            if out.stopped {
                parts::note(ui, words.stopped.as_str());
            }
            if last.of != version(cx) {
                parts::note(ui, words.changed.as_str());
            }
            ways_on(ui, cx, out.files.first().map(|file| &file.path), out.page.as_ref(), words);
        });
    }

    /// The files, each with a sample of its style, and its size once it was written. One that is not written stays, quiet,
    /// with the reason in place of its size.
    fn list(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &FilesWords, fresh: bool) {
        let t = Tongue::of(ui);
        let doc = Rc::clone(&cx.view.doc);
        let family = self.family.of(&doc);
        let asked = !steps(self.formats, varies(cx)).is_empty();
        let written = self.last.as_ref().filter(|last| last.of == version(cx)).map(|last| last.outcome.files.as_slice()).unwrap_or_default();
        let (plan, folder, failure) = (self.plan.last(), &self.folder, self.plan.failure());
        let count = plan.map_or(0, |plan| plan.written().count());
        let page = (self.options.page && count > 0).then(|| web_page::file_name(&doc.font.family_name));
        let count = count + usize::from(page.is_some());
        Section::new("export.files", words.files.as_str()).count(count).show(ui, cx, |ui, cx| {
            if !asked {
                panel::empty(ui, words.no_format.as_str());
                return;
            }
            if let Some(why) = failure.filter(|_| fresh) {
                parts::told(ui, "check", &plain_text::refusal(&t, why, None), font(part::TEXT), Look::of(ui).bad);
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
            let said = match plan.there + usize::from(page.is_some() && plan.page_there) {
                _ if !fresh => words.checking_again.as_str().to_string(),
                0 => String::new(),
                there => words.there.fill(&[("n", t.count(there).as_str())]),
            };
            if folder.is_some() || !fresh {
                panel::over_list(ui, &folder.as_ref().map(|folder| folder.to_string_lossy()).unwrap_or_default(), &said);
            }
            let size_of =
                |ui: &Ui, name: &str| written.iter().find(|one| one.name == name).map(|one| weigh(ui, one.bytes, words)).unwrap_or_default();
            let letters = parts::own_letters(&doc, SAMPLE).unwrap_or_else(|| vec![Arc::clone(&cx.glyph)]);
            panel::list(ui, |ui| {
                if !fresh {
                    ui.multiply_opacity(STALE);
                }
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
                    let why = file.why.as_ref().map(|why| why.says(&t, &doc, plan, words));
                    let said = why.as_deref().unwrap_or_default();
                    let warns = plan.warns(&file.style, words).filter(|_| why.is_none());
                    let size = if why.is_none() { size_of(ui, name) } else { String::new() };
                    let face = font(part::TEXT);
                    let wide = kit::lay(ui.painter(), said, face.clone(), ink).size().x.ceil().min(ui.available_width() / 2.0);
                    let named = |ui: &Ui, room: Rect| kit::lay_line(ui, room.left_center(), name, face.clone(), ink, room.width());
                    let reason = |ui: &Ui, room: Rect| kit::lay_line(ui, room.left_center(), said, face.clone(), ink, room.width());
                    let mut row = Row::new(("file", nth), name).high(part::file()).paint(SAMPLE_WIDE, &paint).quiet(&size);
                    if why.is_some() {
                        row = row.drawn(&named).end(wide + part::XS, &reason);
                    }
                    if let Some(warns) = &warns {
                        row = row.sign(Icon::Warning, look.warn, warns);
                    }
                    let response = row.show(ui).0;
                    if why.is_some() {
                        let _ = response.on_hover_text(said);
                    }
                }
                if let Some(page) = &page {
                    // It begins where the names over it do, and has no style to show.
                    let bare = |_: &Ui, _: Rect| {};
                    let size = size_of(ui, page);
                    let _ = Row::new(("file", "page"), page).high(part::file()).paint(SAMPLE_WIDE, &bare).quiet(&size).show(ui);
                }
            });
            and_more(ui, plan.files.len(), SHOWN, words);
        });
    }
}

fn chip(cx: &PlaceCx<'_>, name: &Arc<str>) -> Chip {
    Chip { name: Arc::clone(name), under: cx.view.doc.show(name), loose: true, tip: name.to_string(), ..Chip::default() }
}

/// `letters` at `weight`, at the start of `room`.
fn sample(ui: &Ui, cx: &PlaceCx<'_>, weight: &Weight, letters: &[Arc<str>], room: Rect, colour: Color32) {
    parts::set(ui, cx, &Line::at(&cx.view, weight, letters), room, SAMPLE_SIZE, colour);
}

/// The size of a file in words, its number as the region writes it.
fn weigh(ui: &Ui, bytes: u64, words: &FilesWords) -> String {
    let kb = bytes as f64 / 1_000.0;
    let (size, decimals, unit) = if kb < 1_000.0 { (kb.max(1.0), 0, &words.kilobytes) } else { (kb / 1_000.0, 1, &words.megabytes) };
    let host = host_of(ui).filter(|host| host.lang() != Lang::EN);
    let n = host.as_ref().and_then(|host| Some(host.i18n()?.format().number(size, decimals)));
    unit.fill(&[("n", n.unwrap_or_else(|| format!("{size:.decimals$}")).as_str())])
}

/// Buttons beside each other from where one begins to read, each as wide as its words. Gives the place of the one that was
/// pressed.
fn side_by_side<'a>(ui: &mut Ui, all: impl Iterator<Item = Button<'a>>) -> Option<usize> {
    let row = panel::one(ui);
    let (mut left, mut pressed) = (row.left(), None);
    for (nth, button) in all.enumerate() {
        let at = Rect::from_min_size(pos2(left, row.top()), vec2(button.width(ui), row.height()));
        left = at.right() + part::S;
        if button.show(ui, Way::of(row).rect(at)).clicked() {
            pressed = Some(nth);
        }
    }
    pressed
}

fn and_more(ui: &mut Ui, count: usize, shown: usize, words: &FilesWords) {
    if count > shown {
        parts::note(ui, &words.more.fill(&[("n", Tongue::of(ui).count(count - shown).as_str())]));
    }
}

/// The styles that are not among the files.
fn left_out(ui: &mut Ui, styles: &[String], words: &FilesWords) {
    if !styles.is_empty() {
        head(ui, Icon::Warning, &words.left_out.fill(&[("styles", styles.join(", ").as_str())]));
    }
}

/// `ended`, which says how it ended, then the errors, the styles that were left out and the warnings, each with its sign.
fn came_of(ui: &mut Ui, out: &Outcome, ended: &str, words: &FilesWords) {
    let t = Tongue::of(ui);
    parts::told(ui, "head", ended, font(part::TEXT), Look::of(ui).text);
    for (nth, error) in out.errors.iter().take(MESSAGES).enumerate() {
        ui.push_id(("error", nth), |ui| head(ui, Icon::Fault, &plain_text::refusal(&t, error, None)));
    }
    and_more(ui, out.errors.len(), MESSAGES, words);
    left_out(ui, &out.left_out, words);
    for (nth, warning) in out.warnings.iter().take(MESSAGES).enumerate() {
        ui.push_id(("warning", nth), |ui| breaks::loss(ui, warning, MESSAGES, words));
    }
    and_more(ui, out.warnings.len(), MESSAGES, words);
}

/// The buttons that show the folder `file` is in and open the test page, each where there is one and the system can.
fn ways_on(ui: &mut Ui, cx: &mut PlaceCx<'_>, file: Option<&PathBuf>, page: Option<&PathBuf>, words: &FilesWords) {
    let opener = cx.old_window().opener;
    let folder = file.filter(|_| opener.can_reveal()).map(|file| (words.show.as_str(), file, false));
    let page = page.filter(|_| opener.can_open_page()).map(|page| (words.open_page.as_str(), page, true));
    let ways: Vec<(&str, &PathBuf, bool)> = folder.into_iter().chain(page).collect();
    if ways.is_empty() {
        return;
    }
    let pressed = side_by_side(ui, ways.iter().map(|(name, ..)| Button::new(name))).and_then(|nth| ways.get(nth));
    let Some((_, path, opens)) = pressed else { return };
    let done = if *opens { opener.open_page(path) } else { opener.reveal(path) };
    if let Err(why) = done {
        cx.say(plain_text::refusal(&Tongue::of(ui), &why, None));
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
