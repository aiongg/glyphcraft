//! The rules of the chosen feature as pictures: a row each, the chosen one with what one can do with it. Only the rows in
//! view are drawn, and only their pages are read ([`book`]).

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use egui::{Align, Align2, Color32, Layout, Rect, Response, Role, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use serde_json::{Value, json};

use super::book::{self, Book, Part, Rule};
use super::draft::{Draft, Endings, What};
use super::fill;
use super::language::{self, Languages};
use super::picture::{self, Zone};
use super::trial::{Trials, Want, warnings};
use super::words::RuleWords;
use crate::places::PlaceCx;
use crate::places::kit::{self, Chip, lay_line, press, press_on, say};
use crate::places::proof::set::Setting;
use crate::places::shared::letters::Letters;
use crate::places::tokens::{Look, font, gap, size};
use crate::shell::font_info_tabs::{EntryKey, EntryKind, select_entries};

/// The height of a rule.
const ROW: f32 = 52.0;
/// The room at the end of a row for where the rule holds.
const NOTE: f32 = 170.0;
/// Letters of a set that is open, and their size.
const OPEN: usize = 240;
const CHIP: f32 = 30.0;
/// Longest name of a row, in characters, and most rules whose warnings are kept.
const NAMED: usize = 200;
const WARNED: usize = 500;
/// How many passes a new rule is looked for: the font comes into the window a pass after the answer.
const TRIES: u8 = 4;

/// Why the last wish was not granted.
#[derive(Clone, Debug, PartialEq)]
pub enum Refused {
    /// The message of the engine.
    Engine(String),
    /// A list of the rule can't be read whole.
    Set,
}

/// The rule one chose.
pub struct Chosen {
    pub index: usize,
    pub rule: Rc<Rule>,
    /// The set that is open: its part and place, its letters and how many there are.
    open: Option<(Part, usize, Vec<Arc<str>>, usize)>,
}

/// What the rules part of Features remembers.
#[derive(Default)]
pub struct Rules {
    /// The entry whose rules show.
    of: Option<EntryKey>,
    pub book: Book,
    pub languages: Languages,
    pub endings: Endings,
    pub chosen: Option<Chosen>,
    /// The rule to choose once it is read, and for how many passes more.
    next: Option<(String, u8)>,
    /// The row to bring into view.
    reveal: Option<usize>,
    /// The height of what stands under the chosen row.
    under: f32,
    /// What the engine warned of, by rule.
    warned: HashMap<String, Vec<String>>,
    pub refused: Option<Refused>,
    /// The rule that is made or changed.
    pub draft: Option<Draft>,
    /// The slot that letters go to, and for how many passes it wants the keyboard.
    pub held: (Part, usize),
    pub wish: u8,
    /// The slot had the keyboard in the last pass.
    pub typing: bool,
    pub letters: Letters,
    pub trials: Trials,
    pub want: Option<Want>,
    /// The code stands beside the pictures.
    pub code: bool,
    /// The caret in the code as it was seen last.
    pub caret: Option<usize>,
}

/// What a press in the list does.
enum Act {
    Choose(usize),
    Open(usize, Part, usize),
    Change,
    Out,
    Move(bool),
    TakeOver,
    Shared,
    Hold(Arc<str>),
}

/// Words over the width of `ui`, on as many lines as they take.
pub fn paragraph(ui: &mut Ui, text: &str, colour: Color32) -> Response {
    let galley = ui.painter().layout(text.to_string(), font(size::TEXT), colour, ui.available_width());
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), galley.size().y), Sense::hover());
    ui.painter().galley(rect.min, galley, colour);
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    response
}

impl Rules {
    /// Follows the font and the chosen entry. `automatic`: the app writes the entry.
    pub fn sync(&mut self, entry: &EntryKey, automatic: bool, cx: &mut PlaceCx<'_>) {
        if self.of.as_ref() != Some(entry) {
            self.of = Some(entry.clone());
            self.chosen = None;
            self.next = None;
            self.refused = None;
            self.caret = None;
            // A new rule goes with one to the next feature; one that is changed stays where it is.
            self.draft.take_if(|d| d.change.is_some() || entry.kind != EntryKind::Feature);
        }
        if let Some(draft) = self.draft.as_mut().filter(|d| d.change.is_none()) {
            draft.takes_over = automatic;
        }
        self.languages.sync(&cx.view.doc.font.features);
        self.endings.sync(&cx.view.doc);
        let changed = self.book.sync(entry, cx);
        if let Some((id, left)) = self.next.take() {
            if let Some((index, rule)) = self.book.find(cx, changed, |r| r.id == id) {
                self.chosen = Some(Chosen { index, rule, open: None });
                self.reveal = Some(index);
            } else if left > 0 {
                self.next = Some((id, left - 1));
            }
        } else if changed && let Some(chosen) = self.chosen.take() {
            let found = self.book.find(cx, true, |r| r.id == chosen.rule.id);
            self.chosen = found.map(|(index, rule)| Chosen { index, rule, open: chosen.open });
        }
    }

