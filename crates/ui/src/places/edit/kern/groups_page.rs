//! Every group of the font in the panel Properties: the letters it is, and the groups it is kerned with.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align, Layout, Rect, Ui, pos2, vec2};
use glyphcraft_model::Font;
use glyphcraft_spacing::kerning::{Direction, GroupSide, Position, Side as Stored, facing};
use serde_json::{Value, json};

use super::super::Canvas;
use super::groups::{Groups, from_shapes};
use super::pane::wrapped;
use super::reading::measured;
use super::values;
use super::{Kern, KernToolWords, call, fill, signed};
use crate::places::kit::{self, Chip, Icon};
use crate::places::shared::line::Side;
use crate::places::shared::order::Kind;
use crate::places::shared::store::View;
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{PlaceCx, inset};

/// Most groups shown at once, letters of a group, and partners named.
const CARDS: usize = 60;
const LETTERS: usize = 40;
const PARTNERS: usize = 12;
/// Most letters groups are made of from their shapes.
const MEASURED: usize = 2_000;
/// How far the shapes of two sides may differ, in parts of the em: what the dialog of the command offers.
const ALIKE: f64 = 0.02;

/// A group or a letter on the other side of a pair, and the value.
#[derive(Clone)]
struct Partner {
    group: bool,
    name: String,
    value: f64,
}

/// What each group of one side is kerned with, in one drawing.
struct Kerned {
    of: (Arc<Font>, bool, String),
    with: HashMap<String, Vec<Partner>>,
}

/// A group, and its letters in the order of the font.
struct Card {
    name: String,
    letters: Vec<Arc<str>>,
}

/// The groups of one side.
struct Cards {
    font: Arc<Font>,
    side: Side,
    cards: Vec<Card>,
}

/// The state of the page.
pub struct Page {
    pub open: bool,
    /// The letter of a pair the groups are for: the first has its right side at the gap.
    side: Side,
    cards: Option<Rc<Cards>>,
    find: String,
    kerned: Option<Rc<Kerned>>,
}

impl Default for Page {
    fn default() -> Self {
        Page { open: false, side: Side::Left, cards: None, find: String::new(), kerned: None }
    }
}

impl Page {
    fn cards(&mut self, view: &View) -> Rc<Cards> {
        if let Some(kept) = &self.cards
            && kept.side == self.side
            && Arc::ptr_eq(&kept.font, &view.doc.font)
        {
            return Rc::clone(kept);
        }
        let cards = Rc::new(read(view, self.side));
        self.cards = Some(Rc::clone(&cards));
        cards
    }
}

fn read(view: &View, side: Side) -> Cards {
    let doc = &view.doc;
    let facing = values::group_side(side);
    let mut cards: Vec<Card> = Vec::new();
    let mut at: HashMap<&str, usize> = HashMap::new();
    for entry in &doc.order.entries {
        let Some(group) = doc.font.glyph(&entry.name).and_then(|glyph| facing.of(&glyph.kern_groups)) else { continue };
        let place = *at.entry(group).or_insert_with(|| {
            cards.push(Card { name: group.to_string(), letters: Vec::new() });
            cards.len() - 1
        });
        if let Some(card) = cards.get_mut(place) {
            card.letters.push(Arc::clone(&entry.name));
        }
    }
    Cards { font: Arc::clone(&doc.font), side, cards }
}

fn kerned(font: &Font, side: GroupSide, master: &str) -> HashMap<String, Vec<Partner>> {
    let mut out: HashMap<String, Vec<Partner>> = HashMap::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        let first = facing(direction, Position::First) == side;
        for m in direction.table(&font.kerning).0.iter().filter(|m| m.master == master) {
            for row in &m.firsts {
                for (second, value) in &row.seconds {
                    let (own, other) = if first { (&row.first, second) } else { (second, &row.first) };
                    let (own, other) = (Stored::from_stored(own), Stored::from_stored(other));
                    if own.is_group() {
                        let partner = Partner { group: other.is_group(), name: other.name().to_string(), value: *value };
                        out.entry(own.name().to_string()).or_default().push(partner);
                    }
                }
            }
        }
    }
    out
}

/// A letter of the other side of `partner`.
fn letter_of(view: &View, side: GroupSide, partner: &Partner) -> Option<Arc<str>> {
    if !partner.group {
        return view.doc.font.glyph(&partner.name).map(|_| Arc::from(partner.name.as_str()));
    }
    let across = if side == GroupSide::Right { GroupSide::Left } else { GroupSide::Right };
    let index = view.doc.kerning.as_ref()?;
    index.members(across, &partner.name).next().map(Arc::from)
}

