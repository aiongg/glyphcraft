//! The window: the list of rules, the chosen one as columns or as code, and the person's text with it.

use std::collections::HashMap;
use std::rc::Rc;

use craft::theme::Variant;
use craft::ui::buttons::Button;
use craft::ui::contract::{Props as _, Show as _};
use egui::text::{LayoutJob, TextFormat};
use egui::{Align, Align2, Color32, FontId, Layout, Rect, Sense, Ui, UiBuilder, pos2, vec2};
use glyphcraft_kit::controls::{Face, check, fresh, icon_button, longer, words_as, words_in};
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::{Cx, Label, Look, Part, Value, Way, fill, gap, icons, json, own, plain, size, t, told_as, way};
use glyphcraft_widgets::Beside;
use glyphcraft_widgets::blocks::segments;
use glyphcraft_widgets::code_place::{RuleAsked, show_code, take_rule_asked};

use crate::change::{Came, Coming, Draft, FEATURE, Key, run, step};
use crate::changes::{self, Changes, alternates};
use crate::column::{self, Column};
use crate::draw::{Pen, before as line_before, under, wide};
use crate::list::{self, List, Row};
use crate::model::{Form, Member, Rule};
use crate::past::{Holds, Past, newest};
use crate::picker::{Groups, Picker, Target};
use crate::words::{self, Words};

const LIST: f32 = 236.0;
const LIST_NARROW: f32 = 212.0;
const HEADER: f32 = 44.0;
const WARNING: f32 = 40.0;
const CHANGES: f32 = 220.0;
const PICTURE: f32 = 84.0;
const CODE: f32 = 56.0;
const EDIT: f32 = 44.0;
/// The most rules the window lists and the most glyphs it reads of one of their places.
const MOST_RULES: usize = 1_000;
const MOST_GLYPHS: usize = 5_000;

#[derive(Default)]
pub struct Alternates {
    font: u64,
    read: Beside<Vec<Rule>>,
    /// The answer the window took last; a new one replaces what is shown.
    seen: Option<Rc<Result<Vec<Rule>, String>>>,
    drafts: Vec<Draft>,
    made: u64,
    chosen: Option<Key>,
    /// The row of the chosen rule, where the choice goes when the rule goes.
    at: usize,
    /// The chosen rule, changed as soon as the person changes it.
    shown: Option<(Key, Rule)>,
    /// Glyphs of Changes that have no alternate yet; they are not in the font.
    pending: HashMap<Key, Vec<String>>,
    /// The glyphs of a column that the form hides.
    stash: HashMap<Key, [Vec<Member>; 2]>,
    coming: Coming,
    /// The font is asked for a change since the last note.
    asks: bool,
    past: Past,
    asked: Option<RuleAsked>,
    list: List,
    before: Column,
    changes: Changes,
    after: Column,
    picker: Option<Picker>,
    groups: Groups,
    words: Words,
}

fn rules(session: &mut Session) -> Result<Vec<Rule>, String> {
    let params = json!({"feature": FEATURE, "columns": true, "limit": MOST_RULES, "glyphs": MOST_GLYPHS});
    let reply = session.query("font.features.rules", &params).map_err(|e| plain(&e))?;
    Ok(reply.get("rules").and_then(Value::as_array).into_iter().flatten().map(Rule::read).collect())
}

/// The rules of the font with those that are only in the window, in the order of the list.
fn rows<'a>(found: &'a [Rule], drafts: &'a [Draft]) -> Vec<(Key, &'a Rule)> {
    let mut out: Vec<(Key, &Rule)> = Vec::with_capacity(found.len() + drafts.len());
    for rule in found {
        let Some(id) = &rule.id else { continue };
        out.extend(drafts.iter().filter(|d| d.above.as_ref() == Some(id)).map(|d| (Key::Draft(d.at), &d.rule)));
        out.push((Key::Font(id.clone()), rule));
    }
    let placed = |above: &Option<String>| above.as_ref().is_some_and(|id| found.iter().any(|r| r.id.as_ref() == Some(id)));
    out.extend(drafts.iter().filter(|d| !placed(&d.above)).map(|d| (Key::Draft(d.at), &d.rule)));
    out
}

/// Whether the rows at two places can trade them.
fn trade(rows: &[(Key, &Rule)], from: usize, to: usize) -> bool {
    match (rows.get(from), rows.get(to)) {
        (Some((Key::Draft(_), _)), Some(_)) | (Some(_), Some((Key::Draft(_), _))) => true,
        (Some((_, one)), Some((_, other))) => one.lookup == other.lookup,
        _ => false,
    }
}

impl Alternates {
    fn holds(&self) -> Holds {
        Holds { drafts: self.drafts.clone(), pending: self.pending.clone(), stash: self.stash.clone(), chosen: self.chosen.clone() }
    }