    /// Whether another pass is needed for what was asked for.
    pub fn waits(&self) -> bool {
        self.next.is_some() || self.book.waits() || self.wish > 0
    }

    pub fn choose(&mut self, index: usize) {
        if let Some(rule) = self.book.rule(index) {
            if self.chosen.as_ref().is_none_or(|c| c.rule.id != rule.id) {
                self.refused = None;
            }
            self.chosen = Some(Chosen { index, rule, open: None });
            self.reveal = Some(index);
        }
    }

    /// Chooses the rule whose code holds the byte `at` of `entry`.
    pub fn choose_at(&mut self, entry: &EntryKey, at: usize, cx: &mut PlaceCx<'_>) {
        let found = self.book.find(cx, true, |r| r.entry == *entry && r.range.0 <= at && at <= r.range.1);
        if let Some((index, rule)) = found
            && self.chosen.as_ref().is_none_or(|c| c.index != index)
        {
            self.chosen = Some(Chosen { index, rule, open: None });
            self.reveal = Some(index);
        }
    }

    /// The next or the previous rule.
    pub fn step(&mut self, by: isize) {
        let now = self.chosen.as_ref().map(|c| c.index);
        let to = now.map_or(Some(0), |i| i.checked_add_signed(by)).filter(|i| *i < self.book.total);
        if let Some(index) = to {
            self.choose(index);
        }
    }

    /// Starts a new rule.
    pub fn make(&mut self, to_left: bool, automatic: bool) {
        let mut draft = Draft::new(What::Form, false, to_left);
        draft.takes_over = automatic;
        self.start(draft);
    }

    fn start(&mut self, draft: Draft) {
        self.draft = Some(draft);
        self.held = (Part::Input, 0);
        self.wish = super::WISH;
        self.typing = false;
        self.refused = None;
        self.want = None;
        self.trials.forget();
    }

    /// Takes the chosen rule to be changed.
    pub fn change(&mut self, cx: &mut PlaceCx<'_>) {
        let Some(chosen) = self.chosen.as_ref().filter(|c| c.rule.stuck().is_none()) else { return };
        let draft = book::whole(cx, &chosen.rule.id).and_then(|rule| Draft::of(&cx.view.doc, &rule));
        match draft {
            Some(draft) => self.start(draft),
            None => self.refused = Some(Refused::Set),
        }
    }

    /// Leaves the rule that is made or changed as it is.
    pub fn cancel(&mut self) {
        self.draft = None;
        self.want = None;
        self.refused = None;
        self.trials.forget();
    }

    /// Takes the chosen rule out of the font.
    pub fn take_out(&mut self, cx: &mut PlaceCx<'_>) {
        if let Some(chosen) = self.chosen.as_ref().filter(|c| c.rule.is_rule() && !c.rule.generated) {
            cx.ask("rule out", "font.features.removeRules", json!({ "ids": [chosen.rule.id] }));
        }
    }

    /// Puts the chosen rule before the one above it, or behind the one below it.
    pub fn move_by(&mut self, earlier: bool, cx: &mut PlaceCx<'_>) {
        let Some((rule, other)) = self.beside(earlier) else { return };
        let side = if earlier { "above" } else { "below" };
        cx.ask("rule moved", "font.features.moveRule", json!({ "id": rule.id, side: other.id }));
    }

    /// The chosen rule and its neighbor, when the two can change places.
    fn beside(&mut self, earlier: bool) -> Option<(Rc<Rule>, Rc<Rule>)> {
        let chosen = self.chosen.as_ref().filter(|c| !c.rule.generated)?;
        let (rule, index) = (Rc::clone(&chosen.rule), chosen.index);
        let other = self.book.rule(if earlier { index.checked_sub(1)? } else { index.checked_add(1)? })?;
        rule.beside(&other).then_some((rule, other))
    }

