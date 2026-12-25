//! The panel Compare (card B2): what differs between the font and another version of it or another font, and taking single
//! changes over from there. The comparison is in [`crate::places::compare`].

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use craft_ext::ui::runtime::shown::{is_recent, passes};
use egui::{Color32, Key, Modifiers, Painter, Rect, Ui, pos2, vec2};
use serde_json::{Value, json};

use super::super::frame::panels::{Body, PanelDef, Stands};
use super::super::kern::chosen::{Chosen, Keys};
use super::super::{Canvas, Edit, refused};
use crate::app::document_menu;
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::places::compare::other::With;
use crate::places::compare::rows::{Lead, PICTURES, weight_there};
use crate::places::compare::{Answer, Compare, CompareWords, DISK, Item, VERSIONS};
use crate::places::kit::panel::{
    Button, Choice, HeadIcon, List, MenuRow, Row, RowTurn, Section, banner, body_and_foot, context_menu, empty, foot, long_list, one, row,
};
use crate::places::kit::{Icon, Way};
use crate::places::shared::pan;
use crate::places::shared::stand::Stand;
use crate::places::tokens::{Look, part};
use crate::places::{PlaceCx, Press, Seen, features, inset, weights};

pub const DEF: PanelDef =
    PanelDef::new("edit.compare", |w| &w.edit_compare, |w| &w.edit_compare_for, "compare", Stands::Window(None), Body::Own(show)).menu(rows, picked);

/// The files compared with lately among the work this computer keeps.
pub const WORK: &str = "compare.files";

/// The rows of the panel's menu.
const ALONE: &str = "compare.alone";
const ALL: &str = "compare.all";
const REVERT: &str = "compare.revert";
const AGAIN: &str = "compare.again";
const KEEP: &str = "compare.keep";
const MASTERS: &str = "compare.masters";
/// Those of a row's menu, and the icons.
const TAKE: &str = "compare.take";
const TAKE_AT: &str = "compare.takeAt";
const SAME: &str = "compare.same";
const LEAD: &str = "compare.lead";
const OVERLAY: &str = "compare.overlay";
const STOP: &str = "compare.stop";

/// What the panel keeps from pass to pass.
#[derive(Default)]
pub struct State {
    compare: Compare,
    chosen: Chosen<Item>,
    /// The keyboard while the list has it.
    keys: Keys,
    /// The change whose menu was opened last.
    menu: Option<Item>,
    /// The other font's glyphs show behind those of the texts that differ.
    overlay: bool,
    /// Only the other font's glyphs show on the canvas.
    alone: bool,
    /// The setting [`VERSIONS`].
    keeps: bool,
    /// The font and its glyph when the panel last looked.
    doc: Option<u64>,
    glyph: Option<Arc<str>>,
    /// The pass the panel showed in last.
    seen: u64,
}

/// What can be chosen in the second list.
#[derive(Clone, PartialEq)]
enum Pick {
    With(With),
    Open,
}

