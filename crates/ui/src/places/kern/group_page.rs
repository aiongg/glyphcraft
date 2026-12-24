//! The groups of the font: each a picture of its letters with the shared side on one line, and beside them the letters
//! one picks to put together.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align, Align2, Key, Layout, Rect, Stroke, Ui, pos2, vec2};
use glyphcraft_model::Font;
use serde_json::{Value, json};

use super::groups::{Groups, Join, from_shapes, with_forms};
use super::paper::message;
use super::reading::measured;
use super::{Kern, KernWords, Mode, fill, values};
use crate::places::kit::{self, Chip, press_on, say};
use crate::places::shared::line::Side;
use crate::places::shared::order::Kind;
use crate::places::shared::pan;
use crate::places::shared::store::View;
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{PlaceCx, Press};

/// A picture of a group, its letters, and how far the shared side stands from the edge.
const CARD: egui::Vec2 = vec2(136.0, 108.0);
const CARD_LETTERS: f32 = 60.0;
const EDGE: f32 = 34.0;
/// Most letters drawn over each other.
const OVER: usize = 14;
/// Most letters shown of a group and of those without one, and their size.
const SHOWN: usize = 300;
const LETTER: f32 = 26.0;
/// Most letters one picks at once.
const PICKED: usize = 500;
/// Most letters groups are made of from their shapes.
const MEASURED: usize = 2_000;
/// How far the shapes of two sides may differ, in parts of the em: what the dialog of the command offers.
const ALIKE: f64 = 0.02;

/// A group.
pub struct Card {
    pub name: String,
    pub letters: Vec<Arc<str>>,
    /// Those that are not made of another one of them.
    plain: Vec<Arc<str>>,
}

/// The groups of one side.
pub struct Cards {
    font: Arc<Font>,
    side: Side,
    pub cards: Vec<Card>,
    /// The letters without a group. Accented ones go with their letter and are left out.
    loose: Vec<Arc<str>>,
}

/// What the page holds.
pub struct GroupPage {
    /// The letter of a pair the groups are for: the first has its right side at the gap.
    pub side: Side,
    /// A letter of the group one looks at.
    card: Option<Arc<str>>,
    picked: Vec<Arc<str>>,
    kept: Option<Rc<Cards>>,
    /// The groups the engine found in the shapes, to be made in the next pass.
    pub shapes: Option<Value>,
    /// Bring the group one looks at into view.
    reveal: bool,
}

impl Default for GroupPage {
    fn default() -> Self {
        GroupPage { side: Side::Left, card: None, picked: Vec::new(), kept: None, shapes: None, reveal: false }
    }
}

/// What a button of the pane does with the picked letters.
enum Act {
    /// A group of their own.
    New,
    /// Into the group of this letter.
    Into(Arc<str>),
    Out,
}

fn read(view: &View, side: Side) -> Cards {
    let doc = &view.doc;
    let facing = values::group_side(side);
    let mut cards: Vec<Card> = Vec::new();
    let mut loose = Vec::new();
    let mut at: HashMap<&str, usize> = HashMap::new();
    for entry in &doc.order.entries {
        let Some(glyph) = doc.font.glyph(&entry.name) else { continue };
        let Some(group) = facing.of(&glyph.kern_groups) else {
            if entry.base == entry.name && !matches!(entry.kind, Kind::Mark | Kind::Other) {
                loose.push(Arc::clone(&entry.name));
            }
            continue;
        };
        let place = match at.get(group) {
            Some(place) => *place,
            None => {
                at.insert(group, cards.len());
                cards.push(Card { name: group.to_string(), letters: Vec::new(), plain: Vec::new() });
                cards.len() - 1
            }
        };
        if let Some(card) = cards.get_mut(place) {
            card.letters.push(Arc::clone(&entry.name));
        }
    }
    for card in &mut cards {
        let made = |n: &Arc<str>| doc.order.entry(n).is_some_and(|e| e.base != e.name && card.letters.contains(&e.base));
        card.plain = card.letters.iter().filter(|n| !made(n)).take(OVER).cloned().collect();
    }
    Cards { font: Arc::clone(&doc.font), side, cards, loose }
}