    /// The reply to one of the commands above, or to the one that keeps a rule.
    pub fn answer(&mut self, tag: &str, out: &Result<Value, String>) {
        let reply = match out {
            Ok(reply) => reply,
            Err(message) => {
                self.refused = Some(Refused::Engine(message.clone()));
                return;
            }
        };
        self.refused = None;
        if tag == "rule out" {
            self.chosen = None;
            return;
        }
        if tag == "rule kept" {
            self.cancel();
        }
        if let Some(id) = reply.get("id").and_then(Value::as_str) {
            let warnings = warnings(reply);
            if self.warned.len() >= WARNED {
                self.warned.clear();
            }
            self.warned.remove(id);
            if !warnings.is_empty() {
                self.warned.insert(id.to_string(), warnings);
            }
            self.next = Some((id.to_string(), TRIES));
        }
    }

    /// What a text is set with to show the rule that is made, when it was tried.
    pub fn tried(&self, now: &Setting) -> Option<Setting> {
        self.trials.of(self.want.as_ref()?)?.setting(now)
    }

    /// The language the rule at hand is for.
    pub fn language(&self) -> Option<language::Language> {
        if let Some(draft) = &self.draft {
            return draft.language.clone();
        }
        let holds = &self.chosen.as_ref()?.rule.holds;
        Some((holds.script.clone()?, holds.languages.first().cloned().unwrap_or_default()))
    }

    /// Draws the rules in `room`.
    pub fn list(&mut self, ui: &mut Ui, room: Rect, cx: &mut PlaceCx<'_>, words: &RuleWords) {
        let Some(entry) = self.of.clone() else { return };
        let look = Look::of(ui);
        if self.book.total == 0 {
            let says = if entry.kind == EntryKind::Feature { words.empty.as_str() } else { words.empty_shared.as_str() };
            kit::part(ui, room, "no rules", Layout::top_down(Align::Min), |ui| {
                ui.add_space(gap::S);
                paragraph(ui, says, look.quiet);
            });
            return;
        }
        let mut act = None;
        kit::part(ui, room, "rules", Layout::top_down(Align::Min), |ui| {
            egui::ScrollArea::vertical().id_salt(("rules", &entry.name, entry.index)).auto_shrink([false, false]).show_viewport(ui, |ui, seen| {
                act = self.rows(ui, seen, cx, words);
            });
        });
        match act {
            Some(Act::Choose(index)) => self.choose(index),
            Some(Act::Open(index, part, at)) => self.open(index, part, at, cx),
            Some(Act::Change) => self.change(cx),
            Some(Act::Out) => self.take_out(cx),
            Some(Act::Move(earlier)) => self.move_by(earlier, cx),
            Some(Act::TakeOver) => {
                if let Some(chosen) = &self.chosen {
                    cx.run("font.features.setAutomatic", chosen.rule.entry.with(&[("automatic", json!(false))]));
                }
            }
            Some(Act::Shared) => {
                if let Some(chosen) = &self.chosen {
                    cx.edit(select_entries(std::slice::from_ref(&chosen.rule.entry)));
                }
            }
            Some(Act::Hold(name)) => cx.hold(&name),
            None => {}
        }
    }

    /// Opens a set of the rule at `index`, or closes it.
    fn open(&mut self, index: usize, part: Part, at: usize, cx: &mut PlaceCx<'_>) {
        let was = self.chosen.as_ref().filter(|c| c.index == index).and_then(|c| c.open.as_ref()).is_some_and(|(p, a, ..)| (*p, *a) == (part, at));
        self.choose(index);
        // The way to the row is only for keys and for rules one just made.
        self.reveal = None;
        let Some(chosen) = &mut self.chosen else { return };
        if was {
            return;
        }
        let set = book::whole(cx, &chosen.rule.id).and_then(|rule| rule.part(part).get(at).cloned());
        chosen.open = set.map(|set| (part, at, set.glyphs.into_iter().take(OPEN).collect(), set.count));
    }