/// What was done in the body.
enum Act {
    /// A row of the list of fonts.
    Font(usize),
    With(Pick),
    Again,
    /// The list has the keyboard.
    Keys,
    Press(usize, Modifiers),
    Open(usize),
    Take(usize),
    /// The menu of a row opens.
    Menu(usize),
    /// A row of that menu.
    Row(&'static str, usize),
}

/// Opens the panel, from any place.
pub fn command() -> CommandRef {
    CommandRef::with_params("window.togglePanel", json!({ "panel": DEF.id, "show": true }))
}

fn rows(edit: &Edit, ui: &Ui) -> Vec<MenuRow> {
    let words = Env::of(ui).words::<CompareWords>();
    let state = &edit.panels.compare;
    let mut rows = vec![
        MenuRow::new(ALONE, words.alone.as_str()).key("Space").on(state.alone),
        MenuRow::Line,
        MenuRow::new(ALL, words.select_all.as_str()),
        MenuRow::new(AGAIN, words.again.as_str()),
    ];
    if let Some(version) = state.compare.reverts_to(&words) {
        rows.push(MenuRow::new(REVERT, words.revert.fill(&[("version", version.as_str())])));
    }
    rows.push(MenuRow::Line);
    if DISK {
        rows.push(MenuRow::new(KEEP, words.keep.as_str()).on(state.keeps));
    }
    rows.push(MenuRow::new(MASTERS, words.compare_masters.as_str()));
    rows
}

fn picked(edit: &mut Edit, id: &'static str, cx: &mut PlaceCx<'_>) {
    let state = &mut edit.panels.compare;
    match id {
        ALONE => state.alone = !state.alone,
        ALL => {
            if let Some(items) = state.compare.answer(cx).map(|a| Rc::clone(&a.items)) {
                state.chosen.all(&items);
                state.keys.take();
            }
        }
        AGAIN => state.compare.again(),
        REVERT => state.compare.revert(cx),
        KEEP => {
            let set = cx.old_window().session.settings_mut().set(VERSIONS, Value::Bool(!state.keeps));
            if let Err(error) = set {
                let why = refused(cx, &error.to_string());
                cx.say(why);
            }
        }
        MASTERS => cx.fire(CommandRef::new("edit.compareFonts")),
        _ => {}
    }
    if let Some(ctx) = &cx.old_window().window {
        ctx.request_repaint();
    }
}

fn show(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    let words = Env::of(ui).words::<CompareWords>();
    let state = &mut edit.panels.compare;
    if !is_recent(ui.ctx(), state.seen) {
        // The comparison begins with the canvas, which can have come before the panel.
        ui.ctx().request_repaint();
    }
    state.seen = passes(ui.ctx());
    state.follow(cx);
    let before = state.before(cx, &words);
    let session = &cx.old_window().session;
    state.keeps = session.settings().get_bool(VERSIONS).unwrap_or(false);
    let open: Vec<_> = document_menu::open_documents(session).into_iter().take(session.documents().len()).collect();

    let State { compare, chosen, keys, overlay, .. } = state;
    let compare: &Compare = compare;
    let answer = compare.answer(cx);
    let takes = answer.is_some_and(|answer| chosen.rows(&answer.items).iter().any(Item::takes));
    let list = Listed { compare, before: &before, high: ui.available_height() - part::foot(), words: &words };
    let percent = compare.progress().filter(|_| answer.is_none()).map(|part| format!("{:.0}", (part * 100.0).floor()));
    let body = |ui: &mut Ui| {
        let top = ui.cursor().top();
        ui.add_space(part::M);
        let act = fonts(ui, &open, compare, &words);
        let Some(answer) = answer else { return act.or(waiting(ui, compare.why(), percent.as_deref(), &words)) };
        act.or(list.show(ui, cx, answer, (chosen, keys), top))
    };
    let under = |ui: &mut Ui| {
        if answer.is_none() && compare.progress().is_some() {
            return stop(ui, &words);
        }
        let over = HeadIcon::new(OVERLAY, Icon::Compare, words.overlay.as_str()).on(*overlay).off(answer.is_none());
        foot(ui, vec![over], vec![HeadIcon::new(TAKE, Icon::Swap, words.use_other.as_str()).key("T").off(!takes)])
    };
    let (act, pressed) = body_and_foot(ui, "edit.compare", body, under);
    let state = &mut edit.panels.compare;
    match pressed {
        Some(OVERLAY) => state.overlay = !state.overlay,
        Some(TAKE) => state.take(None, cx),
        Some(STOP) => state.compare.stop(),
        _ => {}
    }
    match act {
        Some(Act::Font(nth)) => {
            if let Some(font) = open.into_iter().nth(nth) {
                cx.fire(font.command);
            }
        }
        Some(Act::With(Pick::Open)) => state.compare.pick_file(ui, cx),
        Some(act) => state.act(act, cx),
        None => {}
    }
    state.compare.made_later(ui);
}

/// The two lists: the open fonts, and what the active one is compared with.
fn fonts(ui: &mut Ui, open: &[document_menu::OpenDocument], compare: &Compare, words: &CompareWords) -> Option<Act> {
    let t = Tongue::of(ui);
    let active = open.iter().position(|font| font.active);
    let fonts: Vec<Choice<usize>> = open.iter().enumerate().map(|(nth, font)| Choice::new(nth, document_menu::drawn(&t, &font.label))).collect();
    let mut with: Vec<Choice<Pick>> = compare.choices(words).into_iter().map(|(with, name)| Choice::new(Pick::With(with), name)).collect();
    if DISK {
        with.push(Choice::new(Pick::Open, words.open_font.as_str()));
    }
    let now = compare.with().cloned().map(Pick::With);
    Section::bare(ui, "compare.fonts", |ui| {
        let rect = row(ui, words.font.as_str());
        let font = List::new(words.font.as_str(), active.as_ref(), &fonts).show(ui, rect).map(Act::Font);
        let rect = row(ui, words.with.as_str());
        let with = List::new(words.with.as_str(), now.as_ref(), &with).show(ui, rect).map(Act::With);
        font.or(with)
    })
}

/// What stands in the place of the list until there is one: how far the comparison is, or why it ended.
fn waiting(ui: &mut Ui, why: Option<&str>, percent: Option<&str>, words: &CompareWords) -> Option<Act> {
    Section::bare(ui, "compare.waiting", |ui| {
        let Some(why) = why else {
            if let Some(percent) = percent {
                empty(ui, &words.comparing.fill(&[("n", percent)]));
            }
            return None;
        };
        empty(ui, if why.is_empty() { words.stopped.as_str() } else { words.failed.as_str() });
        if !why.is_empty() {
            let why = plain_text::refusal(&Tongue::of(ui), why, None);
            empty(ui, &why);
        }
        let rect = one(ui);
        Button::new(words.again.as_str()).show(ui, rect).clicked().then_some(Act::Again)
    })
}

/// The bottom row while the font is compared for the first time.
fn stop(ui: &mut Ui, words: &CompareWords) -> Option<&'static str> {
    let line = ui.available_rect_before_wrap();
    let button = Button::new(words.stop.as_str());
    let right = line.right() - part::S;
    let wide = button.width(ui).min((right - line.left() - part::S).max(0.0));
    let rect = Rect::from_center_size(pos2(right - wide / 2.0, line.center().y), vec2(wide, part::field()));
    button.show(ui, Way::of(line).rect(rect)).clicked().then_some(STOP)
}