impl GroupPage {
    pub fn cards(&mut self, view: &View) -> Rc<Cards> {
        if let Some(kept) = &self.kept
            && kept.side == self.side
            && Arc::ptr_eq(&kept.font, &view.doc.font)
        {
            return Rc::clone(kept);
        }
        let cards = Rc::new(read(view, self.side));
        self.kept = Some(Rc::clone(&cards));
        cards
    }

    /// The place of the group one looks at.
    fn held(&self, cards: &Cards) -> Option<usize> {
        let letter = self.card.as_ref()?;
        cards.cards.iter().position(|c| c.letters.contains(letter))
    }

    /// Shows the groups of `side`.
    pub fn show(&mut self, side: Side) {
        if self.side != side {
            self.side = side;
            self.card = None;
            self.picked.clear();
        }
    }

    fn toggle(&mut self, letter: &Arc<str>) {
        match self.picked.iter().position(|p| p == letter) {
            Some(at) => {
                self.picked.remove(at);
            }
            None if self.picked.len() < PICKED => self.picked.push(Arc::clone(letter)),
            None => {}
        }
    }
}

impl Kern {
    /// Goes to the group of `letter` on one side of the pair; a letter without one is picked.
    pub(super) fn open_group(&mut self, side: Side, letter: &Arc<str>, cx: &mut PlaceCx<'_>) {
        self.finish(cx);
        self.mode = Mode::Groups;
        self.sheet = false;
        self.typing = None;
        self.groups.show(side);
        let glyph = cx.view.doc.font.glyph(letter);
        if glyph.is_some_and(|g| values::group_side(side).of(&g.kern_groups).is_some()) {
            self.groups.card = Some(Arc::clone(letter));
            self.groups.reveal = true;
        } else {
            self.groups.picked = vec![Arc::clone(letter)];
        }
    }

    /// Asks the engine which sides look alike. It looks at them from the baseline to the height of lowercase letters.
    fn propose(&mut self, cx: &mut PlaceCx<'_>) {
        let doc = Rc::clone(&cx.view.doc);
        let free = |name: &str| doc.font.glyph(name).is_some_and(|g| g.kern_groups.left.is_none() || g.kern_groups.right.is_none());
        let entries = doc.order.entries.iter().filter(|e| e.base == e.name);
        let entries =
            entries.filter(|e| matches!(e.kind, Kind::Upper | Kind::Lower | Kind::Letter | Kind::Figure) && free(&e.name) && measured(&doc, &e.name));
        let glyphs: Vec<&str> = entries.map(|e| &*e.name).take(MEASURED).collect();
        if glyphs.is_empty() {
            // Accented letters can still join the group of theirs.
            self.groups.shapes = Some(Value::Null);
        } else {
            let params = json!({ "maxDifference": cx.view.em() * ALIKE, "glyphs": glyphs, "apply": false });
            cx.ask("shapes", "kerning.buildGroups", params);
        }
    }

    /// Makes the groups the engine found, and says how many.
    pub(super) fn make_shapes(&mut self, proposal: &Value, cx: &mut PlaceCx<'_>, words: &KernWords) {
        let shaped = from_shapes(&cx.view, proposal);
        match shaped.groups.command(words.groups.as_str()) {
            Some(command) => {
                cx.edit(command);
                let text = fill(words.shaped.as_str(), "count", &shaped.made.to_string());
                cx.say(fill(&text, "letters", &shaped.letters.to_string()));
            }
            None => cx.say(words.shaped_none.as_str()),
        }
    }