    /// Puts back what the window held before a step, or after it.
    fn hold(&mut self, holds: Holds) {
        (self.drafts, self.pending, self.stash) = (holds.drafts, holds.pending, holds.stash);
        (self.chosen, self.shown, self.picker) = (holds.chosen, None, None);
        self.before.clear();
        self.changes.clear();
        self.after.clear();
        self.list.reveal = true;
    }

    /// Asks the font for a change of the row `key`, as one step.
    fn run(&mut self, cx: &Cx<'_>, key: Key, label: &'static str, steps: Vec<Value>) {
        self.asks = true;
        run(cx, &self.coming, key, label, steps, None);
    }

    fn draft(&mut self, rule: Rule, above: Option<String>, from: Option<String>) -> Key {
        self.made += 1;
        self.drafts.push(Draft { at: self.made, rule, above, from });
        Key::Draft(self.made)
    }

    fn choose(&mut self, key: Key) {
        if self.chosen.as_ref() != Some(&key) {
            self.chosen = Some(key);
            self.shown = None;
            self.before.clear();
            self.changes.clear();
            self.after.clear();
            self.picker = None;
        }
    }

    /// What changes have made of the rows.
    fn arrive(&mut self) {
        let coming: Vec<Came> = self.coming.borrow_mut().drain(..).collect();
        for one in coming {
            match one {
                Came::Rule(key, id) => {
                    let now = Key::Font(id.clone());
                    if let Some(glyphs) = self.pending.remove(&key) {
                        self.pending.insert(now.clone(), glyphs);
                    }
                    if let Some(hidden) = self.stash.remove(&key) {
                        self.stash.insert(now.clone(), hidden);
                    }
                    if let Key::Draft(at) = key {
                        self.drafts.retain(|d| d.at != at);
                    }
                    if self.chosen.as_ref() == Some(&key) {
                        self.chosen = Some(now.clone());
                        if let Some((of, rule)) = &mut self.shown {
                            (*of, rule.id) = (now, Some(id));
                        }
                    }
                }
                Came::Refused(back) => {
                    if let Some(draft) = back.filter(|back| !self.drafts.iter().any(|d| d.at == back.at)) {
                        self.drafts.push(draft);
                    }
                    self.shown = None;
                }
                Came::Over(step) => {
                    let holds = self.holds();
                    self.past.came(step, &holds);
                }
            }
        }
    }

    /// Takes a new answer of the engine in.
    fn take(&mut self, answer: Rc<Result<Vec<Rule>, String>>) {
        if self.seen.as_ref().is_some_and(|seen| Rc::ptr_eq(seen, &answer)) {
            return;
        }
        self.shown = None;
        if let Ok(found) = answer.as_ref() {
            // Undo brought back a rule that the window held while a column of it was empty.
            let there = |id: &Option<String>| id.as_ref().is_some_and(|id| found.iter().any(|r| r.id.as_ref() == Some(id)));
            let back = self.drafts.iter().find(|d| there(&d.from)).map(|d| (Key::Draft(d.at), d.from.clone()));
            self.drafts.retain(|d| !there(&d.from));
            if let Some((key, Some(id))) = back
                && self.chosen.as_ref() == Some(&key)
            {
                self.chosen = Some(Key::Font(id));
            }
        }
        self.seen = Some(answer);
    }

    /// Writes the changed rule where it belongs: into the font once it says enough, into the window until then. `first` is what
    /// the font needs before that, in the same step.
    fn commit(&mut self, cx: &Cx<'_>, found: &[Rule], mut rule: Rule, label: &'static str, first: Option<Value>) {
        let (Some(key), Some(font)) = (self.chosen.clone(), cx.font()) else { return };
        let waiting: Vec<String> = rule.changes.iter().filter(|(_, to)| to.is_none()).map(|(from, _)| from.clone()).collect();
        self.pending.insert(key.clone(), waiting);
        let draft = match key {
            Key::Draft(at) => self.drafts.iter().position(|d| d.at == at),
            Key::Font(_) => None,
        };
        let mut steps: Vec<Value> = first.into_iter().collect();
        if rule.complete() {
            steps.extend(rule.classes(font));
        }
        match (rule.complete(), rule.id.clone()) {
            (true, Some(id)) => {
                let mut params = rule.parts();
                if let Some(map) = params.as_object_mut() {
                    map.insert("id".to_owned(), json!(id));
                }
                steps.push(step("font.features.setRule", params));
                self.run(cx, key.clone(), label, steps);
            }
            (true, None) => {
                let above = draft.and_then(|at| self.drafts.get(at)).and_then(|d| d.above.clone());
                let mut params = rule.parts();
                if let Some(map) = params.as_object_mut() {
                    map.insert("active".to_owned(), json!(rule.active));
                    if let Some(name) = &rule.name {
                        map.insert("name".to_owned(), json!(name));
                    }
                    match above.filter(|id| found.iter().any(|r| r.id.as_ref() == Some(id))) {
                        Some(above) => map.insert("above".to_owned(), json!(above)),
                        None => map.insert("feature".to_owned(), json!(FEATURE)),
                    };
                }
                steps.push(step("font.features.addRule", params));
                self.run(cx, key.clone(), label, steps);
            }
            (false, Some(id)) => {
                let above = found.iter().skip_while(|r| r.id.as_ref() != Some(&id)).nth(1).and_then(|r| r.id.clone());
                rule.id = None;
                let now = self.draft(rule.clone(), above, Some(id.clone()));
                if let Some(glyphs) = self.pending.remove(&key) {
                    self.pending.insert(now.clone(), glyphs);
                }
                if let Some(hidden) = self.stash.remove(&key) {
                    self.stash.insert(now.clone(), hidden);
                }
                self.chosen = Some(now.clone());
                self.shown = Some((now.clone(), rule));
                steps.push(step("font.features.removeRules", json!({"ids": [id]})));
                self.run(cx, now, label, steps);
                return;
            }
            (false, None) if steps.is_empty() => {}
            (false, None) => self.run(cx, key.clone(), label, steps),
        }
        if let Some(draft) = draft.and_then(|at| self.drafts.get_mut(at)) {
            draft.rule = rule.clone();
        }
        self.shown = Some((key, rule));
    }