    fn rows(&mut self, ui: &mut Ui, seen: Rect, cx: &mut PlaceCx<'_>, words: &RuleWords) -> Option<Act> {
        let (view, ink) = (cx.view.clone(), cx.ink);
        let total = self.book.total;
        let area = ui.max_rect();
        let held = self.chosen.as_ref().map(|c| c.index);
        let under = if held.is_some() { self.under } else { 0.0 };
        ui.set_height(total as f32 * ROW + under + gap::L);
        let top = |i: usize| area.top() + i as f32 * ROW + if held.is_some_and(|h| h < i) { under } else { 0.0 };
        if let Some(index) = self.reveal.take() {
            let high = ROW + if held == Some(index) { under } else { 0.0 };
            let row = Rect::from_min_size(pos2(area.left(), top(index)), vec2(1.0, high));
            if row.top() < area.top() + seen.top() || row.bottom() > area.top() + seen.bottom() {
                ui.scroll_to_rect_animation(row, None, egui::style::ScrollAnimation::none());
            }
        }
        let mut act = None;
        // What stands under the chosen row can hide some of the first rows this counts.
        let first = ((seen.top() - under).max(0.0) / ROW).floor() as usize;
        let mut measured = None;
        for index in first..total {
            let y = top(index);
            if y > area.top() + seen.bottom() {
                break;
            }
            let on = held == Some(index);
            let rect = Rect::from_min_size(pos2(area.left(), y), vec2(area.width(), ROW));
            let low = if on { rect.bottom() + under } else { rect.bottom() };
            if low < area.top() + seen.top() {
                continue;
            }
            let Some(rule) = self.book.rule(index) else { continue };
            act = self.row(ui, &rule, index, rect, on, &view, ink, words).or(act.take());
            if on {
                let room = Rect::from_min_max(pos2(rect.left() + gap::S, rect.bottom()), pos2(rect.right() - gap::S, f32::INFINITY));
                let mut child = ui.new_child(UiBuilder::new().max_rect(room).layout(Layout::top_down(Align::Min)).id_salt("chosen rule"));
                child.spacing_mut().item_spacing = egui::Vec2::ZERO;
                act = self.chosen_rule(&mut child, &rule, cx, words).or(act.take());
                measured = Some(child.min_rect().height() + gap::S);
            }
        }
        if let Some(high) = measured.filter(|h| h.is_finite() && (h - self.under).abs() > 0.5) {
            // What one can do with the rule comes into view with it.
            if high > self.under {
                self.reveal = held;
            }
            self.under = high;
            ui.ctx().request_repaint();
        }
        act
    }

    #[allow(clippy::too_many_arguments)]
    fn row(
        &self,
        ui: &mut Ui,
        rule: &Rule,
        index: usize,
        rect: Rect,
        on: bool,
        view: &crate::places::shared::store::View,
        ink: &crate::places::shared::ink::Ink,
        words: &RuleWords,
    ) -> Option<Act> {
        let look = Look::of(ui);
        let mut act = None;
        let name: String = rule.says().chars().take(NAMED).collect();
        let id = ui.scope_id().with(("rule", index));
        let response = press_on(ui, rect, id, &name, true, on);
        if on || response.hovered() {
            ui.painter().rect_filled(rect.shrink2(vec2(0.0, 1.0)), look.radius, if on { look.soft } else { look.hover });
        }
        kit::controls::focus_ring(ui, &response, rect, look);
        let note = self.where_it_holds(rule, words);
        let notes = if note.is_empty() { 0.0 } else { NOTE.min(rect.width() * 0.3) };
        let inside = Rect::from_min_max(pos2(rect.left() + gap::S, rect.top()), pos2(rect.right() - gap::S - notes, rect.bottom()));
        let zones: Vec<Zone> = picture::rule(ui, view, ink, rule, inside, words);
        if notes > 0.0 {
            let colour = if self.warned.contains_key(&rule.id) { look.warn } else { look.quiet };
            lay_line(ui, pos2(inside.right() + gap::S, rect.center().y), &note, font(size::SMALL), colour, notes - gap::S);
        }
        for zone in zones {
            let Some(set) = rule.part(zone.part).get(zone.at) else { continue };
            let set_response = press(ui, zone.rect, id.with((zone.part, zone.at)), &set.says(), true);
            if set_response.hovered() {
                ui.painter().hline(zone.rect.x_range(), zone.rect.bottom() - 1.0, look.rule());
            }
            if set_response.on_hover_text(set.says()).clicked() {
                act = Some(Act::Open(index, zone.part, zone.at));
            }
        }
        if act.is_none() && response.double_clicked() && on {
            act = Some(Act::Change);
        } else if act.is_none() && response.clicked() {
            act = Some(Act::Choose(index));
        }
        act
    }