    /// The groups as pictures.
    pub(super) fn group_page(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &KernWords) {
        let look = Look::of(ui);
        let cards = self.groups.cards(&cx.view);
        let paper = ui.max_rect();
        if cards.cards.is_empty() {
            let below = message(ui, words.no_groups.as_str(), words.no_groups_text.as_str());
            let button = Rect::from_center_size(below + vec2(0.0, 36.0), vec2(240.0, 30.0));
            let pressed = kit::part(ui, button, "kern shapes", Layout::top_down(Align::Center), |ui| {
                kit::button(ui, words.from_shapes.as_str(), true, true).clicked()
            });
            if pressed {
                self.propose(cx);
            }
            return;
        }
        let held = self.groups.held(&cards);
        let target = held.filter(|_| std::mem::take(&mut self.groups.reveal));
        let facing = self.groups.side;
        let columns = (((paper.width() - 2.0 * gap::L) / CARD.x).floor() as usize).max(1);
        let side = (paper.width() - columns as f32 * CARD.x) / 2.0;
        let scale = CARD_LETTERS / cx.view.em() as f32;
        let mut pressed: Option<Arc<str>> = None;
        kit::part(ui, paper, "kern groups", Layout::top_down(Align::Min), |ui| {
            egui::ScrollArea::vertical().id_salt("kern groups").auto_shrink([false, false]).show_viewport(ui, |ui, shown| {
                pan::pages(ui, cx);
                let origin = ui.max_rect().min + vec2(0.0, gap::M);
                ui.set_height(cards.cards.len().div_ceil(columns) as f32 * CARD.y + 2.0 * gap::M);
                if let Some(i) = target {
                    let y = (i / columns) as f32 * CARD.y;
                    if y < shown.top() || y + CARD.y > shown.bottom() {
                        let rect = Rect::from_min_size(origin + vec2(0.0, y), vec2(1.0, CARD.y));
                        ui.scroll_to_rect_animation(rect, Some(Align::Center), egui::style::ScrollAnimation::none());
                    }
                }
                let first = ((shown.top() - gap::M) / CARD.y).floor().max(0.0) as usize * columns;
                let count = ((shown.height() / CARD.y).ceil().max(0.0) as usize + 2) * columns;
                for (i, card) in cards.cards.iter().enumerate().skip(first).take(count) {
                    let at = vec2(side + (i % columns) as f32 * CARD.x, (i / columns) as f32 * CARD.y);
                    let rect = Rect::from_min_size(origin + at, CARD).shrink(3.0);
                    let on = held == Some(i);
                    let name = fill(words.group.as_str(), "name", &card.name);
                    let response = press_on(ui, rect, ui.scope_id().with(("group", i)), &name, true, on);
                    if on || response.hovered() {
                        ui.painter().rect_filled(rect, look.radius, if on { look.soft } else { look.hover });
                    }
                    let edge = if facing == Side::Left { rect.right() - EDGE } else { rect.left() + EDGE };
                    let inside = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                    let foot = rect.bottom() - 18.0;
                    for (n, letter) in card.plain.iter().enumerate().rev() {
                        let drawn = cx.view.get(letter);
                        let x = if facing == Side::Left { edge - drawn.width as f32 * scale } else { edge };
                        let colour = if n == 0 { look.ink } else { look.side_rest };
                        cx.ink.letter(&inside, &drawn, pos2(x, rect.top() + 58.0), scale, colour);
                    }
                    inside.vline(edge, rect.top() + gap::S..=foot - gap::S, Stroke::new(1.0, look.hold));
                    let line = pos2(rect.left() + gap::S, rect.bottom() - 11.0);
                    let count = card.letters.len().to_string();
                    let end = say(ui, pos2(rect.right() - gap::S, line.y), Align2::RIGHT_CENTER, &count, font(size::CAPTION), look.quiet);
                    let colour = if on { look.hold } else { look.text };
                    let galley = kit::text::lay_in(ui.painter(), &card.name, font(size::SMALL), colour, (end.left() - line.x - gap::XS).max(8.0));
                    ui.painter().galley(Align2::LEFT_CENTER.anchor_size(line, galley.size()).min, galley, colour);
                    if response.clicked() {
                        pressed = card.letters.first().cloned();
                    }
                }
            });
        });
        if pressed.is_some() {
            self.groups.card = pressed;
        }
    }