    /// A rule asked for from the text or from Font Info.
    fn ask(&mut self, found: &[Rule], pen: Pen<'_>) {
        match self.asked.take() {
            Some(RuleAsked::At { entry, bytes }) => {
                let at = found.iter().find(|r| r.entry == entry && r.bytes == bytes);
                if let Some(id) = at.and_then(|r| r.id.clone()) {
                    self.choose(Key::Font(id));
                    self.list.reveal = true;
                }
            }
            Some(RuleAsked::Between { pair }) => {
                let [first, second] = pair;
                let other = |glyph: &str| !alternates(&pen.doc.font, glyph).is_empty();
                let mut rule = Rule::new();
                // The letter of the two that has alternates is the one that changes.
                let changed = if !other(&first) && other(&second) {
                    rule.form = Form::After;
                    rule.before = vec![Member::glyph(&first)];
                    second
                } else {
                    rule.form = Form::Before;
                    rule.after = vec![Member::glyph(&second)];
                    first
                };
                rule.changes = vec![(changed, None)];
                let key = self.draft(rule, None, None);
                self.choose(key);
                self.list.reveal = true;
            }
            Some(RuleAsked::For { letter, next, previous }) => {
                let mut rule = Rule::new();
                // The person picks Between, After or Before there.
                if let Some(next) = next {
                    rule.form = Form::Before;
                    rule.after = vec![Member::glyph(&next)];
                } else if let Some(previous) = previous {
                    rule.form = Form::After;
                    rule.before = vec![Member::glyph(&previous)];
                }
                rule.changes = vec![(letter, None)];
                let key = self.draft(rule, None, None);
                self.choose(key);
                self.list.reveal = true;
            }
            None => {}
        }
    }