    /// Where a rule holds, in a few words: its languages, the shared rules it belongs to, some weights only.
    fn where_it_holds(&self, rule: &Rule, words: &RuleWords) -> String {
        let holds = &rule.holds;
        let mut out: Vec<String> = Vec::new();
        if let Some(script) = &holds.script {
            let tags = if holds.languages.is_empty() { vec![String::new()] } else { holds.languages.clone() };
            let names: Vec<String> =
                tags.into_iter().map(|language| language::name(words, &(script.clone(), language), &self.languages.list)).collect();
            out.push(fill(words.only_for.as_str(), "language", &names.join(", ")));
        }
        if holds.condition.is_some() {
            out.push(words.with_condition.as_str().to_string());
        }
        if !holds.flags.is_empty() && holds.flags != "0" {
            out.push(words.with_flags.as_str().to_string());
        }
        if let Some(lookup) = &holds.lookup {
            out.push(fill(words.in_lookup.as_str(), "name", lookup));
        }
        out.join(", ")
    }

    /// What stands under the chosen rule: the letters of an open set, warnings, why it can't be changed, what one can do.
    fn chosen_rule(&mut self, ui: &mut Ui, rule: &Rule, cx: &mut PlaceCx<'_>, words: &RuleWords) -> Option<Act> {
        let look = Look::of(ui);
        let mut act = None;
        ui.add_space(gap::XS);
        if let Some((part, at, letters, count)) = self.chosen.as_ref().and_then(|c| c.open.as_ref()) {
            let class = rule.part(*part).get(*at).and_then(|s| s.class.clone());
            if let Some(class) = class {
                paragraph(ui, &format!("@{class}  {count}"), look.quiet);
            }
            let chips: Vec<Chip> = letters.iter().map(|n| Chip { name: Arc::clone(n), tip: n.to_string(), ..Chip::default() }).collect();
            let more = count.saturating_sub(letters.len());
            let picked = kit::chips(ui, "letters of the set", &cx.view, cx.ink, &chips, CHIP, |ui| {
                if more > 0 {
                    let rect = ui.allocate_space(vec2(48.0, CHIP)).1;
                    say(ui, rect.left_center(), Align2::LEFT_CENTER, &format!("+{more}"), font(size::SMALL), look.quiet);
                }
            });
            act = picked.map(Act::Hold);
            ui.add_space(gap::S);
        }
        for warning in self.warned.get(&rule.id).into_iter().flatten() {
            paragraph(ui, &fill(words.warning.as_str(), "why", warning), look.warn);
            ui.add_space(gap::XS);
        }
        let stuck = rule.stuck();
        if let Some(refused) = &self.refused {
            paragraph(ui, &says_refused(refused, words), look.bad);
            ui.add_space(gap::XS);
        } else if rule.generated {
            paragraph(ui, words.generated.as_str(), look.quiet);
            ui.add_space(gap::XS);
        } else if let Some(why) = stuck {
            paragraph(ui, words.stuck(why), look.quiet);
            ui.add_space(gap::XS);
        }
        let shared = self.of.as_ref().is_some_and(|of| *of != rule.entry);
        let (up, down) = (self.beside(true).is_some(), self.beside(false).is_some());
        ui.allocate_ui_with_layout(vec2(ui.available_width(), size::control() + 2.0), Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = gap::S;
            if rule.generated && kit::button(ui, words.take_over.as_str(), false, true).clicked() {
                act = Some(Act::TakeOver);
            }
            if stuck.is_none() && kit::button(ui, words.change.as_str(), false, true).clicked() {
                act = Some(Act::Change);
            }
            if rule.is_rule() && !rule.generated {
                if kit::button(ui, words.take_out.as_str(), false, true).clicked() {
                    act = Some(Act::Out);
                }
                for (earlier, name, can) in [(true, &words.earlier, up), (false, &words.later, down)] {
                    let response = kit::button(ui, name.as_str(), false, can);
                    if response.on_hover_text(words.order_tip.as_str()).clicked() {
                        act = Some(Act::Move(earlier));
                    }
                }
            }
            if shared && kit::button(ui, words.open_shared.as_str(), false, true).clicked() {
                act = Some(Act::Shared);
            }
        });
        act
    }
}

pub fn says_refused(refused: &Refused, words: &RuleWords) -> String {
    match refused {
        Refused::Engine(message) => words.refusal(message),
        Refused::Set => words.stuck_set.as_str().to_string(),
    }
}
