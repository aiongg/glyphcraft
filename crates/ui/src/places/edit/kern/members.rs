//! Changing a group: letters come in, go out, or two groups become one, with how many letters and values that
//! changes shown before it happens. The change is tried on a copy of the font, and the values before and after are compared.

use std::collections::BTreeSet;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use egui::{Ui, vec2};
use glyphcraft_engine::Session;
use glyphcraft_model::Font;
use glyphcraft_spacing::kerning::{Direction, GroupSide, KernIndex, Position, Side as Stored, facing};
use serde_json::{Value, json};

use super::pane::wrapped;
use super::{Kern, KernToolWords, Target, call, fill, show, signed};
use crate::places::PlaceCx;
use crate::places::kern::groups::{Groups, Join, with_forms};
use crate::places::kern::reading::free_forms;
use crate::places::kern::values::{self, Pair};
use crate::places::kit::{self, Chip, Icon};
use crate::places::shared::line::Side;
use crate::places::shared::order::Kind;
use crate::places::shared::store::View;
use crate::places::tokens::{Look, font, gap, size};

/// Most letters one picks at once, and most letters without a group offered to pick.
const PICKED: usize = 200;
const OFFERED: usize = 60;
/// Most values compared to say what changes.
const COMPARED: usize = 200_000;
/// Most changes named one by one.
const NAMED: usize = 3;

/// A change of a group under way.
pub struct Editing {
    pub side: Side,
    add: Vec<Arc<str>>,
    out: Vec<Arc<str>>,
    /// Letters from another group bring their whole group.
    whole: bool,
    plan: Option<Plan>,
    /// The joined forms of the letters of the group that are in none, for the font they were looked up in.
    forms: Option<(Arc<Font>, Vec<Arc<str>>)>,
    /// The field for letters asks for the keyboard, until it has it.
    take: bool,
}

impl Editing {
    pub fn new(side: Side) -> Editing {
        Editing { side, add: Vec::new(), out: Vec::new(), whole: false, plan: None, forms: None, take: true }
    }

    /// Picks letters to come into the group of `letter`; those that are in it already stay as they are.
    fn add_letters(&mut self, view: &View, letter: &Arc<str>, names: Vec<Arc<str>>) {
        let facing = values::group_side(self.side);
        let group = group_in(view, facing, letter);
        for name in names {
            let same = group.is_some() && group_in(view, facing, &name) == group;
            if name != *letter && !same && !self.add.contains(&name) && self.add.len() < PICKED {
                self.add.push(name);
                self.out.clear();
            }
        }
    }

    /// Whether the letter `name` is picked to go out of the group.
    pub fn leaves(&self, name: &str) -> bool {
        self.out.iter().any(|n| **n == *name)
    }
}

/// What a [`Plan`] was worked out for: the font, a number, two lists of letters and a switch.
type PlanOf = (Arc<Font>, usize, Vec<Arc<str>>, Vec<Arc<str>>, bool);

/// What the picked letters do, worked out once for them and the font.
struct Plan {
    of: PlanOf,
    command: Option<CommandRef>,
    /// How many letters the group has before and after.
    size: (usize, usize),
    changes: usize,
    named: Vec<String>,
}

