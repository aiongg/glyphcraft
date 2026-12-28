//! 22.2.3 Checks: the mistakes of the whole font, errors first, one line for each kind.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

use egui::{Align, FontId, Layout, RichText, ScrollArea, Sense, Ui, vec2};
use glyphcraft_kit::controls::{button, button_if, check, icon_button, pick};
use glyphcraft_kit::dialog::{Button, Dialog, Given};
use glyphcraft_kit::menu::{context_menu, menu_row};
use glyphcraft_kit::message::{Tone, strip};
use glyphcraft_kit::{Cx, FilePick, Look, Part, Room, Value, gap, icons, json, plain, size};
use glyphcraft_widgets::blocks::{PickedGlyph, glyph_choice, marked_pair, segments, warning};
use glyphcraft_widgets::fields::{Cursor, typing_lines};
use glyphcraft_widgets::form;

use crate::fold::fold;
use crate::opened::Opened;
use crate::repair_pictures::{Repaired, repaired};

/// The choices of Range and the profile of the engine each one is.
const RANGES: [(&str, &str); 4] = [("Drawing", "outlines"), ("Standard", "universal"), ("Strict", "strict"), ("Legibility in Cars", "legibility")];
const STANDARD: usize = 1;
/// The layers examined between two frames.
const STEP: u64 = 64;
/// The most results read from one run.
const RESULTS: usize = 20_000;
/// The glyphs named on a line before the rest is counted.
const NAMED: usize = 10;
/// The most glyphs shown on a line that was opened.
const NAMED_AT_MOST: usize = 600;
/// The longest reason for ignoring a problem, in letters.
const MOST_REASON: usize = 500;
/// What good fonts have as well: what is usual with several masters and what is a matter of taste. The marks in the letter
/// leave the same ones out.
const USUAL: [&str; 12] = [
    "check.outlines.overlap",
    "check.outlines.flatCurve",
    "check.outlines.almostStraightCurve",
    "check.outlines.collinearLines",
    "check.outlines.nodesOffGrid",
    "check.outlines.missingExtremes",
    "check.outlines.almostOrthogonalHandle",
    "check.outlines.nearAlignmentZone",
    "check.outlines.jaggySegments",
    "check.outlines.shortSegments",
    "check.anchors.missing",
    "check.variations.*",
];

fn usual(check: &str) -> bool {
    USUAL.iter().any(|one| one.strip_suffix('*').map_or(*one == check, |start| check.starts_with(start)))
}

/// The repairs that need no look first: they change no outline, spacing or name.
const UNLOOKED: [&str; 6] = ["patchTable", "dropTables", "sortZones", "recompileCff", "recompile", "clearInfoFields"];

/// One thing a person repairs.
struct Unit {
    /// What tells it from the others of its kind.
    key: String,
    noun: &'static str,
    /// What the line shows of it; empty when the message says it all.
    name: String,
    /// The glyph a click opens.
    glyph: Option<String>,
}

/// All results of one check.
#[derive(Default)]
struct Kind {
    check: String,
    label: String,
    /// 0 an error, 1 a warning, 2 a hint.
    severity: u8,
    /// Each thing to repair once, whatever the number of masters and instances that show it.
    units: Vec<Unit>,
    /// What the first result says, for a kind that shows no names.
    message: String,
    /// The instances and the masters that have it, when not all do.
    only_instances: Vec<String>,
    only_masters: Vec<String>,
    /// Whether a repair is offered.
    repairable: bool,
    /// Whether Repair All takes it.
    safe: bool,
}

impl Kind {
    fn glyphs(&self) -> Vec<String> {
        self.units.iter().filter_map(|unit| unit.glyph.clone()).collect()
    }

    fn count(&self) -> String {
        several(self.units.len(), self.units.first().map_or("setting", |unit| unit.noun))
    }
}

struct Ignored {
    check: String,
    glyph: Option<String>,
    reason: String,
    date: String,
}

#[derive(Default)]
struct Found {
    revision: u64,
    kinds: Vec<Kind>,
    ignored: Vec<Ignored>,
    /// The result document. The engine keeps the last run of anyone, such as the marks in an open letter, so this one
    /// stays here.
    report: Value,
}

/// A repair that was looked at and not made yet.
#[derive(Clone)]
struct Plan {
    asked: Value,
    /// What the repair does and where, one entry for each kind of change.
    steps: Vec<(String, Vec<String>)>,
    skipped: usize,
    /// The name of the check, when it is one.
    title: String,
    glyphs: Rc<Vec<Repaired>>,
    /// The glyph in view.
    at: usize,
}

#[derive(Default)]
struct State {
    running: Option<String>,
    /// A step was asked for and has not answered.
    waiting: bool,
    done: u64,
    total: u64,
    found: Option<Found>,
    plan: Option<Plan>,
    words: String,
}

/// The dialog of 23.6.2.
struct Ignoring {
    check: String,
    label: String,
    glyph: Option<String>,
    reason: String,
    cursor: Cursor,
}