impl Kern {
    pub(super) fn all_groups(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<KernToolWords>();
        let look = Look::of(ui);
        let cards = self.page.cards(&cx.view);
        let side = self.page.side;
        let facing_side = values::group_side(side);
        let font_now = Arc::clone(&cx.view.doc.font);
        let master = cx.view.weight().and_then(|w| w.nearest()).unwrap_or_default().to_string();
        let left = side == Side::Left;
        if !self.page.kerned.as_ref().is_some_and(|k| Arc::ptr_eq(&k.of.0, &font_now) && k.of.1 == left && k.of.2 == master) {
            let with = kerned(&font_now, facing_side, &master);
            self.page.kerned = Some(Rc::new(Kerned { of: (font_now, left, master), with }));
        }
        let Some(kerned) = self.page.kerned.clone() else { return };
        let mut offer = None;
        let mut rename = None;
        let mut leave: Option<Vec<Arc<str>>> = None;
        let mut shapes = false;
        inset(ui, gap::M, |ui| {
            ui.add_space(gap::M);
            let head = ui.allocate_space(vec2(ui.available_width(), size::control())).1;
            let close = Rect::from_min_max(pos2(head.right() - size::icon_button(), head.top()), head.max);
            kit::lay_line(ui, head.left_center(), words.all_groups.as_str(), bold(size::TEXT), look.text, close.left() - head.left());
            kit::part(ui, close, "back", Layout::left_to_right(Align::Center), |ui| {
                if kit::icon_button(ui, Icon::Close, words.back_to_pair.as_str(), "G", None, true).clicked() {
                    self.page.open = false;
                }
            });
            ui.add_space(gap::S);
            let choices = [
                (Side::Left, words.right_short.as_str(), words.right_sides.as_str()),
                (Side::Right, words.left_short.as_str(), words.left_sides.as_str()),
            ];
            if let Some(side) = kit::segments(ui, side, &choices) {
                self.page.side = side;
            }
            ui.add_space(gap::S);
            let rect = ui.allocate_space(vec2(ui.available_width(), 30.0)).1;
            kit::find(ui, rect, cx.slot.with("kern find group"), words.find_group.as_str(), &mut self.page.find, false);
            let find = self.page.find.trim();
            let sought = cx.view.doc.letters(find);
            let matches: Vec<_> =
                cards.cards.iter().filter(|c| find.is_empty() || c.name.contains(find) || sought.iter().any(|n| c.letters.contains(n))).collect();
            if cards.cards.is_empty() {
                ui.add_space(gap::M);
                wrapped(ui, words.no_groups.as_str(), font(size::SMALL), look.quiet);
            }
            for card in matches.iter().take(CARDS) {
                ui.add_space(gap::L);
                ui.push_id(("card", &card.name), |ui| {
                    let row = ui.allocate_space(vec2(ui.available_width(), 30.0)).1;
                    let close = Rect::from_min_max(pos2(row.right() - size::icon_button(), row.top()), row.max);
                    let count = card.letters.len().to_string();
                    let count_wide = kit::mark_width(ui, &count);
                    let field = Rect::from_min_max(row.min, pos2((close.left() - count_wide - 2.0 * gap::S).max(row.left() + 24.0), row.bottom()));
                    let id = cx.slot.with(("kern group name", &card.name));
                    if let Some(to) = kit::typed(ui, field, id, words.name.as_str(), &card.name, "", false).entered {
                        rename = Some((card.name.clone(), to));
                    }
                    kit::mark(ui, pos2(field.right() + gap::S, row.center().y), Icon::Chain, &count, look.quiet);
                    kit::part(ui, close, "dissolve", Layout::left_to_right(Align::Center), |ui| {
                        let name = fill(words.dissolve.as_str(), "group", &card.name);
                        if kit::icon_button(ui, Icon::Close, &name, "", None, true).clicked() {
                            leave = Some(card.letters.clone());
                        }
                    });
                    ui.add_space(gap::XS);
                    let out = |n: &Arc<str>| {
                        if card.letters.len() > 1 { fill(words.take_out.as_str(), "letters", &call(&cx.view, n)) } else { String::new() }
                    };
                    let chip = |n: &Arc<str>| Chip { name: Arc::clone(n), out: out(n), ..Chip::default() };
                    let chips: Vec<Chip> = card.letters.iter().take(LETTERS).map(chip).collect();
                    let more = card.letters.len().saturating_sub(LETTERS);
                    let mut pressed = None;
                    match kit::chips_out(ui, "letters", &cx.view, cx.ink, &chips, 24.0, |_| {}) {
                        Some((name, true)) => leave = Some(vec![name]),
                        Some((name, false)) => pressed = Some(name),
                        None => {}
                    }
                    if more > 0 {
                        wrapped(ui, &format!("… {more}"), font(size::CAPTION), look.quiet);
                    }
                    let with = kerned.with.get(&card.name).map(Vec::as_slice).unwrap_or_default();
                    kit::sign(ui, Icon::Kerning, &with.len().to_string(), words.kerned_with.as_str(), look.quiet);
                    let mut partner = None;
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(gap::XS, gap::XS);
                        for one in with.iter().take(PARTNERS) {
                            let mark = if one.group { "@" } else { "" };
                            let text = format!("{mark}{} {}", one.name, signed(one.value));
                            if kit::button(ui, &text, false, true).clicked() {
                                partner = Some(one.clone());
                            }
                        }
                    });
                    if with.len() > PARTNERS {
                        wrapped(ui, &format!("… {}", with.len() - PARTNERS), font(size::CAPTION), look.quiet);
                    }
                    let other = partner.as_ref().or(with.first()).and_then(|p| letter_of(&cx.view, facing_side, p));
                    let first = pressed.clone().or_else(|| partner.as_ref().and_then(|_| card.letters.first().cloned()));
                    if let (Some(own), Some(other)) = (first, other) {
                        offer = Some(if side == Side::Left { (own, other) } else { (other, own) });
                    }
                });
            }
            if matches.len() > CARDS {
                ui.add_space(gap::S);
                wrapped(ui, &format!("… {}", matches.len() - CARDS), font(size::SMALL), look.quiet);
            }
            ui.add_space(gap::L);
            shapes = kit::button(ui, words.from_shapes.as_str(), true, true).clicked();
            ui.add_space(gap::M);
        });
        if let Some(pair) = offer {
            self.page.open = false;
            self.go_to(&pair, canvas, cx);
        }
        if let Some((from, to)) = rename
            && !to.trim().is_empty()
        {
            let side = if left { "left" } else { "right" };
            cx.run("kerning.renameGroup", json!({ "side": side, "from": from, "to": to.trim(), "scope": "font" }));
        }
        if let Some(letters) = leave {
            let mut groups = Groups::read(&cx.view.doc.font, &values::own_masters(&cx.view));
            groups.leave(facing_side, &letters);
            if let Some(command) = groups.command(words.groups.as_str()) {
                cx.edit(command);
            }
        }
        if shapes {
            self.propose(cx, &words);
        }
    }

    /// Asks the engine which sides look alike.
    fn propose(&mut self, cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        let doc = Rc::clone(&cx.view.doc);
        let free = |name: &str| doc.font.glyph(name).is_some_and(|g| g.kern_groups.left.is_none() || g.kern_groups.right.is_none());
        let entries = doc.order.entries.iter().filter(|e| e.base == e.name);
        let entries =
            entries.filter(|e| matches!(e.kind, Kind::Upper | Kind::Lower | Kind::Letter | Kind::Figure) && free(&e.name) && measured(&doc, &e.name));
        let glyphs: Vec<&str> = entries.map(|e| &*e.name).take(MEASURED).collect();
        if glyphs.is_empty() {
            // Accented letters can still join the group of theirs.
            self.make_shapes(&Value::Null, cx, words);
        } else {
            let params = json!({ "maxDifference": cx.view.em() * ALIKE, "glyphs": glyphs, "apply": false });
            cx.ask("shapes", "kerning.buildGroups", params);
        }
    }

    fn make_shapes(&mut self, proposal: &Value, cx: &mut PlaceCx<'_>, words: &KernToolWords) {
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

    /// Says and does what the replies of [`Kern::answer`] left for a pass.
    pub(super) fn answered(&mut self, cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        if let Some(proposal) = self.shapes.take() {
            self.make_shapes(&proposal, cx, words);
        }
        if let Some(count) = self.valued.take() {
            let text = if count == 0 { words.valued_none.as_str().to_string() } else { fill(words.valued.as_str(), "count", &count.to_string()) };
            cx.say(text);
        }
    }
}
