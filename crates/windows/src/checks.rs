//! 22.2.3 Checks: the mistakes of the whole font. At the left each kind of them, errors first, at the right where the chosen kind
//! is: a picture of each place, or a row for each value.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use egui::text::LayoutJob;
use egui::{Align, Rect, RichText, ScrollArea, Sense, Ui, pos2, vec2};
use glyphcraft_kit::dialog::{Button, Dialog, Given};
use glyphcraft_kit::{Cx, FilePick, Label, Look, Part, Room, Value, Way, count, fill, gap, json, ours, plain, size, t, told, way};
use glyphcraft_widgets::blocks::{PickedGlyph, glyph_choice, marked_pair, warning};
use glyphcraft_widgets::code_place::{show_code, show_exports, show_master, show_metrics, show_name, show_names};
use glyphcraft_widgets::fields::{Cursor, typing_lines};

use crate::opened::{Opened, Spotted};
use crate::repair_pictures::{Repaired, repaired};

mod found;
mod left;
mod places;
mod values;

pub(crate) use left::ring;

use found::{Found, Kind, Shows, list, read, word};

/// The choices of Range and the profile of the engine each one is.
const RANGES: [(&str, &str); 4] = [("Drawing", "outlines"), ("Standard", "universal"), ("Strict", "strict"), ("Legibility in Cars", "legibility")];
const STANDARD: usize = 1;
/// The layers examined between two frames.
const STEP: u64 = 64;
/// The most results read from one run.
const RESULTS: usize = 20_000;
/// The longest reason for ignoring a problem, in letters.
const MOST_REASON: usize = 500;

/// The four counts that are switches: the severities, then what is ignored. Which of them are on when the window opens.
const AT_START: [bool; 4] = [true, true, false, false];
const IGNORED: usize = 3;

/// A repair that was looked at and not made yet.
#[derive(Clone)]
struct Plan {
    asked: Value,
    /// What the repair does and where, one entry for each kind of change.
    steps: Vec<(String, Vec<String>)>,
    skipped: usize,
    /// The repair, which the button names; empty for several.
    fix: String,
    /// The name of the check, when it is one.
    title: String,
    glyphs: Rc<Vec<Repaired>>,
    /// The glyph in view.
    at: usize,
}

#[derive(Default)]
struct State {
    /// Counts the runs, and the stops: an answer about an earlier one is late.
    turn: u64,
    running: Option<String>,
    /// A step was asked for and has not answered.
    waiting: bool,
    done: u64,
    total: u64,
    found: Option<Rc<Found>>,
    /// The results are new since the window was drawn.
    arrived: bool,
    plan: Option<Plan>,
    words: String,
}

impl State {
    /// How much of the run is done, while there is one.
    fn part(&self) -> Option<f32> {
        (self.waiting || self.running.is_some()).then(|| self.done as f32 / self.total.max(1) as f32)
    }
}

/// The dialog of 23.6.2.
struct Ignoring {
    check: String,
    label: String,
    /// The glyphs it is ignored in; none for the whole font.
    glyphs: Vec<String>,
    reason: String,
    cursor: Cursor,
}

#[derive(Default)]
pub struct Checks {
    of: Option<u64>,
    range: Option<usize>,
    selected_only: bool,
    /// The counts that are switched to something else than [`AT_START`].
    turned: [bool; 4],
    /// The check in hand, its place in the list, and which of its units was opened last.
    chosen: Option<String>,
    place: usize,
    at: Option<usize>,
    /// The units that are chosen.
    marks: Marks,
    /// A problem was opened from here: the arrows take the opened letter along.
    follows: bool,
    /// The run goes on with the kind in hand, as it follows a repair.
    keeps: bool,
    /// The profile and the glyphs of the run.
    asked: Value,
    ignoring: Option<Ignoring>,
    values: values::Values,
    state: Rc<RefCell<State>>,
    opened: Opened,
}