#[derive(Default)]
pub struct Checks {
    of: Option<u64>,
    range: Option<usize>,
    selected_only: bool,
    show_ignored: bool,
    usual_open: bool,
    /// The kinds whose glyphs are all shown.
    open: BTreeSet<String>,
    /// The kind and the glyph the arrows are at.
    at: Option<(String, usize)>,
    /// The profile and the glyphs of the run.
    asked: Value,
    ignoring: Option<Ignoring>,
    state: Rc<RefCell<State>>,
    opened: Opened,
}

/// What the person did on a line.
enum Deed {
    Glyph(String, usize, String),
    Repair(String),
    Ignore(String, String, Option<String>),
    Select(Vec<String>),
    FontInfo,
}

impl Part for Checks {
    fn room(&self) -> Room {
        Room::Size([640.0, 560.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(doc) = cx.doc() else { return };
        if self.of != Some(doc.id) {
            *self = Checks { of: Some(doc.id), range: self.range, ..Checks::default() };
            self.start(cx);
        }
        self.step(ui, cx);
        ui.push_id(doc.id, |ui| {
            self.head(ui, cx);
            let revision = self.state.borrow().found.as_ref().map(|found| found.revision);
            if revision.is_some_and(|revision| revision != doc.revision) {
                quiet(ui, "The font changed since this check.");
            }
            let words = self.state.borrow().words.clone();
            if !words.is_empty() {
                ui.add(egui::Label::new(RichText::new(words).size(size::WORDS).color(Look::of(ui).warn)).wrap());
            }
            ui.add_space(gap::S);
            let mut deeds = Vec::new();
            let foot = size::CONTROL + gap::S + ui.spacing().item_spacing.y * 2.0;
            let room = form::listing_room(ui, foot);
            ScrollArea::vertical().id_salt("problems").auto_shrink(false).max_height(room).show(ui, |ui| {
                self.list(ui, &mut deeds);
            });
            for deed in deeds {
                self.act(cx, deed);
            }
            ui.add_space(gap::S);
            self.foot(ui, cx);
        });
        self.ask_repair(ui, cx);
        self.ask_ignore(ui, cx);
    }
}

impl Checks {
    fn range(&self) -> usize {
        self.range.unwrap_or(STANDARD)
    }

    /// Begins a run; a run in progress is dropped by the engine.
    fn start(&mut self, cx: &Cx<'_>) {
        let mut asked = json!({ "profile": RANGES.get(self.range()).map_or("universal", |one| one.1), "maxResults": RESULTS });
        let mut run = json!({ "profile": asked.get("profile") });
        let mut none = false;
        if self.selected_only {
            let open = cx.tab().and_then(|tab| tab.open_letter()).map(str::to_owned);
            let names: Vec<String> = if cx.stand.picked.is_empty() { open.into_iter().collect() } else { cx.stand.picked.iter().cloned().collect() };
            none = names.is_empty();
            insert(&mut asked, "glyphs", json!(names));
            insert(&mut run, "glyphs", json!(names));
        }
        self.asked = run;
        {
            let mut state = self.state.borrow_mut();
            state.words = if none { "No glyph is selected: these are the problems of the whole font.".to_owned() } else { String::new() };
            state.found = None;
            state.done = 0;
            state.total = 0;
            state.waiting = true;
            state.running = None;
        }
        self.at = None;
        let state = Rc::clone(&self.state);
        cx.work(move |session, _, _| {
            let reply = session.query("audit.start", &asked);
            let mut state = state.borrow_mut();
            state.waiting = false;
            match reply {
                Ok(reply) => state.running = Some(word(&reply, "runId").to_owned()),
                Err(e) => state.words = plain(&e),
            }
            None
        });
    }

    /// Examines the next part of the font, one part a frame, so that the window stays usable.
    fn step(&mut self, ui: &Ui, cx: &Cx<'_>) {
        let run = {
            let mut state = self.state.borrow_mut();
            if state.waiting {
                ui.ctx().request_repaint();
                return;
            }
            let Some(run) = state.running.clone() else { return };
            state.waiting = true;
            run
        };
        ui.ctx().request_repaint();
        let state = Rc::clone(&self.state);
        cx.work(move |session, _, _| {
            let reply = session.query("audit.step", &json!({ "runId": run, "budget": STEP }));
            let report = reply.as_ref().ok().and_then(|reply| reply.get("report"));
            let found = report.map(|report| read(session, report.clone()));
            let mut state = state.borrow_mut();
            state.waiting = false;
            match reply {
                Ok(reply) => {
                    state.done = number(&reply, "done");
                    state.total = number(&reply, "total");
                }
                Err(e) => {
                    state.running = None;
                    state.words = plain(&e);
                }
            }
            if let Some(found) = found {
                state.running = None;
                match found {
                    Ok(found) => state.found = Some(found),
                    Err(e) => state.words = e,
                }
            }
            None
        });
    }

    fn head(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let mut again = false;
        ui.horizontal(|ui| {
            let names: Vec<String> = RANGES.iter().map(|one| one.0.to_owned()).collect();
            if let Some(at) = pick(ui, "Range", self.range(), &names, 170.0) {
                self.range = Some(at);
                again = true;
            }
            if let Some(at) = segments(ui, "Glyphs", usize::from(self.selected_only), &["All", "Selected"], 150.0) {
                self.selected_only = at == 1;
                again = true;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                again |= button(ui, "Check Again");
                if icon_button(ui, "chevron-down", "Next problem", self.at.is_some()) {
                    self.go(cx, 1);
                }
                if icon_button(ui, "chevron-up", "Previous problem", self.at.is_some()) {
                    self.go(cx, -1);
                }
            });
        });
        if again {
            self.start(cx);
        }
    }

    /// The glyph before or after the one the arrows are at, within its kind.
    fn go(&mut self, cx: &Cx<'_>, by: isize) {
        let Some((check, at)) = self.at.clone() else { return };
        let state = self.state.borrow();
        let Some(kind) = state.found.as_ref().and_then(|found| found.kinds.iter().find(|kind| kind.check == check)) else { return };
        let glyphs = kind.glyphs();
        let count = isize::try_from(glyphs.len()).unwrap_or(0).max(1);
        let next = usize::try_from((isize::try_from(at).unwrap_or(0) + by).rem_euclid(count)).unwrap_or(0);
        if let Some(name) = glyphs.get(next) {
            self.opened.glyph(cx, name);
            self.at = Some((check, next));
        }
    }

    fn list(&mut self, ui: &mut Ui, deeds: &mut Vec<Deed>) {
        let state = self.state.borrow();
        if state.running.is_some() || state.waiting && state.found.is_none() {
            let part = (state.done * 100).checked_div(state.total).unwrap_or(0).min(100);
            drop(state);
            ui.horizontal(|ui| {
                quiet(ui, &format!("Checking… {part} %"));
                if button(ui, "Cancel") {
                    let mut state = self.state.borrow_mut();
                    // The next start drops what the engine holds of this run.
                    state.running = None;
                    state.words = "The check was cancelled.".to_owned();
                }
            });
            return;
        }
        let Some(found) = state.found.as_ref() else { return };
        let count = |severity: u8| {
            found.kinds.iter().filter(|kind| kind.severity == severity && !usual(&kind.check)).map(|kind| kind.units.len()).sum::<usize>()
        };
        let (errors, warnings, hints) = (count(0), count(1), count(2));
        if errors + warnings + hints == 0 {
            // The list leaves out the checks that passed: the summary counts those.
            let passed = found.report.pointer("/summary/passed").and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
            let listed = found.report.get("checks").and_then(Value::as_array).map_or(0, |checks| {
                checks.iter().filter(|check| !matches!(check.get("status").and_then(Value::as_str), Some("pass" | "skipped"))).count()
            });
            let ran = several(passed.saturating_add(listed), "check");
            strip(ui, Tone::Good, &format!("No problems. {ran} ran."), None);
        } else {
            quiet(ui, &format!("{}, {}, {}", several(errors, "error"), several(warnings, "warning"), several(hints, "hint")));
        }
        for kind in found.kinds.iter().filter(|kind| !usual(&kind.check)) {
            line(ui, kind, &mut self.open, deeds);
        }
        let usual: Vec<&Kind> = found.kinds.iter().filter(|kind| usual(&kind.check)).collect();
        if !usual.is_empty() {
            ui.add_space(gap::M);
            if fold(ui, &format!("Usual in Good Fonts  {}", usual.len()), self.usual_open) {
                self.usual_open = !self.usual_open;
            }
            if self.usual_open {
                for kind in usual {
                    line(ui, kind, &mut self.open, deeds);
                }
            }
        }
        if self.show_ignored {
            ui.add_space(gap::M);
            quiet(ui, if found.ignored.is_empty() { "Nothing is ignored." } else { "Ignored" });
            let mut stop = None;
            for (at, one) in found.ignored.iter().enumerate() {
                ui.push_id(at, |ui| {
                    ui.horizontal(|ui| {
                        ui.set_min_height(size::CONTROL);
                        let on = one.glyph.as_deref().unwrap_or("Whole font");
                        ui.label(RichText::new(format!("{}: {on}", one.check)).size(size::WORDS));
                        let why = [one.reason.as_str(), one.date.as_str()].into_iter().filter(|one| !one.is_empty()).collect::<Vec<_>>().join(", ");
                        quiet(ui, &why);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if button(ui, "Stop Ignoring") {
                                stop = Some((one.check.clone(), one.glyph.clone()));
                            }
                        });
                    });
                });
            }
            if let Some((check, glyph)) = stop {
                deeds.push(Deed::Ignore(check, String::new(), glyph));
            }
        }
    }

    fn act(&mut self, cx: &Cx<'_>, deed: Deed) {
        match deed {
            Deed::Glyph(check, at, name) => {
                self.opened.glyph(cx, &name);
                self.at = Some((check, at));
            }
            Deed::Repair(check) => {
                let mut asked = self.asked.clone();
                insert(&mut asked, "checks", json!([check]));
                insert(&mut asked, "safeOnly", json!(false));
                self.plan(cx, asked);
            }
            Deed::Select(names) => cx.desk(move |_, stand| {
                stand.picked = names.into_iter().collect();
                stand.front = glyphcraft_kit::state::Front::Glyphs;
            }),
            Deed::FontInfo => cx.open("22.1"),
            // A line without a name is one of the ignored ones.
            Deed::Ignore(check, label, glyph) if label.is_empty() => {
                let mut asked = json!({ "check": check });
                match glyph {
                    Some(glyph) => insert(&mut asked, "glyph", json!(glyph)),
                    None => insert(&mut asked, "fontWide", json!(true)),
                }
                self.change_ignored(cx, "audit.unignoreIssue", asked);
            }
            Deed::Ignore(check, label, glyph) => {
                self.ignoring = Some(Ignoring { check, label, glyph, reason: String::new(), cursor: Cursor::default() })
            }
        }
    }

    /// Changes the ignore list and checks again, which is quick for the glyphs that did not change.
    fn change_ignored(&mut self, cx: &Cx<'_>, command: &'static str, asked: Value) {
        self.work(cx, command, asked);
        self.start(cx);
    }

    /// Runs a command that changes the font; a refusal shows in the window.
    fn work(&self, cx: &Cx<'_>, command: &'static str, asked: Value) {
        let state = Rc::clone(&self.state);
        cx.work(move |session, _, _| {
            if let Err(e) = session.execute(command, &asked) {
                state.borrow_mut().words = plain(&e);
            }
            None
        });
    }

    /// Asks the engine what a repair would change.
    fn plan(&mut self, cx: &Cx<'_>, asked: Value) {
        let state = Rc::clone(&self.state);
        cx.work(move |session, _, _| {
            let mut dry = asked.clone();
            insert(&mut dry, "dryRun", json!(true));
            let reply = session.execute("audit.fix", &dry);
            let mut state = state.borrow_mut();
            match reply {
                Ok(reply) => {
                    let steps = planned(&reply, state.found.as_ref().map(|found| &found.report));
                    if steps.is_empty() {
                        state.words = "There is nothing to repair here.".to_owned();
                    } else {
                        let names: BTreeSet<&String> = steps.iter().flat_map(|step| &step.1).collect();
                        let names: Vec<String> = names.into_iter().cloned().collect();
                        let report = state.found.as_ref().map(|found| &found.report);
                        let glyphs = match repaired(session, &asked, &names, report) {
                            Ok(glyphs) => glyphs,
                            Err(_) => names.into_iter().map(|name| Repaired { name, ..Repaired::default() }).collect(),
                        };
                        let title = match asked.get("checks").and_then(Value::as_array).map(Vec::as_slice) {
                            Some([check]) => {
                                let kinds = state.found.iter().flat_map(|found| &found.kinds);
                                kinds.into_iter().find(|kind| check.as_str() == Some(&kind.check)).map(|kind| kind.label.clone()).unwrap_or_default()
                            }
                            _ => String::new(),
                        };
                        // An empty glyph shows nothing: the first view is of one with a drawing.
                        let seen = |glyph: &Repaired| glyph.drawing.as_ref().is_some_and(|(path, _)| !path.elements().is_empty());
                        let at = glyphs.iter().position(seen).unwrap_or(0);
                        state.plan = Some(Plan { asked, steps, skipped: list(&reply, "skipped").count(), title, glyphs: Rc::new(glyphs), at });
                    }
                }
                Err(e) => state.words = plain(&e),
            }
            None
        });
    }

    fn foot(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let (safe, report): (Vec<String>, _) = match self.state.borrow().found.as_ref() {
            Some(found) => (found.kinds.iter().filter(|kind| kind.safe).map(|kind| kind.check.clone()).collect(), Some(found.report.clone())),
            None => (Vec::new(), None),
        };
        ui.horizontal(|ui| {
            if let Some(on) = check(ui, "Show Ignored", self.show_ignored) {
                self.show_ignored = on;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if button_if(ui, "Save Report…", report.is_some())
                    && let Some(report) = report.clone()
                {
                    save(cx, Rc::clone(&self.state), report);
                }
                if button_if(ui, "Repair All…", !safe.is_empty()) {
                    let mut asked = self.asked.clone();
                    insert(&mut asked, "checks", json!(safe));
                    insert(&mut asked, "safeOnly", json!(true));
                    self.plan(cx, asked);
                }
            });
        });
    }

    /// 23.6.1 Repair.
    fn ask_repair(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(plan) = self.state.borrow().plan.clone() else { return };
        let words = match plan.glyphs.len() {
            0 => "Repair".to_owned(),
            n => format!("Repair {n}"),
        };
        let buttons = vec![Button::cancel(), Button::action(words)];
        let em = cx.font().map_or(1000.0, |font| f64::from(font.units_per_em));
        let mut taken = None;
        let given = cx.dialog(ui, &Dialog::new("repair", "Repair", 400.0, buttons), |ui| {
            let look = Look::of(ui);
            let shown = plan.glyphs.get(plan.at);
            // What is done to the whole font has no picture.
            let font_wide = plan.steps.iter().filter(|step| step.1.is_empty()).map(|step| step.0.as_str());
            let title = if plan.title.is_empty() {
                let of = |step: &&(String, Vec<String>)| shown.is_some_and(|shown| step.1.contains(&shown.name));
                plan.steps.iter().filter(of).map(|step| step.0.as_str()).collect::<Vec<_>>().join(", ")
            } else {
                plan.title.clone()
            };
            ScrollArea::vertical().id_salt("font wide").max_height(80.0).show(ui, |ui| {
                font_wide.for_each(|what| {
                    ui.add(egui::Label::new(RichText::new(what).color(look.text)).wrap());
                });
            });
            if let Some(shown) = shown {
                let what: Vec<&str> = plan.steps.iter().filter(|step| step.1.contains(&shown.name)).map(|step| step.0.as_str()).collect();
                ui.add(egui::Label::new(RichText::new(title).strong().color(look.text)).wrap()).on_hover_text(what.join("\n"));
                if shown.drawing.is_some() && !shown.same_outline {
                    marked_pair(ui, &shown.before, &shown.after);
                }
                for (now, then) in &shown.values {
                    ui.add(egui::Label::new(RichText::new(format!("{now}  →  {then}")).color(look.text)).wrap());
                }
                let choices: Vec<PickedGlyph> =
                    plan.glyphs.iter().map(|one| PickedGlyph { name: one.name.clone(), drawing: one.drawing.clone() }).collect();
                taken = glyph_choice(ui, &choices, plan.at, em);
            }
            if plan.skipped > 0 {
                quiet(
                    ui,
                    &format!("{} left as it is.", several(plan.skipped, "problem")).replace("problems left as it is", "problems left as they are"),
                );
            }
        });
        if let Some(at) = taken
            && let Some(plan) = self.state.borrow_mut().plan.as_mut()
        {
            plan.at = at;
            ui.ctx().request_repaint();
        }
        if given == Given::Nothing {
            return;
        }
        self.state.borrow_mut().plan = None;
        if given != Given::Button(1) {
            return;
        }
        self.work(cx, "audit.fix", plan.asked);
        self.start(cx);
    }

    /// 23.6.2 Ignore.
    fn ask_ignore(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(ignoring) = self.ignoring.as_mut() else { return };
        let buttons = vec![Button::cancel(), Button::action("Ignore")];
        let given = cx.dialog(ui, &Dialog::new("ignore", "Ignore", 340.0, buttons), |ui| {
            ui.horizontal(|ui| {
                let glyph = ignoring.glyph.as_deref();
                if let (Some(name), Some(doc), Some(master)) = (glyph, cx.doc(), cx.master()) {
                    let (place, read) = ui.allocate_exact_size(vec2(36.0, 44.0), Sense::hover());
                    cx.letters.paint_in(ui.painter(), doc, name, master, place, Look::of(ui).ink);
                    read.on_hover_text(name);
                }
                warning(ui, "Problem");
                let on = if glyph.is_none() { ", in the whole font" } else { "" };
                ui.add(egui::Label::new(RichText::new(format!("{}{on}", ignoring.label)).color(Look::of(ui).text)).wrap());
            });
            let width = ui.available_width();
            typing_lines(ui, "Reason", &mut ignoring.reason, "Reason", 3, &ignoring.cursor, width);
            if let Some((end, _)) = ignoring.reason.char_indices().nth(MOST_REASON) {
                ignoring.reason.truncate(end);
            }
        });
        if given == Given::Nothing {
            return;
        }
        let Some(ignoring) = self.ignoring.take() else { return };
        if given != Given::Button(1) {
            return;
        }
        let mut asked = json!({ "check": ignoring.check });
        if let Some(glyph) = ignoring.glyph {
            insert(&mut asked, "glyph", json!(glyph));
        }
        if !ignoring.reason.trim().is_empty() {
            insert(&mut asked, "reason", json!(ignoring.reason.trim()));
        }
        self.change_ignored(cx, "audit.ignoreIssue", asked);
    }
}

