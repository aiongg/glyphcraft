//! 22.2.3 Checks: the mistakes of the whole font, errors first, one line for each kind.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

use craft::ui::contract::{Bind, ShowContainer as _};
use craft::ui::dialog::Dialog;
use craft::ui::sections::{DialogRole, FooterButton};
use egui::{Align, FontId, Layout, RichText, ScrollArea, Sense, Ui, vec2};
use glyphcraft_kit::controls::{button, button_if, check, icon_button, pick, segments, text};
use glyphcraft_kit::menu::{context_menu, menu_row};
use glyphcraft_kit::{Cx, FilePick, Look, Part, Room, Value, gap, icons, json, plain, size};
use glyphcraft_widgets::form;

use crate::opened::Opened;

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

/// All results of one check.
#[derive(Default)]
struct Kind {
    check: String,
    label: String,
    /// 0 an error, 1 a warning, 2 a hint.
    severity: u8,
    /// Each glyph once.
    glyphs: Vec<String>,
    /// What the first result says, for a kind that names no glyph.
    message: String,
    count: usize,
    /// Whether a repair is offered.
    repairable: bool,
    safe: bool,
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
    words: String,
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
        let count = isize::try_from(kind.glyphs.len()).unwrap_or(0).max(1);
        let next = usize::try_from((isize::try_from(at).unwrap_or(0) + by).rem_euclid(count)).unwrap_or(0);
        if let Some(name) = kind.glyphs.get(next) {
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
        let count =
            |severity: u8| found.kinds.iter().filter(|kind| kind.severity == severity && !usual(&kind.check)).map(|kind| kind.count).sum::<usize>();
        let (errors, warnings, hints) = (count(0), count(1), count(2));
        quiet(ui, &format!("{}, {}, {}", several(errors, "error"), several(warnings, "warning"), several(hints, "hint")));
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
            Deed::Ignore(check, label, glyph) => self.ignoring = Some(Ignoring { check, label, glyph, reason: String::new() }),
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
                Ok(reply) => match planned(&reply) {
                    Some(words) => state.plan = Some(Plan { asked, words }),
                    None => state.words = "There is nothing to repair here.".to_owned(),
                },
                Err(e) => state.words = plain(&e),
            }
            None
        });
    }

    fn foot(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let (safe, report) = match self.state.borrow().found.as_ref() {
            Some(found) => (found.kinds.iter().any(|kind| kind.safe), Some(found.report.clone())),
            None => (false, None),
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
                if button_if(ui, "Repair All…", safe) {
                    let mut asked = self.asked.clone();
                    insert(&mut asked, "safeOnly", json!(true));
                    self.plan(cx, asked);
                }
            });
        });
    }

    /// 23.6.1 Repair.
    fn ask_repair(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(plan) = self.state.borrow().plan.clone() else { return };
        let buttons = vec![FooterButton::new("Cancel", DialogRole::Cancel), FooterButton::new("Repair", DialogRole::Accept)];
        let mut open = true;
        let shown = Dialog::new("Repair".to_owned()).opened(Bind::bound(&mut open)).buttons(buttons).show(ui, |ui, _| {
            ui.set_width(360.0);
            ui.add(egui::Label::new(&plan.words).wrap());
        });
        if shown.picked.is_none() && shown.closed.is_none() {
            return;
        }
        self.state.borrow_mut().plan = None;
        if shown.picked != Some(1) {
            return;
        }
        self.work(cx, "audit.fix", plan.asked);
        self.start(cx);
    }

    /// 23.6.2 Ignore.
    fn ask_ignore(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(ignoring) = self.ignoring.as_mut() else { return };
        let buttons = vec![FooterButton::new("Cancel", DialogRole::Cancel), FooterButton::new("Ignore", DialogRole::Accept)];
        let mut open = true;
        let shown = Dialog::new("Ignore".to_owned()).opened(Bind::bound(&mut open)).buttons(buttons).show(ui, |ui, _| {
            ui.set_width(360.0);
            let on = ignoring.glyph.as_deref().unwrap_or("the whole font");
            ui.add(egui::Label::new(format!("{}, in {on}", ignoring.label)).wrap());
            form::row(ui, "Reason", |ui| {
                if let Some(reason) = text(ui, "Reason", &ignoring.reason, true, 250.0) {
                    ignoring.reason = reason;
                }
            });
        });
        if shown.picked.is_none() && shown.closed.is_none() {
            return;
        }
        let Some(ignoring) = self.ignoring.take() else { return };
        if shown.picked != Some(1) {
            return;
        }
        let mut asked = json!({ "check": ignoring.check });
        if let Some(glyph) = ignoring.glyph {
            insert(&mut asked, "glyph", json!(glyph));
        }
        if !ignoring.reason.is_empty() {
            insert(&mut asked, "reason", json!(ignoring.reason));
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
        let name = egui::Rect::from_min_max(egui::pos2(rect.left() + size::ICON + gap::S, rect.top()), egui::pos2(right - 48.0, rect.bottom()));
        glyphcraft_kit::controls::words(ui, name, &kind.label, look.text);
        ui.painter().text(egui::pos2(right - gap::S, rect.center().y), egui::Align2::RIGHT_CENTER, kind.count, font, look.quiet);
        if repairs {
            let place = egui::Rect::from_min_max(egui::pos2(right, rect.top()), rect.max);
            ui.scope_builder(egui::UiBuilder::new().max_rect(place).layout(Layout::right_to_left(Align::Center)), |ui| {
                if button(ui, "Repair…") {
                    deeds.push(Deed::Repair(kind.check.clone()));
                }
            });
        }
        if response.clicked() {
            match kind.glyphs.first() {
                Some(name) => deeds.push(Deed::Glyph(kind.check.clone(), 0, name.clone())),
                None => deeds.push(Deed::FontInfo),
            }
        }
        context_menu(ui, &response, &kind.label, |ui| {
            if menu_row(ui, "Select Glyphs", !kind.glyphs.is_empty()) {
                deeds.push(Deed::Select(kind.glyphs.clone()));
            }
            if menu_row(ui, "Ignore…", true) {
                deeds.push(Deed::Ignore(kind.check.clone(), kind.label.clone(), None));
            }
        });
        let indent = size::ICON + gap::S;
        if kind.glyphs.is_empty() {
            // A problem of the whole font: what the first result says, in full under the pointer.
            let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL - gap::XS), Sense::hover());
            let text = rect.with_min_x(rect.left() + indent);
            glyphcraft_kit::controls::words_in(ui, text, &kind.message, FontId::proportional(size::SMALL), look.quiet, egui::Align2::LEFT_CENTER);
            response.on_hover_text(&kind.message);
            return;
        }
        ui.horizontal(|ui| {
            ui.add_space(indent);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = gap::S;
                let all = open.contains(&kind.check);
                let most = if all { NAMED_AT_MOST } else { NAMED };
                for (at, glyph) in kind.glyphs.iter().take(most).enumerate() {
                    let response = ui.add(egui::Label::new(RichText::new(glyph).size(size::SMALL).color(look.hold)).sense(Sense::click()));
                    if response.clicked() {
                        deeds.push(Deed::Glyph(kind.check.clone(), at, glyph.clone()));
                    }
                    context_menu(ui, &response, glyph, |ui| {
                        if menu_row(ui, "Ignore…", true) {
                            deeds.push(Deed::Ignore(kind.check.clone(), kind.label.clone(), Some(glyph.clone())));
                        }
                    });
                }
                let rest = kind.glyphs.len().saturating_sub(most);
                if rest > 0 || all && kind.glyphs.len() > NAMED {
                    let words = if rest > 0 { format!("{rest} more") } else { "Fewer".to_owned() };
                    if ui.add(egui::Label::new(RichText::new(words).size(size::SMALL).color(look.quiet)).sense(Sense::click())).clicked()
                        && !open.remove(&kind.check)
                    {
                        open.insert(kind.check.clone());
                    }
                }
            });
        });
    });
}