    fn listed(&mut self, ui: &mut Ui, cx: &Cx<'_>, rect: Rect, found: &[Rule], pen: Pen<'_>) {
        let rows = rows(found, &self.drafts);
        let shown: Vec<Row<'_>> = rows
            .iter()
            .enumerate()
            .map(|(at, (key, rule))| {
                let up = at > 0 && trade(&rows, at, at - 1);
                Row { key, rule, up, down: trade(&rows, at, at + 1) }
            })
            .collect();
        let Some(did) = self.list.show(ui, rect, &shown, self.chosen.as_ref(), pen) else { return };
        let rule_of = |key: &Key| rows.iter().find(|(of, _)| of == key).map(|(_, rule)| (*rule).clone());
        let ids: Vec<Option<String>> = rows.iter().map(|(_, rule)| rule.id.clone()).collect();
        match did {
            list::Did::Choose(key) => self.choose(key),
            list::Did::New => {
                drop(rows);
                let key = self.draft(Rule::new(), None, None);
                self.choose(key);
                self.list.reveal = true;
            }
            list::Did::Rename(key, name) => match (&key, rule_of(&key).and_then(|r| r.id)) {
                (Key::Draft(at), _) => {
                    let at = *at;
                    drop(rows);
                    if let Some(draft) = self.drafts.iter_mut().find(|d| d.at == at) {
                        draft.rule.name = Some(name).filter(|name| !name.is_empty());
                    }
                    self.shown = None;
                }
                (_, Some(id)) => {
                    drop(rows);
                    self.run(cx, key, "Name Feature Rule", vec![step("font.features.setRule", json!({"id": id, "name": name}))]);
                }
                _ => {}
            },
            list::Did::Active(key, on) => {
                let rule = rule_of(&key);
                drop(rows);
                self.active(cx, key, rule, on);
            }
            list::Did::Duplicate(key) => match (&key, rule_of(&key)) {
                (Key::Draft(_), Some(rule)) => {
                    drop(rows);
                    let copy = self.draft(rule, None, None);
                    self.choose(copy);
                }
                (_, Some(Rule { id: Some(id), .. })) => {
                    drop(rows);
                    self.choose(key.clone());
                    self.run(cx, key, "Duplicate Feature Rule", vec![step("font.features.duplicateRule", json!({"id": id}))]);
                }
                _ => {}
            },
            list::Did::Move(from, to) => {
                if from == to || !trade(&rows, from, to) {
                    return;
                }
                let Some(key) = rows.get(from).map(|(key, _)| key.clone()) else { return };
                // The first rule of the font at the new place or behind it, and the last one before it.
                let behind = ids.iter().skip(if to > from { to + 1 } else { to }).flatten().next().cloned();
                let ahead = ids.iter().take(if to > from { to + 1 } else { to }).flatten().next_back().cloned();
                match (&key, ids.get(from).cloned().flatten()) {
                    (Key::Draft(at), _) => {
                        let at = *at;
                        drop(rows);
                        if let Some(place) = self.drafts.iter().position(|d| d.at == at) {
                            let mut draft = self.drafts.remove(place);
                            draft.above = behind;
                            self.drafts.push(draft);
                        }
                    }
                    (_, Some(id)) => {
                        let beside = if to < from { behind.map(|other| ("above", other)) } else { ahead.map(|other| ("below", other)) };
                        if let Some((side, other)) = beside.filter(|(_, other)| *other != id) {
                            let mut params = json!({"id": id});
                            if let Some(map) = params.as_object_mut() {
                                map.insert(side.to_owned(), json!(other));
                            }
                            drop(rows);
                            self.run(cx, key, "Move Feature Rule", vec![step("font.features.moveRule", params)]);
                        }
                    }
                    _ => {}
                }
            }
            list::Did::Delete(key) => {
                let id = rule_of(&key).and_then(|r| r.id);
                let place = rows.iter().position(|(of, _)| *of == key).unwrap_or(0);
                let next = rows.get(place + 1).or_else(|| place.checked_sub(1).and_then(|at| rows.get(at))).map(|(of, _)| of.clone());
                drop(rows);
                self.pending.remove(&key);
                self.stash.remove(&key);
                match (&key, id) {
                    (Key::Draft(at), _) => {
                        let at = *at;
                        self.drafts.retain(|d| d.at != at);
                        if let Some(next) = next.filter(|_| self.chosen.as_ref() == Some(&key)) {
                            self.choose(next);
                        }
                    }
                    (_, Some(id)) => {
                        self.run(cx, key, "Delete Feature Rule", vec![step("font.features.removeRules", json!({"ids": [id]}))]);
                    }
                    _ => {}
                }
            }
            list::Did::Code(key) => {
                if let Some(rule) = rule_of(&key) {
                    code(ui, cx, &rule);
                }
            }
        }
    }

    fn active(&mut self, cx: &Cx<'_>, key: Key, rule: Option<Rule>, on: bool) {
        if let Some((of, shown)) = &mut self.shown
            && *of == key
        {
            shown.active = on;
        }
        match (&key, rule.and_then(|r| r.id)) {
            (Key::Draft(at), _) => {
                if let Some(draft) = self.drafts.iter_mut().find(|d| d.at == *at) {
                    draft.rule.active = on;
                }
            }
            (_, Some(id)) => {
                let label = if on { "Turn On Feature Rule" } else { "Turn Off Feature Rule" };
                self.run(cx, key, label, vec![step("font.features.setRule", json!({"id": id, "active": on}))]);
            }
            _ => {}
        }
    }