/// The list of what differs.
struct Listed<'a> {
    compare: &'a Compare,
    /// What the menu that is open says of its change.
    before: &'a [String],
    /// The room of the body, from its top.
    high: f32,
    words: &'a CompareWords,
}

impl Listed<'_> {
    /// Shows it in what is left of the body, which began at `top`.
    fn show(&self, ui: &mut Ui, cx: &PlaceCx<'_>, answer: &Answer, (chosen, keys): (&mut Chosen<Item>, &mut Keys), top: f32) -> Option<Act> {
        let words = self.words;
        let there = weight_there(answer, cx);
        if let Some(had) = answer.other().read.scaled {
            let _ = banner(ui, Icon::Info, &words.scaled.fill(&[("n", had.to_string().as_str())]), Vec::new());
        }
        if there.is_none() {
            let name = cx.view.weight().map(|w| w.name.clone()).unwrap_or_default();
            let _ = banner(ui, Icon::Warning, &words.no_master.fill(&[("master", name.as_str())]), Vec::new());
        }
        if answer.items.is_empty() {
            return Section::bare(ui, "compare.same", |ui| {
                empty(ui, words.same.as_str());
                None
            });
        }
        // A point less than there is: the body itself has nothing to scroll.
        let high = (self.high - (ui.cursor().top() - top) - 1.0).max(part::row());
        let area = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), high));
        let list = keys.widget(ui, area, cx.slot.with("compare rows"), words.changes.as_str(), cx.now());
        let mut act = list.clicked().then_some(Act::Keys);
        let lead = if std::mem::take(&mut chosen.reveal) { chosen.lead() } else { None };
        let mut reveal = lead.and_then(|lead| answer.items.iter().position(|item| item == lead));
        long_list(ui, "compare.changes", high, answer.items.len(), |ui, nth| {
            if let Some(to) = reveal.take() {
                let y = ui.cursor().top() + (to as f32 - nth as f32) * part::row();
                let rect = Rect::from_min_size(pos2(ui.max_rect().left(), y), vec2(1.0, part::row()));
                ui.scroll_to_rect_animation(rect, None, egui::style::ScrollAnimation::none());
            }
            let Some(item) = answer.items.get(nth) else { return };
            let Some(told) = self.compare.told(answer, nth, there.as_ref(), cx, words) else { return };
            let paint = |ui: &Ui, room: Rect| self.compare.draw(ui, room, answer, nth, there.as_ref(), cx);
            let swap = HeadIcon::new(TAKE, Icon::Swap, words.use_other.as_str()).key("T").off(!item.takes());
            let line = Row::new(nth, &told.name).quiet(&told.quiet).paint(PICTURES, &paint).icons(vec![swap]).on(chosen.has(item));
            inset(ui, part::SIDE, |ui| {
                let (response, turn) = line.show(ui);
                let response = response.on_hover_text(told.tip.as_str());
                match turn {
                    Some(RowTurn::Press(mods)) => act = Some(Act::Press(nth, mods)),
                    Some(RowTurn::Open) => act = Some(Act::Open(nth)),
                    Some(RowTurn::Icon(_)) => act = Some(Act::Take(nth)),
                    Some(RowTurn::Check(_)) | None => {}
                }
                if response.secondary_clicked() {
                    act = Some(Act::Menu(nth));
                }
                let rows = self.menu(answer, nth, item, chosen, cx);
                if let Some(id) = context_menu(ui, &response, &told.name, &rows) {
                    act = Some(Act::Row(id, nth));
                }
            });
        });
        act
    }

    /// The menu of a row.
    fn menu(&self, answer: &Answer, nth: usize, item: &Item, chosen: &Chosen<Item>, cx: &PlaceCx<'_>) -> Vec<MenuRow> {
        let words = self.words;
        let mut rows = vec![MenuRow::new(TAKE, words.use_other.as_str()).key("T").off(!item.takes())];
        if let Some((_, name)) = held_master(cx).filter(|(id, _)| answer.takes_at(nth, id)) {
            rows.push(MenuRow::new(TAKE_AT, words.use_other_at.fill(&[("master", name.as_str())])));
        }
        rows.push(MenuRow::Line);
        rows.push(MenuRow::new(SAME, words.select_same.as_str()));
        if let Some(lead) = self.compare.leads(answer, nth, cx) {
            rows.push(MenuRow::new(LEAD, lead.title(words)).key("Enter"));
        }
        if !self.before.is_empty() && chosen.lead() == Some(item) {
            rows.push(MenuRow::Line);
            rows.extend(self.before.iter().cloned().map(MenuRow::Head));
        }
        rows
    }
}