/// What the person did.
enum Deed {
    Range(usize),
    SelectedOnly(bool),
    Again,
    Stop,
    Turn(usize),
    Choose(String),
    /// Opens a unit of the kind in hand.
    Open(usize),
    /// Chooses a unit: alone, one more or one less, or all from the one chosen before.
    Mark {
        unit: usize,
        how: How,
        order: Rc<Vec<usize>>,
    },
    Repair(String),
    /// Repairs a kind in these glyphs alone.
    RepairIn(String, Vec<String>),
    RepairAll,
    Save,
    /// The check, its name, and the glyphs when it isn't ignored in the whole font.
    Ignore(String, String, Vec<String>),
    /// The check, and each entry by its glyph; `None` for the one of the whole font.
    StopIgnoring(String, Vec<Option<String>>),
    Select(Vec<String>),
    Master(String),
    /// Font Info at the vertical metrics.
    Metrics(Option<String>),
    Exports,
    FontInfo,
    Name(&'static str),
    /// A parameter of one instance.
    Value {
        instance: usize,
        param: String,
        value: f64,
    },
    /// Opens the feature code at this error.
    Code(Value),
}

impl Part for Checks {
    fn room(&self) -> Room {
        Room::Size([640.0, 560.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(doc) = cx.doc() else { return };
        if self.of != Some(doc.id) {
            *self = Checks { of: Some(doc.id), range: self.range, turned: self.turned, ..Checks::default() };
            self.start(cx, false);
        }
        self.step(ui, cx);
        let found = {
            let mut state = self.state.borrow_mut();
            if std::mem::take(&mut state.arrived) {
                self.at = None;
                self.marks = Marks::default();
                if !self.keeps {
                    (self.chosen, self.place) = (None, 0);
                }
            }
            state.found.clone()
        };
        let on = self.on();
        let kinds: Vec<&Kind> = found.iter().flat_map(|found| &found.kinds).filter(|kind| !listed(kind, on).is_empty()).collect();
        // Where the kind in hand is gone, as it was repaired or ignored, the one that follows takes its place.
        let place = self.chosen.as_ref().and_then(|chosen| kinds.iter().position(|kind| kind.check == *chosen));
        self.place = place.unwrap_or(self.place).min(kinds.len().saturating_sub(1));
        let kind = kinds.get(self.place).copied();
        if kind.map(|kind| &kind.check) != self.chosen.as_ref() {
            self.chosen = kind.map(|kind| kind.check.clone());
            self.at = None;
            self.marks = Marks::default();
        }

        let all = ui.available_rect_before_wrap().expand(gap::m());
        let way = Way::of(all);
        let left = way.rect(Rect::from_min_size(all.min, vec2(left::WIDTH, all.height())));
        let right = way.rect(Rect::from_min_max(pos2(all.left() + left::WIDTH, all.top()), all.max));
        let mut deeds = Vec::new();
        ui.push_id(doc.id, |ui| {
            let state = self.state.borrow();
            let selected = !cx.stand.picked.is_empty() || cx.tab().and_then(|tab| tab.open_letter()).is_some();
            left::Left {
                range: self.range(),
                selected_only: self.selected_only,
                can_select: selected,
                running: state.part(),
                stale: found.as_ref().is_some_and(|found| found.revision != doc.revision),
                counts: found.as_ref().map(|found| found.counts()),
                on,
                kinds: &kinds,
                missed: found.as_ref().map_or(&[], |found| &found.missed),
                chosen: self.chosen.as_deref(),
                repairs: kinds_repaired(found.as_deref()).next().is_some(),
                saves: found.is_some(),
            }
            .show(ui, left, &mut deeds);
            let right = said(ui, right, &state.words);
            drop(state);
            match (kind, &found) {
                (Some(kind), _) => {
                    places::show(ui, cx, right, kind, &listed(kind, on), self.at, &self.marks, self.follows, &mut self.values, &mut deeds)
                }
                (None, Some(found)) if found.counts()[..2] == [0, 0] => places::nothing(ui, right),
                _ => {}
            }
        });
        for deed in deeds {
            self.act(ui, cx, deed, found.as_deref());
        }
        self.ask_repair(ui, cx);
        self.ask_ignore(ui, cx);
    }
}

/// How a click chooses, as in the Glyphs view.
#[derive(Clone, Copy, PartialEq)]
enum How {
    Alone,
    Toggle,
    Range,
}

/// The chosen units of the kind in hand, by their places.
#[derive(Default)]
struct Marks {
    units: BTreeSet<usize>,
    /// Where a range begins.
    anchor: Option<usize>,
}

impl Marks {
    /// `order` is the units as they stand in the window.
    fn choose(&mut self, unit: usize, how: How, order: &[usize]) {
        let place = |of: usize| order.iter().position(|one| *one == of);
        let range = self.anchor.and_then(place).zip(place(unit)).filter(|_| how == How::Range);
        if let Some((from, to)) = range {
            self.units = order.iter().skip(from.min(to)).take(from.abs_diff(to) + 1).copied().collect();
            return;
        }
        if how == How::Toggle {
            if !self.units.remove(&unit) {
                self.units.insert(unit);
            }
        } else {
            self.units = BTreeSet::from([unit]);
        }
        self.anchor = Some(unit);
    }
}

/// The units of a kind that are shown with these switches, by their places: those that are ignored last.
fn listed(kind: &Kind, on: [bool; 4]) -> Vec<usize> {
    let severity = on.get(usize::from(kind.severity)).copied().unwrap_or(false);
    let shown = kind.units.iter().enumerate().filter(|(_, unit)| if unit.ignored.is_some() { on[IGNORED] } else { severity });
    shown.map(|(at, _)| at).collect()
}

/// The checks Repair All takes.
fn kinds_repaired(found: Option<&Found>) -> impl Iterator<Item = &Kind> {
    found.into_iter().flat_map(|found| &found.kinds).filter(|kind| kind.safe)
}

/// What the engine refused, at the foot of `rect`; gives what is left of it.
fn said(ui: &Ui, rect: Rect, words: &str) -> Rect {
    if words.is_empty() {
        return rect;
    }
    let look = Look::of(ui);
    let width = (rect.width() - 2.0 * places::SIDE).max(1.0);
    let mut job = LayoutJob::simple(told(words), egui::FontId::proportional(size::WORDS), look.warn, width);
    job.halign = if way::from_right() { Align::Max } else { Align::Min };
    let galley = ui.painter().layout_job(job);
    let top = rect.bottom() - galley.size().y - gap::m();
    ui.painter().galley(Way::of(rect).pos(pos2(rect.left() + places::SIDE, top)), galley, look.warn);
    rect.with_max_y(top - gap::s())
}

impl Checks {
    fn range(&self) -> usize {
        self.range.unwrap_or(STANDARD)
    }

    fn on(&self) -> [bool; 4] {
        std::array::from_fn(|at| AT_START.get(at) != self.turned.get(at))
    }

    /// Begins a run; the engine drops one in progress. What the last one found stays until the new one is done. It `keeps` the
    /// kind in hand, or goes to the first one.
    fn start(&mut self, cx: &Cx<'_>, keeps: bool) {
        let mut run = json!({ "profile": RANGES.get(self.range()).map_or("universal", |one| one.1) });
        if self.selected_only {
            let open = cx.tab().and_then(|tab| tab.open_letter()).map(str::to_owned);
            let names: Vec<String> = if cx.stand.picked.is_empty() { open.into_iter().collect() } else { cx.stand.picked.iter().cloned().collect() };
            self.selected_only = !names.is_empty();
            if self.selected_only {
                insert(&mut run, "glyphs", json!(names));
            }
        }
        let mut asked = run.clone();
        insert(&mut asked, "maxResults", json!(RESULTS));
        insert(&mut asked, "includeIgnored", json!(true));
        self.asked = run;
        self.keeps = keeps;
        let turn = {
            let mut state = self.state.borrow_mut();
            state.turn = state.turn.wrapping_add(1);
            state.words.clear();
            (state.done, state.total) = (0, 0);
            state.waiting = true;
            state.running = None;
            state.turn
        };
        let state = Rc::clone(&self.state);
        cx.look(move |session, _, _| {
            if state.borrow().turn != turn {
                return None;
            }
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

    /// Stops the run. The next start drops what the engine holds of it.
    fn stop(&self) {
        let mut state = self.state.borrow_mut();
        state.turn = state.turn.wrapping_add(1);
        state.running = None;
        state.waiting = false;
    }

    /// Examines the next part of the font, one part a frame, so that the window stays usable.
    fn step(&mut self, ui: &Ui, cx: &Cx<'_>) {
        let (run, turn) = {
            let mut state = self.state.borrow_mut();
            if state.waiting {
                ui.ctx().request_repaint();
                return;
            }
            let Some(run) = state.running.clone() else { return };
            state.waiting = true;
            (run, state.turn)
        };
        ui.ctx().request_repaint();
        let state = Rc::clone(&self.state);
        cx.look(move |session, _, _| {
            if state.borrow().turn != turn {
                return None;
            }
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
                    Ok(found) => (state.found, state.arrived) = (Some(Rc::new(found)), true),
                    Err(e) => state.words = e,
                }
            }
            None
        });
    }

    fn act(&mut self, ui: &Ui, cx: &Cx<'_>, deed: Deed, found: Option<&Found>) {
        match deed {
            Deed::Range(at) => {
                self.range = Some(at);
                self.start(cx, false);
            }
            Deed::SelectedOnly(on) => {
                self.selected_only = on;
                self.start(cx, false);
            }
            Deed::Again => self.start(cx, false),
            Deed::Stop => self.stop(),
            Deed::Turn(at) => {
                if let Some(turned) = self.turned.get_mut(at) {
                    *turned = !*turned;
                }
                self.marks = Marks::default();
            }
            Deed::Choose(check) => {
                if self.chosen.as_ref() != Some(&check) {
                    (self.chosen, self.at) = (Some(check), None);
                    self.marks = Marks::default();
                }
            }
            Deed::Mark { unit, how, order } => {
                self.marks.choose(unit, how, &order);
                self.at = Some(unit);
            }
            Deed::Open(at) => {
                self.at = Some(at);
                self.follows = true;
                if !self.marks.units.contains(&at) {
                    self.marks.choose(at, How::Alone, &[]);
                }
                let kind = found.and_then(|found| found.kinds.iter().find(|kind| Some(&kind.check) == self.chosen.as_ref()));
                if let Some(spot) = kind.and_then(|kind| kind.units.get(at)).and_then(|unit| spotted(cx, &unit.shows)) {
                    self.opened.spot(cx, spot);
                }
            }
            Deed::Repair(check) => {
                let mut asked = self.asked.clone();
                insert(&mut asked, "checks", json!([check]));
                insert(&mut asked, "safeOnly", json!(false));
                self.plan(cx, asked);
            }
            Deed::RepairIn(check, glyphs) => {
                let mut asked = self.asked.clone();
                insert(&mut asked, "checks", json!([check]));
                insert(&mut asked, "safeOnly", json!(false));
                insert(&mut asked, "glyphs", json!(glyphs));
                self.plan(cx, asked);
            }
            Deed::RepairAll => {
                let safe: Vec<&str> = kinds_repaired(found).map(|kind| kind.check.as_str()).collect();
                let mut asked = self.asked.clone();
                insert(&mut asked, "checks", json!(safe));
                insert(&mut asked, "safeOnly", json!(true));
                self.plan(cx, asked);
            }
            Deed::Save => {
                if let Some(found) = found {
                    save(cx, Rc::clone(&self.state), Rc::clone(&found.report));
                }
            }
            Deed::Code(error) => show_code(ui, cx, &error),
            Deed::Select(names) => cx.desk(move |_, stand| {
                stand.picked = names.into_iter().collect();
                stand.front = glyphcraft_kit::state::Front::Glyphs;
                // A filter that hides them is let go of.
                stand.overview.wish = Some("view.show-in-glyphs-view");
            }),
            Deed::Master(id) => show_master(ui, cx, &id),
            Deed::Exports => show_exports(ui, cx),
            Deed::FontInfo => show_names(ui, cx),
            Deed::Name(key) => show_name(ui, cx, key),
            Deed::Metrics(master) => show_metrics(ui, cx, master.as_deref()),
            Deed::StopIgnoring(check, glyphs) => self.stop_ignoring(cx, check, glyphs),
            Deed::Ignore(check, label, glyphs) => {
                self.ignoring = Some(Ignoring { check, label, glyphs, reason: String::new(), cursor: Cursor::default() })
            }
            Deed::Value { instance, param, value } => {
                let asked = json!({ "scope": "instance", "targets": [instance], "name": param, "value": value, "addMissing": true });
                self.work(cx, "font.customParameters.set", asked);
            }
        }
    }

    /// Changes the ignore list and checks again, which is quick for the glyphs that did not change.
    fn change_ignored(&mut self, cx: &Cx<'_>, command: &'static str, asked: Value) {
        self.work(cx, command, asked);
        self.start(cx, true);
    }

    /// Takes the entries of a check for these glyphs out of the ignore list, in one step of Undo, with the master and the
    /// place an entry may name.
    fn stop_ignoring(&mut self, cx: &Cx<'_>, check: String, glyphs: Vec<Option<String>>) {
        let state = Rc::clone(&self.state);
        cx.work(move |session, _, _| {
            let done = session.query("audit.listIgnored", &json!({})).and_then(|reply| {
                let of = |entry: &&Value| {
                    let glyph = entry.get("glyph").and_then(Value::as_str);
                    word(entry, "check") == check && glyphs.iter().any(|one| one.as_deref() == glyph)
                };
                let entries: Vec<Value> = list(&reply, "entries").filter(of).cloned().collect();
                session.execute("audit.unignoreIssue", &json!({ "problems": entries }))
            });
            if let Err(e) = done {
                state.borrow_mut().words = plain(&e);
            }
            None
        });
        self.start(cx, true);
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
                    let steps = planned(&reply, state.found.as_ref().map(|found| &*found.report));
                    if steps.is_empty() {
                        state.words = "There is nothing to repair here.".to_owned();
                    } else {
                        let names: BTreeSet<&String> = steps.iter().flat_map(|step| &step.1).collect();
                        let names: Vec<String> = names.into_iter().cloned().collect();
                        let report = state.found.as_ref().map(|found| &*found.report);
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
                        let mut fixes = list(&reply, "planned").map(|one| word(one, "fix"));
                        let first = fixes.next().unwrap_or_default();
                        let fix = if fixes.all(|fix| fix == first) { first.to_owned() } else { String::new() };
                        state.plan = Some(Plan { asked, steps, skipped: list(&reply, "skipped").count(), fix, title, glyphs: Rc::new(glyphs), at });
                    }
                }
                Err(e) => state.words = plain(&e),
            }
            None
        });
    }