/// One kind of problem: its sign, its name and count, then the glyphs that have it.
fn line(ui: &mut Ui, kind: &Kind, open: &mut BTreeSet<String>, deeds: &mut Vec<Deed>) {
    let look = Look::of(ui);
    ui.push_id(&kind.check, |ui| {
        ui.add_space(gap::XS);
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &kind.label));
        if response.hovered() {
            ui.painter().rect_filled(rect, size::RADIUS, look.hover);
        }
        let (sign, ink) = match kind.severity {
            0 => ("warning", look.bad),
            1 => ("warning", look.warn),
            _ => ("info", look.quiet),
        };
        icons::paint(ui.painter(), egui::pos2(rect.left() + size::ICON / 2.0, rect.center().y), sign, size::ICON, ink);
        let repairs = kind.repairable;
        let right = rect.right() - if repairs { 80.0 } else { 0.0 };
        let font = FontId::proportional(size::WORDS);
        let name = egui::Rect::from_min_max(egui::pos2(rect.left() + size::ICON + gap::S, rect.top()), egui::pos2(right - 88.0, rect.bottom()));
        glyphcraft_kit::controls::words(ui, name, &kind.label, look.text);
        ui.painter().text(egui::pos2(right - gap::S, rect.center().y), egui::Align2::RIGHT_CENTER, kind.count(), font, look.quiet);
        if repairs {
            let place = egui::Rect::from_min_max(egui::pos2(right, rect.top()), rect.max);
            ui.scope_builder(egui::UiBuilder::new().max_rect(place).layout(Layout::right_to_left(Align::Center)), |ui| {
                if button(ui, "Repair…") {
                    deeds.push(Deed::Repair(kind.check.clone()));
                }
            });
        }
        let glyphs = kind.glyphs();
        if response.clicked() {
            match glyphs.first() {
                Some(name) => deeds.push(Deed::Glyph(kind.check.clone(), 0, name.clone())),
                None => deeds.push(Deed::FontInfo),
            }
        }
        context_menu(ui, &response, &kind.label, |ui| {
            if repairs && menu_row(ui, "Repair…", true) {
                deeds.push(Deed::Repair(kind.check.clone()));
            }
            if menu_row(ui, "Select All Glyphs with This Problem", !glyphs.is_empty()) {
                deeds.push(Deed::Select(glyphs.clone()));
            }
            if menu_row(ui, "Ignore…", true) {
                deeds.push(Deed::Ignore(kind.check.clone(), kind.label.clone(), None));
            }
        });
        let indent = size::ICON + gap::S;
        if kind.units.iter().all(|unit| unit.name.is_empty()) {
            // What the first result says, in full.
            ui.horizontal(|ui| {
                ui.add_space(indent);
                let more = kind.units.len().saturating_sub(1);
                let words = if more > 0 { format!("{} And {more} more.", kind.message) } else { kind.message.clone() };
                ui.add(egui::Label::new(RichText::new(words).size(size::SMALL).color(look.quiet)).wrap());
            });
        } else {
            ui.horizontal(|ui| {
                ui.add_space(indent);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = gap::M;
                    let all = open.contains(&kind.check);
                    let most = if all { NAMED_AT_MOST } else { NAMED };
                    let mut at = 0;
                    for unit in kind.units.iter().take(most) {
                        let ink = if unit.glyph.is_some() { look.hold } else { look.text };
                        let response = ui.add(egui::Label::new(RichText::new(&unit.name).size(size::SMALL).color(ink)).sense(Sense::click()));
                        let Some(glyph) = &unit.glyph else {
                            if response.clicked() {
                                deeds.push(Deed::FontInfo);
                            }
                            continue;
                        };
                        if response.clicked() {
                            deeds.push(Deed::Glyph(kind.check.clone(), at, glyph.clone()));
                        }
                        at += 1;
                        context_menu(ui, &response, glyph, |ui| {
                            if menu_row(ui, "Ignore…", true) {
                                deeds.push(Deed::Ignore(kind.check.clone(), kind.label.clone(), Some(glyph.clone())));
                            }
                        });
                    }
                    let rest = kind.units.len().saturating_sub(most);
                    if rest > 0 || all && kind.units.len() > NAMED {
                        let words = if rest > 0 { format!("{rest} more") } else { "Fewer".to_owned() };
                        if ui.add(egui::Label::new(RichText::new(words).size(size::SMALL).color(look.quiet)).sense(Sense::click())).clicked()
                            && !open.remove(&kind.check)
                        {
                            open.insert(kind.check.clone());
                        }
                    }
                });
            });
        }
        only(ui, "Only in", &kind.only_instances, None);
        only(ui, "Only in master", &kind.only_masters, Some(deeds));
    });
}