/// The heading of the group that is closed at the start; `true` when it was clicked.
fn fold(ui: &mut Ui, words: &str, open: bool) -> bool {
    let look = Look::of(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, words));
    let arrow = if open { "chevron-down" } else { "chevron-right" };
    icons::paint(ui.painter(), egui::pos2(rect.left() + size::ICON / 2.0, rect.center().y), arrow, 12.0, look.icon);
    let text = rect.with_min_x(rect.left() + size::ICON + gap::S);
    glyphcraft_kit::controls::words(ui, text, words, look.quiet);
    response.clicked()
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
    Ok(Found { revision, kinds: kinds(&report, &labels), ignored, report })
}

/// The results by check: errors first, then warnings, then hints, each in the order the engine gives them.
fn kinds(report: &Value, labels: &HashMap<&str, &str>) -> Vec<Kind> {
    let mut kinds: Vec<Kind> = Vec::new();
    let mut places: BTreeMap<String, (usize, BTreeSet<String>)> = BTreeMap::new();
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
        let (at, seen) = places.entry(check.to_owned()).or_insert_with(|| {
            kinds.push(Kind {
                check: check.to_owned(),
                label: labels.get(check).map_or(check, |label| label).to_owned(),
                severity,
                message: word(result, "message").to_owned(),
                ..Kind::default()
            });
            (kinds.len() - 1, BTreeSet::new())
        });
        let Some(kind) = kinds.get_mut(*at) else { continue };
        kind.severity = kind.severity.min(severity);
        kind.count += 1;
        if let Some(glyph) = result.get("location").and_then(|place| place.get("glyph")).and_then(Value::as_str)
            && !glyph.is_empty()
            && seen.insert(glyph.to_owned())
        {
            kind.glyphs.push(glyph.to_owned());
        }
        let fix = |key: &str| result.get("fix").and_then(|fix| fix.get(key)).and_then(Value::as_bool) == Some(true);
        kind.repairable |= fix("available");
        kind.safe |= fix("available") && fix("safe");
    }
    kinds.sort_by_key(|kind| kind.severity);
    kinds
}

/// What a repair would change, in a sentence; `None` when nothing.
fn planned(reply: &Value) -> Option<String> {
    let mut glyphs: Vec<&str> = list(reply, "planned").filter_map(|one| one.get("glyph").and_then(Value::as_str)).collect();
    glyphs.sort_unstable();
    glyphs.dedup();
    let steps = list(reply, "planned").count();
    if steps == 0 {
        return None;
    }
    let skipped = list(reply, "skipped").count();
    let mut words = match glyphs.len() {
        0 => format!("{} in Font Info.", several(steps, "change")),
        count => {
            let named = glyphs.iter().take(NAMED).copied().collect::<Vec<_>>().join(", ");
            let more = count.saturating_sub(NAMED);
            let more = if more > 0 { format!(" and {more} more") } else { String::new() };
            format!("{} in {}: {named}{more}.", several(steps, "change"), several(count, "glyph"))
        }
    };
    if skipped > 0 {
        words.push_str(&format!(" {skipped} left as they are."));
    }
    Some(words)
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