    /// The picked letters with what one can do with them, the letters of the group one looks at, and those without one.
    pub(super) fn group_pane(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<KernWords>();
        let cards = self.groups.cards(&cx.view);
        let doc = Rc::clone(&cx.view.doc);
        self.groups.picked.retain(|n| doc.font.glyph(n).is_some());
        let facing = values::group_side(self.groups.side);
        let picked = self.groups.picked.clone();
        let card = self.groups.held(&cards).and_then(|i| cards.cards.get(i));
        let mut act: Option<Act> = None;
        let mut toggled: Vec<Arc<str>> = Vec::new();
        let mut rename: Option<String> = None;
        let mut shapes = false;
        cx.section(ui, "picked", words.picked.as_str(), (!picked.is_empty()).then_some(picked.len()), false, |ui, cx| {
            let rect = ui.allocate_space(vec2(ui.available_width(), 30.0)).1;
            let typed = kit::typed(ui, rect, cx.slot.with("kern pick"), words.pick.as_str(), "", words.pick.as_str(), false);
            if let Some(text) = typed.entered {
                toggled.extend(cx.view.doc.letters(&text).into_iter().filter(|n| !picked.contains(n)));
            }
            ui.add_space(gap::S);
            if picked.is_empty() {
                quiet(ui, words.pick_text.as_str());
                return;
            }
            if let Some(letter) = letters(ui, cx, "kern picked", &picked, &picked) {
                toggled.push(letter);
            }
            ui.add_space(gap::S);
            let text = if picked.len() == 1 {
                words.new_one.as_str().to_string()
            } else {
                fill(words.new_group.as_str(), "count", &picked.len().to_string())
            };
            if kit::button(ui, &text, true, true).clicked() {
                act = Some(Act::New);
            }
            if let Some(card) = card
                && let Some(to) = card.letters.iter().find(|n| !picked.contains(n))
                && picked.iter().any(|n| !card.letters.contains(n))
            {
                ui.add_space(gap::XS);
                if kit::button(ui, &fill(words.put_into.as_str(), "name", &card.name), true, true).clicked() {
                    act = Some(Act::Into(Arc::clone(to)));
                }
            }
            if picked.iter().any(|n| doc.font.glyph(n).is_some_and(|g| facing.of(&g.kern_groups).is_some())) {
                ui.add_space(gap::XS);
                if kit::button(ui, words.take_out.as_str(), true, true).clicked() {
                    act = Some(Act::Out);
                }
            }
        });
        if let Some(card) = card {
            let title = fill(words.group.as_str(), "name", &card.name);
            cx.section(ui, "group", &title, Some(card.letters.len()), false, |ui, cx| {
                let rect = ui.allocate_space(vec2(ui.available_width(), 30.0)).1;
                let id = cx.slot.with(("kern group name", &card.name));
                rename = kit::typed(ui, rect, id, words.name.as_str(), &card.name, "", false).entered;
                ui.add_space(gap::S);
                toggled.extend(letters(ui, cx, "kern group", &card.letters, &picked));
            });
        }
        cx.section(ui, "loose", words.loose.as_str(), Some(cards.loose.len()), false, |ui, cx| {
            toggled.extend(letters(ui, cx, "kern loose", &cards.loose, &picked));
            if !cards.loose.is_empty() && !cards.cards.is_empty() {
                ui.add_space(gap::S);
                shapes = kit::button(ui, words.from_shapes.as_str(), true, true).clicked();
            }
        });
        for letter in &toggled {
            self.groups.toggle(letter);
        }
        if shapes {
            self.propose(cx);
        }
        if let (Some(to), Some(card)) = (rename.map(|t| t.trim().to_string()).filter(|t| !t.is_empty()), card) {
            let side = if self.groups.side == Side::Left { "left" } else { "right" };
            cx.run("kerning.renameGroup", json!({ "side": side, "from": card.name, "to": to, "scope": "font" }));
        }
        if let Some(act) = act {
            self.regroup(&act, &picked, card, cx, &words);
        }
    }