    /// 23.6.1 Repair.
    fn ask_repair(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(plan) = self.state.borrow().plan.clone() else { return };
        let buttons = vec![Button::cancel(), Button::action(repair_words(&plan.fix, plan.glyphs.len()))];
        let em = cx.font().map_or(1000.0, |font| f64::from(font.units_per_em));
        let mut taken = None;
        let given = cx.dialog(ui, &Dialog::new("repair", "Repair", 400.0, buttons), |ui| {
            let look = Look::of(ui);
            let shown = plan.glyphs.get(plan.at);
            // What is done to the whole font has no picture.
            let font_wide = plan.steps.iter().filter(|step| step.1.is_empty()).map(|step| step.0.as_str());
            let title = if plan.title.is_empty() {
                let of = |step: &&(String, Vec<String>)| shown.is_some_and(|shown| step.1.contains(&shown.name));
                plan.steps.iter().filter(of).map(|step| told(&step.0)).collect::<Vec<_>>().join(", ")
            } else {
                ours(&plan.title).shown().to_owned()
            };
            ScrollArea::vertical().id_salt("font wide").max_height(80.0).show(ui, |ui| {
                font_wide.for_each(|what| {
                    ui.add(egui::Label::new(RichText::new(told(what)).color(look.text)).wrap());
                });
            });
            if let Some(shown) = shown {
                let what: Vec<String> = plan.steps.iter().filter(|step| step.1.contains(&shown.name)).map(|step| told(&step.0)).collect();
                ui.add(egui::Label::new(RichText::new(title).strong().color(look.text)).wrap()).on_hover_text(what.join("\n"));
                if shown.drawing.is_some() && (!shown.same_outline || shown.spacing) {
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
                quiet(ui, count!(plan.skipped, "{n} problem left as it is.", "{n} problems left as they are.").shown());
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
        self.start(cx, true);
    }

    /// 23.6.2 Ignore.
    fn ask_ignore(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(ignoring) = self.ignoring.as_mut() else { return };
        let buttons = vec![Button::cancel(), Button::action("Ignore")];
        let given = cx.dialog(ui, &Dialog::new("ignore", "Ignore", 340.0, buttons), |ui| {
            ui.horizontal(|ui| {
                if let ([name], Some(doc), Some(master)) = (ignoring.glyphs.as_slice(), cx.doc(), cx.master()) {
                    let (place, read) = ui.allocate_exact_size(vec2(36.0, 44.0), Sense::hover());
                    cx.letters.paint_in(ui.painter(), doc, name, master, place, Look::of(ui).ink);
                    read.on_hover_text(name);
                }
                warning(ui, "Problem");
                let check = ours(&ignoring.label);
                let words = match ignoring.glyphs.len() {
                    0 => fill!("{check}, in the whole font", check),
                    1 => check,
                    n => count!(n, "{check}, in {n} glyph", "{check}, in {n} glyphs", check),
                };
                ui.add(egui::Label::new(RichText::new(words.shown()).color(Look::of(ui).text)).wrap());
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
        let check = ignoring.check;
        let mut asked = match ignoring.glyphs.as_slice() {
            [] => json!({ "check": check }),
            [glyph] => json!({ "check": check, "glyph": glyph }),
            several => json!({ "problems": several.iter().map(|glyph| json!({ "check": check, "glyph": glyph })).collect::<Vec<_>>() }),
        };
        if !ignoring.reason.trim().is_empty() {
            insert(&mut asked, "reason", json!(ignoring.reason.trim()));
        }
        self.change_ignored(cx, "audit.ignoreIssue", asked);
    }
}

/// Where the letter of a unit is opened, without the nodes its layer no longer has: the results can be older than the font.
fn spotted(cx: &Cx<'_>, shows: &Shows) -> Option<Spotted> {
    use glyphcraft_kit::engine::model::Shape;
    match shows {
        Shows::Glyph(spot) => {
            let glyph = cx.font()?.glyph(&spot.glyph)?;
            let master = spot.masters.first().cloned();
            let layer = spot.layer.as_ref().or(master.as_ref()).and_then(|id| glyph.layer(id));
            let shape = |at: usize| layer.and_then(|layer| layer.shapes.get(at));
            let has = |(path, node): &(usize, usize)| matches!(shape(*path), Some(Shape::Path(path)) if path.nodes.len() > *node);
            let nodes: Vec<(usize, usize)> = spot.nodes.iter().copied().filter(has).collect();
            let shapes = if nodes.is_empty() { spot.shapes.iter().copied().filter(|at| shape(*at).is_some()).collect() } else { Vec::new() };
            let layer = spot.layer.clone().filter(|_| layer.is_some());
            Some(Spotted { glyph: spot.glyph.clone(), master, layer, nodes, shapes, background: false })
        }
        Shows::Pair { letters, masters, .. } => {
            let glyph = letters.iter().flatten().next()?.clone();
            Some(Spotted { glyph, master: masters.first().cloned(), ..Spotted::default() })
        }
        Shows::Style(_) | Shows::Words { .. } => None,
    }
}

/// The engine's names between backticks, in quotation marks.
fn quoted(words: &str) -> String {
    words
        .split('`')
        .enumerate()
        .map(|(at, part)| if at == 0 { part.to_owned() } else { format!("{}{part}", if at % 2 == 1 { '“' } else { '”' }) })
        .collect()
}

/// What the button of the repair `fix` says for `n` glyphs; without a number where it is the font as a whole that is repaired.
fn repair_words(fix: &str, n: usize) -> Label<'static> {
    let (alone, counted) = match fix {
        "removeGlyphs" => ("Don't Export", fill!("Don't Export {n}", n)),
        "clearGlyph" => ("Clear", fill!("Clear {n}", n)),
        "useProductionNames" => ("Rename on Export", fill!("Rename on Export {n}", n)),
        "setGdefClasses" => ("Make Base Glyphs", fill!("Make Base Glyphs {n}", n)),
        "updateGlyphInfo" => ("Reset Unicode of", fill!("Reset Unicode of {n}", n)),
        "removeCodepoints" => ("Remove Unicode of", fill!("Remove Unicode of {n}", n)),
        "addMandatoryGlyphs" | "addAnchors" => ("Add", fill!("Add {n}", n)),
        "addDefaultLanguagesystem" | "addScriptLanguagesystem" => ("Add Language System", fill!("Add Language System {n}", n)),
        "autohint" => ("Autohint", fill!("Autohint {n}", n)),
        "decomposeComponents" => ("Decompose", fill!("Decompose {n}", n)),
        "flattenComponents" => ("Flatten", fill!("Flatten {n}", n)),
        "removeDuplicateComponents" | "removeDuplicateContours" | "removeDuplicateAnchors" | "deleteTinyContours" => {
            ("Delete in", fill!("Delete in {n}", n))
        }
        "removeOverlap" => ("Remove Overlap in", fill!("Remove Overlap in {n}", n)),
        "tidyPaths" => ("Tidy", fill!("Tidy {n}", n)),
        "correctPathDirection" => ("Turn Paths in", fill!("Turn Paths in {n}", n)),
        "snapToMetric" | "snapHandles" => ("Snap", fill!("Snap {n}", n)),
        "convertCurveType" => ("Convert", fill!("Convert {n}", n)),
        "eraseOpenCorners" => ("Trim", fill!("Trim {n}", n)),
        "addExtremes" => ("Add Extremes to", fill!("Add Extremes to {n}", n)),
        "addInflections" => ("Add Inflections to", fill!("Add Inflections to {n}", n)),
        "closePaths" => ("Close Paths in", fill!("Close Paths in {n}", n)),
        "roundCoordinates" => ("Round", fill!("Round {n}", n)),
        "alignHandles" => ("Align Handles in", fill!("Align Handles in {n}", n)),
        "setSmooth" => ("Make Smooth in", fill!("Make Smooth in {n}", n)),
        "harmonize" => ("Harmonize", fill!("Harmonize {n}", n)),
        "setStartPoint" => ("Set Start Points in", fill!("Set Start Points in {n}", n)),
        "cleanKerning" => ("Delete Pairs", fill!("Delete Pairs {n}", n)),
        "dropTables" | "dropAxis" => ("Remove", fill!("Remove {n}", n)),
        "updateMetrics" => ("Set Metrics of", fill!("Set Metrics of {n}", n)),
        "sortZones" => ("Sort Zones", fill!("Sort Zones {n}", n)),
        "realignComponents" => ("Realign", fill!("Realign {n}", n)),
        "zeroMarkWidths" => ("Set Width to 0 in", fill!("Set Width to 0 in {n}", n)),
        "reorderFeatures" => ("Reorder Features", fill!("Reorder Features {n}", n)),
        "matchMasters" | "fixCompatibility" => ("Match Masters of", fill!("Match Masters of {n}", n)),
        "syncFamilyValues" | "syncStyleLinking" | "syncVersion" | "syncVerticalMetrics" => ("Synchronize", fill!("Synchronize {n}", n)),
        _ => ("Repair", fill!("Repair {n}", n)),
    };
    if n == 0 { alone.into() } else { counted }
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

fn save(cx: &Cx<'_>, state: Rc<RefCell<State>>, report: Rc<Value>) {
    let pick = FilePick {
        saves: true,
        title: t("Save Report").to_owned(),
        kinds: vec![(t("Report").to_owned(), vec!["html", "md", "txt", "json"])],
        name: Some("checks.html".to_owned()),
    };
    cx.pick(pick, move |session, path| {
        let reply = session.execute("audit.export", &json!({ "path": path, "results": &*report }));
        state.borrow_mut().words = reply.err().map(|e| plain(&e)).unwrap_or_default();
        None
    });
}

fn quiet(ui: &mut Ui, words: &str) {
    ui.label(RichText::new(words).size(size::WORDS).color(Look::of(ui).quiet));
}

fn number(value: &Value, key: &str) -> u64 {
    value.get(key).and_then(Value::as_u64).unwrap_or(0)
}

fn insert(params: &mut Value, key: &str, value: Value) {
    if let Some(map) = params.as_object_mut() {
        map.insert(key.to_owned(), value);
    }
}