/// The instances or masters that have a problem which others don't have. A master opens Font Info.
fn only(ui: &mut Ui, words: &str, names: &[String], deeds: Option<&mut Vec<Deed>>) {
    if names.is_empty() {
        return;
    }
    let look = Look::of(ui);
    let mut clicked = false;
    ui.horizontal(|ui| {
        ui.add_space(size::ICON + gap::S);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = gap::S;
            ui.label(RichText::new(words).size(size::SMALL).color(look.quiet));
            let ink = if deeds.is_some() { look.hold } else { look.quiet };
            for name in names.iter().take(NAMED) {
                clicked |= ui.add(egui::Label::new(RichText::new(name).size(size::SMALL).color(ink)).sense(Sense::click())).clicked();
            }
            let more = names.len().saturating_sub(NAMED);
            if more > 0 {
                ui.label(RichText::new(format!("and {more} more")).size(size::SMALL).color(look.quiet));
            }
        });
    });
    if clicked && let Some(deeds) = deeds {
        deeds.push(Deed::FontInfo);
    }
}

/// What a run came to, with the ignore list.
fn read(session: &mut glyphcraft_kit::engine::Session, report: Value) -> Result<Found, String> {
    let checks = session.query("audit.list", &json!({})).map_err(|e| plain(&e))?;
    let labels: HashMap<&str, &str> = list(&checks, "checks").map(|one| (word(one, "id"), word(one, "label"))).collect();
    let ignored = session.query("audit.listIgnored", &json!({})).map_err(|e| plain(&e))?;
    let ignored = list(&ignored, "entries")
        .map(|one| Ignored {
            check: labels.get(word(one, "check")).map_or_else(|| word(one, "check").to_owned(), |label| (*label).to_owned()),
            glyph: one.get("glyph").and_then(Value::as_str).map(str::to_owned),
            reason: word(one, "reason").to_owned(),
            date: word(one, "date").to_owned(),
        })
        .collect();
    let revision = session.doc().map_or(0, |doc| doc.revision);
    let masters: Vec<(String, String)> =
        session.doc().map(|doc| doc.font.masters.iter().map(|master| (master.id.to_string(), master.name.to_string())).collect()).unwrap_or_default();
    Ok(Found { revision, kinds: kinds(&report, &labels, &masters), ignored, report })
}