/// The master one holds, by its id and its name; `None` between two of them.
fn held_master(cx: &PlaceCx<'_>) -> Option<(String, String)> {
    let weight = cx.view.weight()?;
    Some((weight.drawn.clone()?, weight.name.clone()))
}

impl State {
    /// What goes on in every pass of the canvas, whether the panel shows or not.
    pub fn tend(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        self.compare.tend(ui, cx, is_recent(ui.ctx(), self.seen));
    }

    /// Follows the font and the glyph one holds when they changed elsewhere.
    fn follow(&mut self, cx: &PlaceCx<'_>) {
        if self.doc.replace(cx.view.doc.id) != Some(cx.view.doc.id) {
            self.chosen.clear();
            self.menu = None;
            self.glyph = None;
        }
        let Some(answer) = self.compare.answer(cx) else { return };
        let same = self.glyph.as_deref() == Some(&*cx.glyph);
        if same && (self.chosen.lead().is_some() || self.chosen.several()) {
            return;
        }
        self.glyph = Some(Arc::clone(&cx.glyph));
        if let Some(item) = answer.item_of(&cx.glyph) {
            self.chosen.only(item);
            self.chosen.reveal = true;
        } else if !same {
            self.chosen.clear();
        }
    }

    /// What the menu that is open says of its change.
    fn before(&mut self, cx: &PlaceCx<'_>, words: &CompareWords) -> Vec<String> {
        let Some(answer) = self.compare.answer(cx) else { return Vec::new() };
        let menu = self.menu.as_ref().filter(|menu| self.chosen.lead() == Some(*menu));
        let at = menu.and_then(|menu| answer.items.iter().position(|item| item == menu));
        at.map(|nth| self.compare.before(nth, cx, words)).unwrap_or_default()
    }