/// The steps that make the group `from` part of the group `into`: pairs of `from` go to `into` where it has none with the
/// same other side, and the letters of `from` join it.
pub fn merge(font: &Font, side: GroupSide, from: &str, into: &str, masters: &[String]) -> Vec<Value> {
    let command = if side == GroupSide::Right { "kerning.setRightGroup" } else { "kerning.setLeftGroup" };
    let mut gone = Vec::new();
    let mut new = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        let first = facing(direction, Position::First) == side;
        for m in direction.table(&font.kerning).0.iter().filter(|m| masters.contains(&m.master)) {
            let mut old: Vec<(String, f64)> = Vec::new();
            let mut there: BTreeSet<String> = BTreeSet::new();
            for row in &m.firsts {
                for (second, value) in &row.seconds {
                    let (own, other) = if first { (&row.first, second) } else { (second, &row.first) };
                    let (own, other) = (Stored::from_stored(own), Stored::from_stored(other));
                    if own.is_group() && own.name() == from {
                        old.push((other.command(), *value));
                    } else if own.is_group() && own.name() == into {
                        there.insert(other.command());
                    }
                }
            }
            let pair = |own: String, other: &str| if first { (own, other.to_string()) } else { (other.to_string(), own) };
            let spelled: Vec<Value> = old
                .iter()
                .map(|(other, _)| {
                    let (left, right) = pair(format!("@{from}"), other);
                    json!({ "left": left, "right": right })
                })
                .collect();
            let kept: Vec<Value> = old
                .iter()
                .filter(|(other, _)| !there.contains(other))
                .map(|(other, value)| {
                    let (left, right) = pair(format!("@{into}"), other);
                    json!({ "left": left, "right": right, "value": value })
                })
                .collect();
            if !spelled.is_empty() {
                gone.push(
                    json!({ "command": "kerning.deletePairs", "params": { "pairs": spelled, "master": m.master, "direction": direction.name() } }),
                );
            }
            if !kept.is_empty() {
                new.push(json!({ "command": "kerning.setPairs", "params": { "pairs": kept, "master": m.master, "direction": direction.name() } }));
            }
        }
    }
    let letters: Vec<&str> = font.glyphs.iter().filter(|g| side.of(&g.kern_groups) == Some(from)).map(|g| g.name.as_str()).collect();
    let mut steps = gone;
    steps.push(json!({ "command": command, "params": { "glyphs": letters, "group": into } }));
    steps.extend(new);
    steps
}

/// The kerning of `left` and `right` in one drawing.
fn applied(view: &View, index: &KernIndex, master: &str, left: &str, right: &str) -> f64 {
    let Some(reads) = view.doc.order.reads(left, right) else { return 0.0 };
    index.lookup(reads.direction, master, reads.first, reads.second).ok().flatten().map_or(0.0, |a| a.value)
}

/// How many pairs with one of `letters` at `side` of the gap get another value from `command` in the drawing of `view`,
/// and the first of them in words.
fn effect(view: &View, side: Side, letters: &[Arc<str>], command: &CommandRef) -> (usize, Vec<String>) {
    let font = &view.doc.font;
    let Some(master) = view.weight().and_then(|w| w.nearest()) else { return (0, Vec::new()) };
    let mut copy = Session::new();
    if copy.add_document(Font::clone(font), None).is_err() || copy.execute(&command.id, &command.params).is_err() {
        return (0, Vec::new());
    }
    let Ok(changed) = copy.font() else { return (0, Vec::new()) };
    let (before, after) = (KernIndex::new(font), KernIndex::new(changed));
    let mut others: BTreeSet<String> = BTreeSet::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        for m in direction.table(&font.kerning).0.iter().filter(|m| m.master == master) {
            for row in &m.firsts {
                for stored in std::iter::once(&row.first).chain(row.seconds.iter().map(|(s, _)| s)) {
                    let stored = Stored::from_stored(stored);
                    if stored.is_group() {
                        for side in [GroupSide::Left, GroupSide::Right] {
                            others.extend(before.members(side, stored.name()).map(str::to_string));
                        }
                    } else {
                        others.insert(stored.name().to_string());
                    }
                }
            }
        }
    }
    let (mut count, mut named) = (0, Vec::new());
    for (letter, other) in letters.iter().flat_map(|l| others.iter().map(move |o| (l, o))).take(COMPARED) {
        let (letter, other): (&str, &str) = (letter, other);
        let (left, right) = if side == Side::Left { (letter, other) } else { (other, letter) };
        let (was, is) = (applied(view, &before, master, left, right), applied(view, &after, master, left, right));
        if (was - is).abs() > 0.01 {
            count += 1;
            if named.len() < NAMED {
                let pair: Pair = (left.into(), right.into());
                named.push(format!("{} {} → {}", show(view, &pair), signed(was), signed(is)));
            }
        }
    }
    (count, named)
}

fn group_in(view: &View, side: GroupSide, name: &str) -> Option<String> {
    view.doc.font.glyph(name).and_then(|g| side.of(&g.kern_groups).map(str::to_string))
}