/// The results by check: errors first, then warnings, then hints, each in the order the engine gives them.
fn kinds(report: &Value, labels: &HashMap<&str, &str>, masters: &[(String, String)]) -> Vec<Kind> {
    let mut kinds: Vec<Kind> = Vec::new();
    let mut seen: Vec<(BTreeSet<String>, BTreeSet<&str>, BTreeSet<&str>)> = Vec::new();
    let mut places: BTreeMap<&str, usize> = BTreeMap::new();
    let place =
        |result: &'static str, value: &Value| value.get("location").and_then(|place| place.get(result)).and_then(Value::as_str).map(str::to_owned);
    let instances: BTreeSet<String> = list(report, "results").filter_map(|result| place("instance", result)).collect();
    for result in list(report, "results") {
        if result.get("ignored").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let check = word(result, "check");
        let severity = match word(result, "severity") {
            "fail" => 0,
            "warn" => 1,
            _ => 2,
        };
        let at = *places.entry(check).or_insert_with(|| {
            kinds.push(Kind {
                check: check.to_owned(),
                label: labels.get(check).map_or(check, |label| label).to_owned(),
                severity,
                message: readable(word(result, "message"), masters),
                ..Kind::default()
            });
            seen.push(Default::default());
            kinds.len() - 1
        });
        let (Some(kind), Some((units, had_instances, had_masters))) = (kinds.get_mut(at), seen.get_mut(at)) else { continue };
        kind.severity = kind.severity.min(severity);
        let unit = unit(result);
        if units.insert(unit.key.clone()) {
            kind.units.push(unit);
        }
        let location = result.get("location");
        let at = |key: &str| location.and_then(|place| place.get(key)).and_then(Value::as_str).filter(|one| !one.is_empty());
        had_instances.extend(at("instance"));
        had_masters.extend(at("master"));
        let fix = result.get("fix");
        let is = |key: &str| fix.and_then(|fix| fix.get(key)).and_then(Value::as_bool) == Some(true);
        kind.repairable |= is("available");
        kind.safe |= is("available") && is("safe") && fix.is_some_and(|fix| UNLOOKED.contains(&word(fix, "id")));
    }
    for (kind, (_, had_instances, had_masters)) in kinds.iter_mut().zip(seen) {
        if !had_instances.is_empty() && had_instances.len() < instances.len() {
            kind.only_instances = had_instances.into_iter().map(str::to_owned).collect();
        }
        if !had_masters.is_empty() && had_masters.len() < masters.len() {
            kind.only_masters = masters.iter().filter(|(id, _)| had_masters.contains(id.as_str())).map(|(_, name)| name.clone()).collect();
        }
    }
    kinds.sort_by_key(|kind| kind.severity);
    kinds
}