    /// Holds the glyph of the change at `nth` on the canvas, at the master the row names when it is the same at the held one.
    fn hold(&mut self, nth: usize, cx: &mut PlaceCx<'_>) {
        let lead = self.compare.answer(cx).and_then(|answer| self.compare.leads(answer, nth, cx));
        if let Some(Lead::Glyph { name, master }) = lead {
            match master.and_then(|id| Stand::at_master(&cx.view.doc.font, &id)) {
                Some(at) => cx.hold_at(&name, at),
                None => cx.hold(&name),
            }
            self.glyph = Some(name);
        }
    }

    /// Asks for the other version of the chosen changes, at the drawing `only` or all of them.
    fn take(&mut self, only: Option<String>, cx: &PlaceCx<'_>) {
        let State { compare, chosen, .. } = self;
        compare.take(|item| chosen.has(item), only, cx);
    }

    fn act(&mut self, act: Act, cx: &mut PlaceCx<'_>) {
        match act {
            Act::With(Pick::With(with)) => self.compare.choose(with),
            Act::Again => self.compare.again(),
            Act::Keys => self.keys.take(),
            Act::Press(nth, _) | Act::Open(nth) | Act::Take(nth) | Act::Menu(nth) | Act::Row(_, nth) => {
                let Some(items) = self.compare.answer(cx).map(|a| Rc::clone(&a.items)) else { return };
                let Some(item) = items.get(nth) else { return };
                self.at(act, nth, item, &items, cx);
            }
            Act::Font(_) | Act::With(Pick::Open) => {}
        }
    }

    /// Something was done with the change `item`, at `nth` of the list `items`.
    fn at(&mut self, act: Act, nth: usize, item: &Item, items: &[Item], cx: &mut PlaceCx<'_>) {
        if let Act::Press(_, mods) = act {
            self.keys.take();
            if self.chosen.press(items, item, mods) {
                self.hold(nth, cx);
            }
            return;
        }
        // A menu and an icon are for all that is chosen while their row is.
        if !self.chosen.has(item) {
            self.chosen.only(item);
        }
        match act {
            Act::Open(_) | Act::Row(LEAD, _) => self.lead(nth, cx),
            Act::Take(_) | Act::Row(TAKE, _) => self.take(None, cx),
            Act::Row(TAKE_AT, _) => {
                let only = held_master(cx).map(|(id, _)| id);
                if only.is_some() {
                    self.take(only, cx);
                }
            }
            Act::Row(SAME, _) => {
                let Some(same) = self.compare.answer(cx).map(|answer| answer.like(nth)) else { return };
                self.chosen.all(&same);
                self.keys.take();
            }
            Act::Menu(_) => self.menu = Some(item.clone()),
            _ => {}
        }
    }

    /// Goes where the change at `nth` is worked on.
    fn lead(&mut self, nth: usize, cx: &mut PlaceCx<'_>) {
        let lead = self.compare.answer(cx).and_then(|answer| self.compare.leads(answer, nth, cx));
        match lead {
            Some(Lead::Glyph { name, master }) => {
                let place = master.and_then(|id| Stand::at_master(&cx.view.doc.font, &id));
                cx.open_in_edit(Seen { place, ..Seen::letter(&name) });
            }
            Some(Lead::Pair([first, second])) => cx.go(super::super::DEF.id, json!({ "tool": "kern", "pair": [&*first, &*second] })),
            Some(Lead::Info) => cx.fire(CommandRef::with_params("font.info", json!({ "page": "names" }))),
            Some(Lead::Masters) => cx.go(weights::DEF.id, json!({})),
            Some(Lead::Features) => cx.go(features::DEF.id, json!({})),
            None => {}
        }
    }