/// The change the picked letters make to the group of `letter`.
fn command(view: &View, side: Side, letter: &Arc<str>, editing: &Editing, label: &str) -> (Option<CommandRef>, Vec<Arc<str>>) {
    let facing = values::group_side(side);
    let masters = values::own_masters(view);
    let group = group_in(view, facing, letter);
    let mut groups = Groups::read(&view.doc.font, &masters);
    if !editing.out.is_empty() {
        let out = with_forms(view, facing, &editing.out);
        groups.leave(facing, &out);
        return (groups.command(label), out);
    }
    let added = with_forms(view, facing, &editing.add);
    if editing.whole {
        let into = group.clone().unwrap_or_default();
        let from: BTreeSet<String> = added.iter().filter_map(|n| group_in(view, facing, n)).filter(|g| *g != into).collect();
        if group.is_some() && !from.is_empty() {
            let steps: Vec<Value> = from.iter().flat_map(|from| merge(&view.doc.font, facing, from, &into, &masters)).collect();
            let glyphs = view.doc.font.glyphs.iter().filter(|g| facing.of(&g.kern_groups).is_some_and(|g| from.contains(g)));
            let letters = glyphs.map(|g| Arc::from(g.name.as_str())).collect();
            return (Some(values::batch(label, steps)), letters);
        }
    }
    let join = match group {
        Some(_) => Join { letters: added.clone(), to: Some(Arc::clone(letter)) },
        None => Join { letters: std::iter::once(Arc::clone(letter)).chain(added.iter().cloned()).collect(), to: None },
    };
    groups.join(facing, &[join], None);
    (groups.command(label), added)
}

impl Kern {
    /// Over the letters of a group: type letters to add, see how far that or taking some out reaches, do it.
    pub(super) fn change_group(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, t: &Target, side: Side, words: &KernToolWords) {
        let look = Look::of(ui);
        let letter = Arc::clone(values::letter(&t.pair, side));
        let facing = values::group_side(side);
        let group = group_in(&t.view, facing, &letter);
        let Some(mut editing) = self.editing.take() else { return };
        let mut done = false;
        let rect = ui.allocate_space(vec2(ui.available_width(), 30.0)).1;
        let id = cx.slot.with(("kern add", side == Side::Left));
        let typed = kit::typed(ui, rect, id, words.type_letters.as_str(), "", words.type_letters.as_str(), editing.take);
        editing.take &= !typed.has_focus;
        if let Some(text) = typed.entered {
            editing.add_letters(&t.view, &letter, t.view.doc.letters(&text));
        }
        if !(editing.add.is_empty() && editing.out.is_empty()) {
            let font_now = Arc::clone(&t.view.doc.font);
            let of = (font_now, t.view.weight, editing.add.clone(), editing.out.clone(), editing.whole);
            let same = |p: &Plan| Arc::ptr_eq(&p.of.0, &of.0) && p.of.1 == of.1 && p.of.2 == of.2 && p.of.3 == of.3 && p.of.4 == of.4;
            if !editing.plan.as_ref().is_some_and(same) {
                let (command, letters) = command(&t.view, side, &letter, &editing, words.groups.as_str());
                let (changes, named) = command.as_ref().map_or((0, Vec::new()), |c| effect(&t.view, side, &letters, c));
                let now: BTreeSet<Arc<str>> = values::members(&t.view, &t.pair, side).into_iter().collect();
                let moved: BTreeSet<Arc<str>> = letters.into_iter().collect();
                let after = if editing.out.is_empty() { now.union(&moved).count() } else { now.difference(&moved).count() };
                editing.plan = Some(Plan { of, command, size: (now.len(), after), changes, named });
            }
            ui.add_space(gap::S);
            let other = editing.add.iter().any(|n| group_in(&t.view, facing, n).is_some());
            // Off, only the picked letters come over from their group.
            if other && group.is_some() && kit::switch(ui, words.join_whole.as_str(), editing.whole) {
                editing.whole = !editing.whole;
            }
            if let Some(plan) = &editing.plan {
                ui.horizontal_wrapped(|ui| {
                    kit::sign(ui, Icon::Chain, &format!("{} → {}", plan.size.0, plan.size.1), words.moves.as_str(), look.text);
                    kit::sign(ui, Icon::Kerning, &plan.changes.to_string(), words.kerns.as_str(), look.text);
                });
                ui.add_space(gap::XS);
                let (list, text) = if editing.out.is_empty() { (&editing.add, &words.add) } else { (&editing.out, &words.take_out) };
                let names: Vec<String> = list.iter().take(8).map(|n| call(&t.view, n)).collect();
                let text = fill(text.as_str(), "letters", &names.join(" "));
                if kit::button(ui, &text, true, plan.command.is_some()).clicked()
                    && let Some(command) = plan.command.clone()
                {
                    cx.edit(command);
                    done = true;
                }
                for line in &plan.named {
                    wrapped(ui, line, font(size::SMALL), look.quiet);
                }
            }
        }
        ui.add_space(gap::XS);
        if kit::button(ui, words.cancel.as_str(), true, true).clicked() {
            done = true;
        }
        if !done {
            self.editing = Some(editing);
        }
    }