    /// The name, the form and the switch of the chosen rule. Gives the height it took.
    fn header(&mut self, ui: &mut Ui, cx: &Cx<'_>, rect: Rect, rule: &Rule, found: &[Rule], pen: Pen<'_>) -> f32 {
        let look = Look::of(ui);
        let forms: [Label<'_>; 3] = ["Between".into(), "After".into(), "Before".into()];
        let forms_wide = 200.0 + forms.len() as f32 * longer(ui, &forms);
        let controls = 120.0 + forms_wide + longer(ui, &["Active".into()]);
        let two = rect.width() < controls + 190.0;
        let height = if two { size::row(HEADER) + size::control() + gap::s() } else { size::row(HEADER) };
        let head = Rect::from_min_size(rect.min, vec2(rect.width(), height));
        ui.painter().rect_filled(head, 0.0, look.pane);
        under(ui, head);
        let way = Way::of(rect);
        let title = Rect::from_min_size(rect.min, vec2(if two { rect.width() } else { rect.width() - controls }, size::row(HEADER)))
            .shrink2(vec2(gap::l(), 0.0));
        words_as(ui, way.rect(title), rule.title(&pen.doc.font), Face::Bold, look.text);
        let line = if two {
            Rect::from_min_size(
                pos2(rect.left() + gap::m(), rect.top() + size::row(HEADER) - gap::xs()),
                vec2(rect.width() - 2.0 * gap::m(), size::control()),
            )
        } else {
            Rect::from_min_max(pos2(rect.right() - controls, rect.top()), pos2(rect.right() - gap::m(), rect.top() + size::row(HEADER)))
        };
        let (mut form, mut active, mut show) = (None, None, false);
        ui.scope_builder(UiBuilder::new().max_rect(way.rect(line)).layout(way::from_end(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = gap::m();
            if rule.fits {
                show = icon_button(ui, "code", "Show in Features", rule.id.is_some()) && fresh(ui);
            }
            // A box takes all the room it is given.
            let room = vec2(wide(ui, t("Active")).ceil() + size::ICON + 2.0 * gap::s(), size::control());
            active = ui.allocate_ui(room, |ui| check(ui, "Active", rule.active)).inner.filter(|_| fresh(ui));
            if rule.fits {
                let now = Form::ALL.iter().position(|f| *f == rule.form).unwrap_or(0);
                let picked = segments(ui, "Form", now, &forms, forms_wide);
                form = picked.filter(|_| fresh(ui)).and_then(|at| Form::ALL.get(at).copied()).filter(|f| *f != rule.form);
            }
        });
        if show {
            code(ui, cx, rule);
        }
        if let (Some(on), Some(key)) = (active, self.chosen.clone()) {
            self.active(cx, key, Some(rule.clone()), on);
        }
        if let (Some(form), Some(key)) = (form, self.chosen.clone()) {
            let mut next = rule.clone();
            let hidden = self.stash.entry(key).or_default();
            let [first, second] = hidden;
            next.form = form;
            for (shown, members, held) in [(form.has_before(), &mut next.before, first), (form.has_after(), &mut next.after, second)] {
                if !shown && !members.is_empty() {
                    *held = std::mem::take(members);
                } else if shown && members.is_empty() {
                    *members = std::mem::take(held);
                }
            }
            self.before.clear();
            self.after.clear();
            self.commit(cx, found, next, "Change Feature Rule", None);
        }
        height
    }

    /// The line that says an earlier rule comes first, with the button that repairs the order.
    fn warning(&mut self, ui: &mut Ui, cx: &Cx<'_>, rect: Rect, rule: &Rule, found: &[Rule]) {
        let look = Look::of(ui);
        under(ui, rect);
        let first = rule.never.first().and_then(|id| {
            let rows = rows(found, &self.drafts);
            let at = rows.iter().position(|(_, r)| r.id.as_ref() == Some(id))?;
            let other = rows.get(at).map(|(_, r)| r.lookup == rule.lookup)?;
            Some((at + 1, id.clone(), other))
        });
        let Some((number, other, can)) = first else { return };
        let inner = rect.shrink2(vec2(gap::m(), 0.0));
        let way = Way::of(rect);
        icons::paint(ui.painter(), way.pos(pos2(inner.left() + size::ICON / 2.0, inner.center().y)), "warning", size::ICON, look.bad);
        let words = inner.with_min_x(inner.left() + size::ICON + gap::s());
        words_in(
            ui,
            way.rect(words),
            fill!("Never used, rule {number} is first", number),
            FontId::proportional(size::WORDS),
            look.text,
            Align2::LEFT_CENTER,
        );
        let Some((key, id)) = self.chosen.clone().zip(rule.id.clone()).filter(|_| can) else { return };
        let buttons = inner.shrink2(vec2(0.0, (inner.height() - size::control()) / 2.0));
        let mut pressed = false;
        ui.scope_builder(UiBuilder::new().max_rect(buttons).layout(way::from_end(Align::Center)), |ui| {
            let label = fill!("Move Above {number}", number).shown().to_owned();
            pressed = Button::new(label).variant(Variant::PRIMARY).show(ui).clicked() && fresh(ui);
        });
        if pressed {
            let params = json!({"id": id, "above": other});
            self.run(cx, key, "Move Feature Rule", vec![step("font.features.moveRule", params)]);
        }
    }

    /// Left, Changes and Right: the sides of the letter, which every language has in this order.
    fn columns(&mut self, ui: &mut Ui, cx: &Cx<'_>, rect: Rect, rule: &Rule, found: &[Rule], pen: Pen<'_>) {
        let rtl = rule.is_rtl(&pen.doc.font);
        // The model is in the order of the code; from right to left what stands before is at the right.
        let mut order = [(Target::Before, rule.form.has_before()), (Target::Changes, true), (Target::After, rule.form.has_after())];
        if rtl {
            order.reverse();
        }
        let shown: Vec<Target> = order.iter().filter(|(_, shown)| *shown).map(|(target, _)| *target).collect();
        let narrow = rect.width() < 640.0;
        let middle = if narrow { (rect.width() / shown.len() as f32).min(188.0) } else { CHANGES };
        let side = (rect.width() - middle) / (shown.len().max(2) - 1) as f32;
        let mut left = rect.left();
        let mut next = None;
        for (at, target) in shown.iter().enumerate() {
            let width = if *target == Target::Changes { middle } else { side };
            let place = Rect::from_min_size(pos2(left, rect.top()), vec2(width, rect.height()));
            left += width;
            let changes_at = order.iter().filter(|(_, shown)| *shown).position(|(t, _)| *t == Target::Changes).unwrap_or(0);
            let title = if at < changes_at { "Left" } else { "Right" };
            ui.scope_builder(UiBuilder::new().max_rect(place), |ui| {
                ui.set_clip_rect(place.intersect(ui.clip_rect()));
                match target {
                    Target::Changes => match self.changes.show(ui, place, &rule.changes, rtl, pen) {
                        Some(changes::Did::Add) => self.picker = Some(Picker::new(Target::Changes, rtl)),
                        Some(changes::Did::Remove(places)) => {
                            let mut changed = rule.clone();
                            let mut at = 0;
                            changed.changes.retain(|_| {
                                at += 1;
                                !places.contains(&(at - 1))
                            });
                            next = Some((changed, "Change Feature Rule"));
                        }
                        Some(changes::Did::Set(at, name)) => {
                            let mut changed = rule.clone();
                            if let Some((_, to)) = changed.changes.get_mut(at) {
                                *to = Some(name);
                                next = Some((changed, "Change Feature Rule"));
                            }
                        }
                        Some(changes::Did::Make(at, name)) => self.make(cx, rule, found, at, &name),
                        None => {}
                    },
                    Target::Before | Target::After => {
                        let is_before = *target == Target::Before;
                        let (column, members, taken) =
                            if is_before { (&mut self.before, &rule.before, &rule.taken[0]) } else { (&mut self.after, &rule.after, &rule.taken[1]) };
                        match column.show(ui, place, title, members, taken, rtl, pen) {
                            Some(column::Did::Add) => self.picker = Some(Picker::new(*target, rtl)),
                            Some(column::Did::Remove(places)) => {
                                let mut changed = rule.clone();
                                let members = if is_before { &mut changed.before } else { &mut changed.after };
                                let mut at = 0;
                                members.retain(|_| {
                                    at += 1;
                                    !places.contains(&(at - 1))
                                });
                                next = Some((changed, "Change Feature Rule"));
                            }
                            None => {}
                        }
                    }
                }
            });
            if at > 0 {
                line_before(ui, place);
            }
        }
        if let Some(picker) = &mut self.picker
            && let Some(done) = picker.show(ui, cx, &self.groups)
        {
            let target = picker.target;
            self.picker = None;
            if let Some(picked) = done {
                let mut changed = rule.clone();
                if target == Target::Changes {
                    for name in picked.iter().flat_map(|m| &m.glyphs) {
                        if !changed.changes.iter().any(|(from, _)| from == name) {
                            changed.changes.push((name.clone(), None));
                        }
                    }
                } else {
                    let members = if target == Target::Before { &mut changed.before } else { &mut changed.after };
                    for member in picked {
                        if !members.iter().any(|m| m.text == member.text) {
                            members.push(member);
                        }
                    }
                }
                next = Some((changed, "Change Feature Rule"));
            }
        }
        if let Some((changed, label)) = next {
            self.commit(cx, found, changed, label, None);
        }
    }

    /// A new alternate for the glyph at `at`, and the rule with it, in one step.
    fn make(&mut self, cx: &Cx<'_>, rule: &Rule, found: &[Rule], at: usize, typed: &str) {
        let Some(from) = rule.changes.get(at).map(|(from, _)| from.clone()) else { return };
        let suffix = typed.strip_prefix(&from).and_then(|rest| rest.strip_prefix('.')).unwrap_or(typed).trim_start_matches('.').to_owned();
        if suffix.is_empty() {
            return;
        }
        let name = format!("{from}.{suffix}");
        let mut changed = rule.clone();
        if let Some((_, to)) = changed.changes.get_mut(at) {
            *to = Some(name.clone());
        }
        if cx.font().is_some_and(|font| font.glyph(&name).is_some()) {
            self.commit(cx, found, changed, "Change Feature Rule", None);
            return;
        }
        // The glyph is there before the rule names it.
        let duplicate = step("glyph.duplicateGlyph", json!({"glyphs": [from], "suffix": suffix}));
        self.commit(cx, found, changed, "Add Alternate", Some(duplicate));
    }

    /// The chosen rule and the text under it.
    fn one(&mut self, ui: &mut Ui, cx: &Cx<'_>, rect: Rect, rule: &Rule, found: &[Rule], pen: Pen<'_>) {
        let look = Look::of(ui);
        let mut top = rect.top() + self.header(ui, cx, rect, rule, found, pen);
        let foot = Rect::from_min_max(pos2(rect.left(), rect.bottom() - size::row(words::FOOT)), rect.max);
        let high = if rect.height() < 520.0 { words::HIGH - 20.0 } else { words::HIGH };
        let text = Rect::from_min_max(pos2(rect.left(), foot.top() - high), pos2(rect.right(), foot.top()));
        if rule.fits {
            if !rule.never.is_empty() {
                let line = Rect::from_min_size(pos2(rect.left(), top), vec2(rect.width(), WARNING));
                self.warning(ui, cx, line, rule, found);
                top += WARNING;
            }
            let columns = Rect::from_min_max(pos2(rect.left(), top), pos2(rect.right(), text.top()));
            self.columns(ui, cx, columns, rule, found, pen);
        } else {
            by_hand(ui, cx, Rect::from_min_max(pos2(rect.left(), top), pos2(rect.right(), text.top())), rule, pen);
        }
        ui.painter().hline(rect.x_range(), text.top(), look.rule());
        self.words.show(ui, cx, text, foot, Some(rule), pen);
    }
}

fn code(ui: &Ui, cx: &Cx<'_>, rule: &Rule) {
    show_code(ui, cx, &json!({"entry": rule.entry, "line": rule.line, "column": rule.column}));
}

/// The first glyph of each place.
fn letters(places: &[Vec<String>], color: Color32) -> impl Iterator<Item = (&str, Color32)> {
    places.iter().filter_map(move |place| Some((place.first()?.as_str(), color)))
}

/// A rule three columns can't show: its picture, its code and the way to Font Info.
fn by_hand(ui: &mut Ui, cx: &Cx<'_>, rect: Rect, rule: &Rule, pen: Pen<'_>) {
    let look = Look::of(ui);
    ui.painter().rect_filled(rect, 0.0, look.paper);
    let high = PICTURE + CODE + EDIT;
    let top = rect.top() + ((rect.height() - high) / 2.0).max(0.0);
    let picture = Rect::from_min_size(pos2(rect.left(), top), vec2(rect.width(), PICTURE));
    let [before, input, after] = &rule.places;
    let line = |middle| {
        let mut out: Vec<(&str, Color32)> = letters(before, look.quiet).collect();
        out.extend(letters(middle, look.ink));
        out.extend(letters(after, look.quiet));
        if rule.is_rtl(&pen.doc.font) {
            out.reverse();
        }
        out
    };
    let (one, two) = (line(input), line(if rule.results.is_empty() { input } else { &rule.results }));
    let em = 44.0;
    let wide = |letters: &[(&str, Color32)]| pen.width(letters.iter().map(|(name, _)| *name), em);
    let (first, second) = (wide(&one), wide(&two));
    let arrow = 56.0;
    let em = em * ((rect.width() - arrow - 2.0 * gap::l()) / (first + second).max(1.0)).min(1.0);
    let scale = em / 44.0;
    let left = picture.center().x - (first * scale + arrow + second * scale) / 2.0;
    // What it becomes stands after what it was; the letters of each keep their order.
    let way = Way::of(picture);
    let at = |x: f32, width: f32| {
        let place = way.rect(Rect::from_min_size(pos2(x, picture.top()), vec2(width, PICTURE)));
        place.with_max_x(place.right() + 2.0)
    };
    pen.row(ui, at(left, first * scale), &one, em);
    let sign = Rect::from_min_size(pos2(left + first * scale, picture.top()), vec2(arrow, PICTURE));
    words_in(ui, way.rect(sign), own(if way.turns() { "←" } else { "→" }), FontId::proportional(size::TITLE), look.quiet, Align2::CENTER_CENTER);
    pen.row(ui, at(sign.right(), second * scale), &two, em);

    let code_at = Rect::from_min_size(pos2(rect.left(), picture.bottom()), vec2(rect.width(), CODE));
    ui.painter().hline(rect.x_range(), code_at.top(), look.rule());
    ui.painter().hline(rect.x_range(), code_at.bottom(), look.rule());
    let mut job = LayoutJob::default();
    job.wrap.max_width = code_at.width() - 2.0 * gap::l();
    job.wrap.max_rows = 3;
    for word in rule.code.split_inclusive(char::is_whitespace) {
        let color = if word.starts_with('@') || word.starts_with("[@") { look.hold } else { look.ink };
        job.append(word, 0.0, TextFormat { font_id: FontId::monospace(size::WORDS), color, ..TextFormat::default() });
    }
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let place = pos2(code_at.left() + gap::l(), code_at.center().y - galley.size().y / 2.0);
    ui.painter().with_clip_rect(code_at).galley(place, galley, look.ink);
    ui.interact(code_at, ui.scope_id().with("code"), Sense::hover()).on_hover_text(&rule.code);

    let buttons = Rect::from_min_size(pos2(rect.left(), code_at.bottom() + gap::s()), vec2(rect.width() - gap::m(), size::control()));
    ui.scope_builder(UiBuilder::new().max_rect(Way::of(rect).rect(buttons)).layout(way::from_end(Align::Center)), |ui| {
        if Button::new(t("Edit in Features…").to_owned()).show(ui).clicked() && fresh(ui) {
            code(ui, cx, rule);
        }
    });
}

impl Part for Alternates {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(pen) = Pen::of(cx) else { return };
        let look = Look::of(ui);
        if self.font != pen.doc.id {
            *self = Alternates { font: pen.doc.id, ..Alternates::default() };
        }
        if let Some(asked) = take_rule_asked(ui, self.font) {
            self.asked = Some(asked);
        }
        self.arrive();
        let fresh_answer = self.read.get(ui, cx, "", rules);
        let answer = fresh_answer.clone().or_else(|| self.read.last(cx));
        let rect = ui.available_rect_before_wrap();
        ui.allocate_rect(rect, Sense::hover());
        ui.painter().rect_filled(rect, 0.0, look.pane);
        let Some(answer) = answer else { return };
        if let Some(answer) = &fresh_answer {
            self.take(Rc::clone(answer));
        }
        if let Some(holds) = self.past.follow(pen.doc) {
            self.hold(holds);
        }
        let before = self.holds();
        let found: &[Rule] = match answer.as_ref() {
            Ok(found) => found,
            Err(problem) => {
                words_in(ui, rect.shrink(gap::l()), told_as(problem), FontId::proportional(size::WORDS), look.quiet, Align2::CENTER_CENTER);
                return;
            }
        };
        if fresh_answer.is_some() {
            self.ask(found, pen);
            // The chosen rule went: the one now at its row is chosen.
            let rows = rows(found, &self.drafts);
            let there = self.chosen.as_ref().is_some_and(|key| rows.iter().any(|(of, _)| of == key));
            if !there {
                let next = rows.get(self.at.min(rows.len().saturating_sub(1))).map(|(key, _)| key.clone());
                drop(rows);
                match next {
                    Some(key) => self.choose(key),
                    None => (self.chosen, self.shown) = (None, None),
                }
            }
        }

        let narrow = rect.width() < 760.0;
        let left = rect.with_max_x(rect.left() + if narrow { LIST_NARROW } else { LIST });
        let right = rect.with_min_x(left.right() + 1.0);
        let way = Way::of(rect);
        self.listed(ui, cx, way.rect(left), found, pen);
        ui.painter().vline(way.x(left.right() + 0.5), rect.y_range(), look.rule());

        let rows = rows(found, &self.drafts);
        let place = self.chosen.as_ref().and_then(|key| rows.iter().position(|(of, _)| of == key));
        if let Some(place) = place {
            self.at = place;
        }
        if self.shown.as_ref().map(|(key, _)| key) != self.chosen.as_ref()
            && let Some((key, rule)) = place.and_then(|at| rows.get(at))
        {
            let mut rule = (*rule).clone();
            for glyph in self.pending.get(key).into_iter().flatten() {
                if !rule.changes.iter().any(|(from, _)| from == glyph) {
                    rule.changes.push((glyph.clone(), None));
                }
            }
            self.shown = Some((key.clone(), rule));
        }
        let empty = rows.is_empty();
        drop(rows);
        let shown = self.shown.as_ref().filter(|(key, _)| Some(key) == self.chosen.as_ref()).map(|(_, rule)| rule.clone());
        match shown {
            Some(rule) => self.one(ui, cx, way.rect(right), &rule, found, pen),
            None if empty => {
                let middle = way.pos(right.center());
                let words = Rect::from_center_size(middle - vec2(0.0, 20.0), vec2(right.width(), 20.0));
                words_in(ui, words, "No Rules", FontId::proportional(size::TITLE), look.quiet, Align2::CENTER_CENTER);
                let button = Rect::from_center_size(middle + vec2(0.0, 12.0), vec2(100.0, size::control()));
                ui.scope_builder(UiBuilder::new().max_rect(button).layout(Layout::top_down(Align::Center)), |ui| {
                    if Button::new(t("New Rule").to_owned()).variant(Variant::PRIMARY).show(ui).clicked() && fresh(ui) {
                        let key = self.draft(Rule::new(), None, None);
                        self.choose(key);
                    }
                });
            }
            None => {}
        }
        let (after, asked) = (self.holds(), std::mem::take(&mut self.asks));
        self.past.note(before, after, asked, newest(pen.doc));
    }

    fn has_step(&self, back: bool, cx: &Cx<'_>) -> bool {
        cx.doc().is_some_and(|doc| doc.id == self.font && self.past.comes_next(back, newest(doc)))
    }

    fn step(&mut self, back: bool, cx: &Cx<'_>) {
        if let Some(holds) = cx.doc().filter(|doc| doc.id == self.font).and_then(|doc| self.past.go(back, newest(doc))) {
            self.hold(holds);
        }
    }

    fn closed(&mut self, _cx: &Cx<'_>) {
        glyphcraft_kit::part::take_all_keys(false);
    }
}