/// What a person repairs to be rid of a result: a kerning pair, a zone, a setting or a glyph.
fn unit(result: &Value) -> Unit {
    let location = result.get("location");
    let at = |key: &str| location.and_then(|place| place.get(key));
    let glyph = at("glyph").and_then(Value::as_str).filter(|glyph| !glyph.is_empty()).map(str::to_owned);
    if let Some(pair) = at("pair").and_then(Value::as_array) {
        let sides: Vec<&str> = pair.iter().filter_map(Value::as_str).collect();
        let name = sides.iter().map(|side| group_or_glyph(side)).collect::<Vec<_>>().join(" – ");
        // A side that is a glyph of the font can be opened; which one is, the message says.
        return Unit { key: name.clone(), noun: "pair", name, glyph: None };
    }
    let data = |key: &str| result.get("data").and_then(|data| data.get(key)).and_then(Value::as_f64);
    if let (Some(bottom), Some(top)) = (data("bottom"), data("top")) {
        let name = format!("{bottom} to {top}");
        return Unit { key: name.clone(), noun: "zone", name, glyph: None };
    }
    let setting = [at("field").and_then(Value::as_str).map(str::to_owned), at("nameId").map(Value::to_string)]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ");
    if setting.is_empty()
        && let Some(glyph) = glyph
    {
        return Unit { key: glyph.clone(), noun: "glyph", name: glyph.clone(), glyph: Some(glyph) };
    }
    Unit { key: setting, noun: "setting", name: String::new(), glyph: None }
}