    /// Begins a change of the group with `name` picked to go out of it: what that changes shows before it is done.
    pub(super) fn take_out(&mut self, side: Side, name: Arc<str>, cx: &mut PlaceCx<'_>) {
        self.finish(cx);
        self.editing = Some(Editing { out: vec![name], take: false, ..Editing::new(side) });
    }

    /// Picks a letter of the group to go out of it, or lets a picked one stay.
    pub(super) fn leaves(&mut self, t: &Target, side: Side, name: Arc<str>) {
        let grouped = group_in(&t.view, values::group_side(side), values::letter(&t.pair, side)).is_some();
        let Some(editing) = self.editing.as_mut().filter(|e| grouped && e.add.is_empty()) else { return };
        match editing.out.iter().position(|n| *n == name) {
            Some(at) => {
                editing.out.remove(at);
            }
            None if editing.out.len() < PICKED => editing.out.push(name),
            None => {}
        }
    }

    /// While a group is changed: letters without a group on that side, to pick from. The joined forms of its letters come
    /// first: they have the same side at the gap and are kerned as letters of their own.
    pub(super) fn loose(&mut self, ui: &mut Ui, cx: &PlaceCx<'_>, t: &Target, side: Side, words: &KernToolWords) {
        let letter = values::letter(&t.pair, side);
        let facing = values::group_side(side);
        let Some(editing) = self.editing.as_mut() else { return };
        let doc = &t.view.doc;
        let ungrouped = |name: &Arc<str>| doc.font.glyph(name).is_some_and(|g| facing.of(&g.kern_groups).is_none());
        if !editing.forms.as_ref().is_some_and(|(font, _)| Arc::ptr_eq(font, &doc.font)) {
            let mut forms = free_forms(doc, &values::members(&t.view, &t.pair, side), facing);
            forms.retain(ungrouped);
            editing.forms = Some((Arc::clone(&doc.font), forms));
        }
        let forms = editing.forms.as_ref().map(|(_, forms)| forms.as_slice()).unwrap_or_default();
        let single =
            doc.order.entries.iter().filter(|e| e.base == e.name && !matches!(e.kind, Kind::Mark | Kind::Blank | Kind::Other) && e.name != *letter);
        let single = single.map(|e| &e.name).filter(|name| ungrouped(name) && !forms.contains(*name));
        let loose: Vec<Chip> = forms
            .iter()
            .chain(single)
            .take(OFFERED)
            .map(|name| Chip { name: Arc::clone(name), tip: call(&t.view, name), held: editing.add.contains(name), loose: true, ..Chip::default() })
            .collect();
        if loose.is_empty() {
            return;
        }
        ui.add_space(gap::S);
        wrapped(ui, words.loose.as_str(), font(size::SMALL), Look::of(ui).quiet);
        let key = if side == Side::Left { "kern loose left" } else { "kern loose right" };
        if let Some(name) = kit::chips(ui, key, &t.view, cx.ink, &loose, 22.0, |_| {}) {
            match editing.add.iter().position(|n| *n == name) {
                Some(at) => {
                    editing.add.remove(at);
                }
                None => editing.add_letters(&t.view, letter, vec![name]),
            }
            ui.ctx().request_repaint();
        }
    }
}