    /// Does `act` with the picked letters and their accented forms, as one step.
    fn regroup(&mut self, act: &Act, picked: &[Arc<str>], card: Option<&Card>, cx: &mut PlaceCx<'_>, words: &KernWords) {
        let side = values::group_side(self.groups.side);
        let names = with_forms(&cx.view, side, picked);
        let mut groups = Groups::read(&cx.view.doc.font, &values::own_masters(&cx.view));
        let next = match act {
            Act::New => {
                groups.join(side, &[Join { letters: names.clone(), to: None }], None);
                names.first().cloned()
            }
            Act::Into(to) => {
                groups.join(side, &[Join { letters: names, to: Some(Arc::clone(to)) }], None);
                Some(Arc::clone(to))
            }
            Act::Out => {
                groups.leave(side, &names);
                card.and_then(|c| c.letters.iter().find(|n| !names.contains(n)).cloned())
            }
        };
        if let Some(command) = groups.command(words.groups.as_str()) {
            cx.edit(command);
        }
        self.groups.card = next;
        self.groups.reveal = true;
        self.groups.picked.clear();
    }

    /// The keys of this page. Returns whether it has a use for the press.
    pub(super) fn group_key(&mut self, press: Press, cx: &mut PlaceCx<'_>) -> bool {
        match press.key {
            Key::ArrowLeft | Key::ArrowUp | Key::ArrowRight | Key::ArrowDown => {
                let cards = self.groups.cards(&cx.view);
                let last = cards.cards.len().saturating_sub(1);
                let on = matches!(press.key, Key::ArrowRight | Key::ArrowDown);
                let to = match self.groups.held(&cards) {
                    Some(at) if on => at.saturating_add(1).min(last),
                    Some(at) => at.saturating_sub(1),
                    None => 0,
                };
                if let Some(letter) = cards.cards.get(to).and_then(|c| c.letters.first()) {
                    self.groups.card = Some(Arc::clone(letter));
                    self.groups.reveal = true;
                }
            }
            Key::Q => self.groups.show(Side::Left),
            Key::E => self.groups.show(Side::Right),
            Key::Escape if !self.groups.picked.is_empty() => self.groups.picked.clear(),
            Key::Enter => self.mode = Mode::Pairs,
            Key::T | Key::Slash if !press.repeat => self.ask_find = true,
            _ => return false,
        }
        true
    }
}

/// Letters one picks or puts back by a press; returns the one that was pressed.
fn letters(ui: &mut Ui, cx: &PlaceCx<'_>, name: &str, list: &[Arc<str>], picked: &[Arc<str>]) -> Option<Arc<str>> {
    let look = Look::of(ui);
    let chips: Vec<Chip> = list.iter().take(SHOWN).map(|n| Chip { name: Arc::clone(n), held: picked.contains(n), ..Chip::default() }).collect();
    let more = list.len().saturating_sub(SHOWN);
    kit::chips(ui, name, &cx.view, cx.ink, &chips, LETTER, |ui| {
        if more > 0 {
            let text = format!("+{more}");
            let rect = ui.allocate_space(vec2(44.0, LETTER + 2.0)).1;
            say(ui, pos2(rect.left() + gap::XS, rect.center().y), Align2::LEFT_CENTER, &text, bold(size::CAPTION), look.quiet);
        }
    })
}

/// Quiet words over as many lines as they take.
fn quiet(ui: &mut Ui, text: &str) {
    let look = Look::of(ui);
    let galley = ui.painter().layout(text.to_string(), font(size::SMALL), look.quiet, ui.available_width());
    let rect = ui.allocate_space(vec2(ui.available_width(), galley.size().y)).1;
    ui.painter().galley(rect.min, galley, look.quiet);
}