    /// A key while the list has the keyboard. What it has no use for goes on, and takes the keyboard along.
    pub fn key(&mut self, press: Press, cx: &mut PlaceCx<'_>) -> bool {
        if !self.keys.here(cx.now()) || press.mods.command || press.mods.ctrl {
            return false;
        }
        let Some(items) = self.compare.answer(cx).map(|a| Rc::clone(&a.items)) else { return false };
        match press.key {
            Key::ArrowUp | Key::ArrowDown => {
                let by = if press.key == Key::ArrowUp { -1 } else { 1 };
                if let Some(item) = self.chosen.step(&items, by, press.mods.shift).filter(|_| !press.mods.shift) {
                    let nth = items.iter().position(|other| *other == item);
                    nth.into_iter().for_each(|nth| self.hold(nth, cx));
                }
            }
            // Held down it shows the other font alone; it does nothing by itself.
            Key::Space => {}
            // It comes only when the canvas was used last.
            Key::Delete | Key::Backspace => return false,
            Key::T | Key::Enter if press.repeat => {}
            Key::T => self.take(None, cx),
            Key::Enter => {
                if let Some(nth) = self.chosen.lead().and_then(|lead| items.iter().position(|item| item == lead)) {
                    self.lead(nth, cx);
                }
            }
            Key::Escape => self.keys.leave(),
            _ => {
                self.keys.leave();
                return false;
            }
        }
        true
    }

    /// `with` is `saved` or the id of a version, `path` another font's file: the panel opens on it.
    pub fn open(&mut self, at: &Value, cx: &mut PlaceCx<'_>) {
        self.compare.open(at, cx);
        cx.fire(command());
    }

    /// The engine's answer to what was taken over.
    pub fn answer(&mut self, out: &Result<Value, String>) {
        self.compare.landed(out);
    }

    pub fn work(&self) -> (&'static str, Value) {
        (WORK, self.compare.files())
    }

    pub fn take_work(&mut self, value: &Value) {
        self.compare.take_files(value);
    }

    /// Paints the other font's glyphs behind those of the texts that differ, while the texts show.
    pub fn behind(&self, ui: &Ui, painter: &Painter, canvas: &Canvas, cx: &PlaceCx<'_>) {
        if self.overlay && !canvas.shows_shape_alone() && is_recent(ui.ctx(), self.seen) {
            self.paint(painter, canvas, cx, (Look::of(ui).bad, false));
        }
    }

    /// Covers the canvas with the texts in the other font alone, while that is asked for or Space is held on the list.
    pub fn over(&mut self, ui: &Ui, canvas: &Canvas, cx: &PlaceCx<'_>) {
        let held = self.keys.here(cx.now()) && pan::space(ui.ctx());
        if (self.alone || held) && is_recent(ui.ctx(), self.seen) && self.compare.answer(cx).is_some() {
            let look = Look::of(ui);
            ui.painter().rect_filled(canvas.eye.paper, 0.0, look.paper);
            self.paint(ui.painter(), canvas, cx, (look.ink, true));
        }
        self.compare.made_later(ui);
    }

    /// Paints the other font's glyphs where those of the texts stand, all of them or the ones that differ, each line at its
    /// weight.
    fn paint(&self, painter: &Painter, canvas: &Canvas, cx: &PlaceCx<'_>, (colour, all): (Color32, bool)) {
        let Some(answer) = self.compare.answer(cx) else { return };
        let seen = canvas.laid.seen(&canvas.eye);
        let alone = canvas.is_alone().then(|| canvas.held_spot().and_then(|spot| canvas.laid.find(spot)));
        for (l, line) in canvas.laid.lines.iter().enumerate().skip(seen.start).take(seen.len()) {
            let Some(weight) = line.view.weight().and_then(|weight| answer.other().weight(weight, answer.masters())) else { continue };
            for (i, letter) in line.letters.iter().enumerate().filter(|(_, letter)| letter.missing.is_none()) {
                if alone.is_some_and(|held| held != Some((l, i))) {
                    continue;
                }
                let Some(there) = answer.there(&letter.name, all) else { continue };
                let stage = canvas.eye.stage(line, letter.x);
                let drawn = answer.other().letter(&weight, there);
                cx.ink.letter(painter, &drawn, stage.point(0.0, letter.y), stage.scale, colour);
            }
        }
    }
}

#[cfg(test)]
mod tests;