/// A side of a kerning pair as a person knows it.
fn group_or_glyph(side: &str) -> String {
    let group = ["public.kern1.", "public.kern2.", "@MMK_L_", "@MMK_R_", "@"].iter().find_map(|start| side.strip_prefix(start));
    group.map_or_else(|| side.to_owned(), |group| format!("group {group}"))
}

/// A message without the engine's ids: masters by their names, kerning groups as groups.
fn readable(message: &str, masters: &[(String, String)]) -> String {
    let mut words = message.to_owned();
    for (id, name) in masters {
        words = words.replace(&format!("`{id}`"), name);
    }
    for start in ["`public.kern1.", "`public.kern2.", "`@MMK_L_", "`@MMK_R_"] {
        words = words.replace(start, "`group ");
    }
    quoted(&words)
}

/// The engine's names between backticks, in quotation marks.
fn quoted(words: &str) -> String {
    words
        .split('`')
        .enumerate()
        .map(|(at, part)| if at == 0 { part.to_owned() } else { format!("{}{part}", if at % 2 == 1 { '“' } else { '”' }) })
        .collect()
}

/// What a repair would change: what is done, and the glyphs it is done in; empty when nothing.
fn planned(reply: &Value, report: Option<&Value>) -> Vec<(String, Vec<String>)> {
    let mut steps: Vec<(String, BTreeSet<String>)> = Vec::new();
    for one in list(reply, "planned") {
        let fix = word(one, "fix");
        let what = report
            .into_iter()
            .flat_map(|report| list(report, "results"))
            .filter_map(|result| result.get("fix"))
            .find(|of| word(of, "id") == fix)
            .map_or(fix, |of| word(of, "description"));
        let at = steps.iter().position(|step| step.0 == what).unwrap_or_else(|| {
            steps.push((what.to_owned(), BTreeSet::new()));
            steps.len() - 1
        });
        if let Some((_, on)) = steps.get_mut(at) {
            // A command of one glyph names it beside itself, one of several in its parameters.
            let given = one.get("params");
            let several = ["glyphs", "names"].into_iter().filter_map(|key| given?.get(key)?.as_array()).flatten();
            let single = [one.get("glyph"), given.and_then(|given| given.get("glyph"))].into_iter().flatten();
            on.extend(single.chain(several).filter_map(Value::as_str).filter(|glyph| !glyph.is_empty()).map(str::to_owned));
        }
    }
    steps.into_iter().map(|(what, on)| (quoted(&what), on.into_iter().collect())).collect()
}

fn save(cx: &Cx<'_>, state: Rc<RefCell<State>>, report: Value) {
    let pick = FilePick {
        saves: true,
        title: "Save Report".to_owned(),
        kinds: vec![("Report".to_owned(), vec!["html", "md", "txt", "json"])],
        name: Some("checks.html".to_owned()),
    };
    cx.pick(pick, move |session, path| {
        let reply = session.execute("audit.export", &json!({ "path": path, "results": report }));
        state.borrow_mut().words = reply.err().map(|e| plain(&e)).unwrap_or_default();
        None
    });
}

fn several(count: usize, what: &str) -> String {
    format!("{count} {what}{}", if count == 1 { "" } else { "s" })
}

fn quiet(ui: &mut Ui, words: &str) {
    ui.label(RichText::new(words).size(size::WORDS).color(Look::of(ui).quiet));
}

fn list<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    value.get(key).and_then(Value::as_array).into_iter().flatten()
}

fn word<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn number(value: &Value, key: &str) -> u64 {
    value.get(key).and_then(Value::as_u64).unwrap_or(0)
}

fn insert(params: &mut Value, key: &str, value: Value) {
    if let Some(map) = params.as_object_mut() {
        map.insert(key.to_owned(), value);
    }
}
