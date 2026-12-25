//! The rules of the chosen feature (card F3): a row each, with what the rule does, the glyphs it takes and those it gives.
//! The glyphs of a rule one wrote stand in fields: a press on one edits the rule. Only the rows in view are drawn, and
//! only their pages are read ([`book`]).

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft_ext::ui::runtime::clicks;
use egui::{Align, Align2, Color32, Layout, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, WidgetInfo, pos2, vec2};
use glyphcraft_model::Features;
use serde_json::{Value, json};

use super::book::{self, Book, Does, Part, Rule};
use super::draft::{Draft, Endings, What};
use super::fill;
use super::language::{self, Languages};
use super::picture::With;
use super::trial::{Trials, Want, warnings};
use super::words::RuleWords;
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::places::follow::Then;
use crate::places::kit::panel::{Button, IconButton, MenuRow, context_menu};
use crate::places::kit::{self, Chip, Icon, Way, icon, lay_line, press, press_on, say, way};
use crate::places::proof::set::Setting;
use crate::places::shared::letters::Letters;
use crate::places::shared::order::Order;
use crate::places::tokens::{Look, font, part, size};
use crate::places::{PlaceCx, edit, marks};
use crate::shell::font_info_tabs::{EntryKey, EntryKind, select_entries};

/// The height of a rule, the room of what it does, the height of a field with its glyphs, and what follows the last rule.
const ROW: f32 = 40.0;
const KIND: f32 = 150.0;
const FIELD: f32 = 36.0;
const FOOT: f32 = 44.0;
/// The room at the end of a row for where the rule holds.
const NOTE: f32 = 170.0;
/// Glyphs of a set that is open, and their size.
const OPEN: usize = 240;
const CHIP: f32 = 30.0;
/// Longest name of a row, in characters, and most rules whose warnings are kept.
const NAMED: usize = 200;
const WARNED: usize = 500;
/// Most open rules kept for the fonts behind the one in front.
const ASIDE: usize = 32;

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

/// A rule that was being made or changed as its font went behind another one.
struct Aside {
    doc: u64,
    /// The entry it was for.
    of: EntryKey,
    draft: Draft,
    held: (Part, usize),
}

impl Aside {
    /// Its entry in the font as it is now; `None` when the entry is gone or has another name.
    fn home(&self, features: &Features) -> Option<EntryKey> {
        self.of.resolve(features).filter(|key| key.name == self.of.name)
    }

    /// Whether it comes back while `entry` shows: its own, or any feature once its own is gone.
    fn comes_with(&self, entry: &EntryKey, features: &Features) -> bool {
        self.home(features).map_or(entry.kind == EntryKind::Feature, |home| home == *entry)
    }
}

/// What the rules part of Features remembers.
#[derive(Default)]
pub struct Rules {
    /// The entry whose rules show, and whether the app writes it.
    of: Option<EntryKey>,
    automatic: bool,
    /// It is no entry, but a feature that stands in a file or in shared code.
    filed: bool,
    /// One asked for the shared code that holds the rule at hand.
    pub leaves: bool,
    pub book: Book,
    pub languages: Languages,
    pub endings: Endings,
    pub chosen: Option<Chosen>,
    /// The row to bring into view.
    reveal: Option<usize>,
    /// The height of what stands under the chosen row.
    under: f32,
    /// What the engine warned of, by rule, and what the rules show now.
    warned: HashMap<String, Warned>,
    now: Option<Made>,
    pub refused: Option<Refused>,
    /// The rule that is made or changed.
    pub draft: Option<Draft>,
    /// Those that wait for their font and their entry, the latest last.
    aside: Vec<Aside>,
    /// The font in front, once the entry of its waiting rule was asked for ([`Rules::goes_to`]).
    asked: Option<u64>,
    /// The slot that letters go to, and for how many passes it wants the keyboard.
    pub held: (Part, usize),
    pub wish: u8,
    /// The slot had the keyboard in the last pass.
    pub typing: bool,
    pub letters: Letters,
    pub trials: Trials,
    pub want: Option<Want>,
    /// The code shows in the place of the rules.
    pub code: bool,
    /// The caret in the code as it was seen last.
    pub caret: Option<usize>,
}

/// What a warning was made from: the document, its features and its letters.
type Made = (u64, Arc<Features>, Rc<Order>);

/// What the engine warned of a rule.
struct Warned {
    /// What they are about, which they are shown with only; `None` until the rule has been read.
    of: Option<Made>,
    lines: Vec<String>,
}

/// What a press in the list does.
enum Act {
    Choose(usize),
    Open(usize, Part, usize),
    /// A row of the menu of the rule at a place, or a button with the same name.
    Do(usize, &'static str),
    Hold(Arc<str>),
    Make,
    Go(&'static str, Value),
}

/// How a row stands: it is chosen, and the rule can go up and down.
#[derive(Clone, Copy, Default)]
struct Stands {
    on: bool,
    up: bool,
    down: bool,
}

/// Words over the width of `ui`, on as many lines as they take.
pub fn paragraph(ui: &mut Ui, text: &str, colour: Color32) -> Response {
    let galley = kit::lay_lines(ui.painter(), text, font(part::TEXT), colour, ui.available_width());
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), galley.size().y), Sense::hover());
    let at = Way::of(rect).rect(Rect::from_min_size(rect.min, galley.size())).min;
    ui.painter().galley(at, galley, colour);
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    response
}

impl Rules {
    /// Follows the font and the chosen entry. `automatic`: the app writes the entry. `filed`: it is no entry, but a feature
    /// of that name in a file or in shared code, and this counts the readings of the included files.
    pub fn sync(&mut self, entry: &EntryKey, automatic: bool, filed: Option<u64>, cx: &mut PlaceCx<'_>) {
        if self.of.as_ref() != Some(entry) || self.filed != filed.is_some() {
            self.filed = filed.is_some();
            self.of = Some(entry.clone());
            self.chosen = None;
            self.refused = None;
            self.caret = None;
            // A new rule goes with one to the next feature. A change stays: a pick of another feature leaves it
            // ([`Rules::leave_for`]), another font in front or an undo does not.
            self.draft.take_if(|d| d.change.is_none() && entry.kind != EntryKind::Feature);
        }
        let back = self.take_back(entry, cx.view.doc.id, &cx.view.doc.font.features);
        if let Some(draft) = self.draft.as_mut().filter(|d| d.change.is_none()) {
            draft.takes_over = automatic;
        }
        self.automatic = automatic;
        let doc = &cx.view.doc;
        self.now = Some((doc.id, Arc::clone(&doc.font.features), Rc::clone(&doc.order)));
        self.languages.sync(&cx.view.doc.font.features);
        self.endings.sync(&cx.view.doc);
        let changed = self.book.sync(entry, filed, cx);
        if changed && let Some(chosen) = self.chosen.take() {
            let found = self.book.find(cx, true, |r| r.id == chosen.rule.id);
            self.chosen = found.map(|(index, rule)| {
                let open = chosen.open.as_ref().and_then(|(part, at, ..)| opened(cx, &rule, *part, *at));
                Chosen { index, rule, open }
            });
        }
        if changed || back {
            self.follow(cx);
        }
    }

    /// Brings back the rule that was at hand as the font `doc` went behind another one, once its entry shows.
    fn take_back(&mut self, entry: &EntryKey, doc: u64, features: &Features) -> bool {
        // A feature in a file or in shared code has no rules to change.
        if self.draft.is_some() || self.filed {
            return false;
        }
        let Some(at) = self.aside.iter().rposition(|aside| aside.doc == doc && aside.comes_with(entry, features)) else { return false };
        let aside = self.aside.remove(at);
        (self.draft, self.held) = (Some(aside.draft), aside.held);
        self.typing = false;
        self.refused = None;
        self.want = None;
        self.trials.forget();
        true
    }

    /// The entry to show for the latest rule that waits for the font `doc`, which is in front. Said once each time the font
    /// comes to the front; `None` where no rule waits, one is open or its entry is gone.
    pub fn goes_to(&mut self, doc: u64, features: &Features) -> Option<EntryKey> {
        if self.asked.replace(doc) == Some(doc) || self.draft.is_some() {
            return None;
        }
        self.aside.iter().rfind(|aside| aside.doc == doc)?.home(features)
    }

    /// Forgets the rules that wait for a font that is not `open` any more.
    pub fn only_open(&mut self, open: impl Fn(u64) -> bool) {
        self.aside.retain(|aside| open(aside.doc));
    }

    /// Leaves a rule that is being changed, as one picks the entry `key`.
    pub fn leave_for(&mut self, key: &EntryKey) {
        if self.of.as_ref() != Some(key) && self.draft.as_ref().is_some_and(|draft| draft.change.is_some()) {
            self.cancel();
        }
    }

    /// Brings a rule that is being changed to the rule as the font has it now. While the font in front has no rule at its
    /// id, or is another one, what was typed stays and is not to be kept.
    fn follow(&mut self, cx: &mut PlaceCx<'_>) {
        let Some(change) = self.draft.as_ref().and_then(|draft| draft.change.as_ref()) else { return };
        // Tried again in the next pass, from the draft as it is then.
        self.want = None;
        if change.doc != cx.view.doc.id {
            return;
        }
        let id = change.id.clone();
        // Looked for in the whole font: the entry that shows can be another. A rule one changes is in no included file.
        let now = book::by_id(cx, &id, false).and_then(|rule| Draft::of(&cx.view.doc, &rule));
        let Some(draft) = &mut self.draft else { return };
        match now {
            Some(now) => draft.follow(now),
            None => draft.change.iter_mut().for_each(|change| change.gone = true),
        }
    }

    /// Ties the warnings of `rule` that have none yet to what the rules show now.
    fn warned_of(&mut self, rule: &Rule) {
        if let Some(warned) = self.warned.get_mut(&rule.id)
            && warned.of.is_none()
        {
            warned.of = self.now.clone();
        }
    }

    /// What was warned of `rule` while all it was made from is the same.
    fn warnings_of(&self, rule: &Rule) -> &[String] {
        let same = |of: &Made| self.now.as_ref().is_some_and(|now| of.0 == now.0 && Arc::ptr_eq(&of.1, &now.1) && Rc::ptr_eq(&of.2, &now.2));
        let warned = self.warned.get(&rule.id).filter(|w| w.of.as_ref().is_none_or(same));
        warned.map(|w| w.lines.as_slice()).unwrap_or_default()
    }

    /// Whether another pass is needed for what was asked for.
    pub fn waits(&self) -> bool {
        self.book.waits() || self.wish > 0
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

    /// Chooses the rule `id`, which a command just wrote. Nothing is chosen when it is not among the rules that show.
    pub fn choose_made(&mut self, id: &str, cx: &mut PlaceCx<'_>) {
        // An id goes by the place among the rules: the rule that was chosen may have given its own to a neighbor.
        self.chosen = None;
        if let Some((index, rule)) = self.book.find(cx, true, |r| r.id == id) {
            self.warned_of(&rule);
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
        let draft = book::whole(cx, &chosen.rule).and_then(|rule| Draft::of(&cx.view.doc, &rule));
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

    /// Another font is in front, which may have the same entry with the same rules. A rule that is made or changed waits for its
    /// own font.
    pub fn another_font(&mut self) {
        if let (Some(draft), Some((doc, ..)), Some(of)) = (self.draft.take(), &self.now, self.of.take()) {
            if self.aside.len() >= ASIDE {
                self.aside.remove(0);
            }
            self.aside.push(Aside { doc: *doc, of, draft, held: self.held });
        }
        self.asked = None;
        self.cancel();
        self.warned.clear();
        (self.of, self.chosen, self.now, self.caret) = (None, None, None, None);
        self.wish = 0;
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
        let command = CommandRef::with_params("font.features.moveRule", json!({ "id": rule.id, side: other.id }));
        cx.run_then("rule moved", command, Then::Rule);
    }

    /// Makes the rules that change the letters of the chosen exception keep to it.
    fn mend(&self, cx: &mut PlaceCx<'_>) {
        if let Some(rule) = self.chosen.as_ref().map(|c| &c.rule).filter(|r| r.idle == Some(true)) {
            let command = CommandRef::with_params("font.features.holdException", json!({ "id": rule.id, "takeOver": rule.generated }));
            cx.run_then("rule mended", command, Then::Rule);
        }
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
        // What an exception does not reach can be another rule after any change.
        self.warned.retain(|_, warned| {
            warned.lines.retain(|w| !of_exception(w));
            !warned.lines.is_empty()
        });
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
                self.warned.insert(id.to_string(), Warned { of: None, lines: warnings });
            }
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
        let mut act = None;
        kit::part(ui, room, "rules", Layout::top_down(Align::Min), |ui| {
            kit::bare_scroll(ui);
            egui::ScrollArea::vertical().id_salt(("rules", &entry.name, entry.index)).auto_shrink([false, false]).show_viewport(ui, |ui, seen| {
                act = self.rows(ui, seen, &entry, cx, words);
            });
        });
        match act {
            Some(Act::Choose(index)) => self.choose(index),
            Some(Act::Open(index, part, at)) => self.open(index, part, at, cx),
            Some(Act::Do(index, what)) => {
                if self.chosen.as_ref().is_none_or(|c| c.index != index) {
                    self.choose(index);
                }
                self.carry_out(what, cx);
            }
            Some(Act::Hold(name)) => cx.hold(&name),
            Some(Act::Make) => self.make(super::to_left(cx), self.automatic),
            Some(Act::Go(place, at)) => cx.go(place, at),
            None => {}
        }
    }

    /// Does `what`, a row of the menu, with the chosen rule.
    fn carry_out(&mut self, what: &str, cx: &mut PlaceCx<'_>) {
        match what {
            "edit" => self.change(cx),
            "up" => self.move_by(true, cx),
            "down" => self.move_by(false, cx),
            "delete" => self.take_out(cx),
            "code" => self.code = true,
            "mend" => self.mend(cx),
            "hand" => {
                if let Some(chosen) = &self.chosen {
                    cx.run("font.features.setAutomatic", chosen.rule.entry.with(&[("automatic", json!(false))]));
                }
            }
            "shared" => {
                if let Some(chosen) = &self.chosen {
                    cx.edit(select_entries(std::slice::from_ref(&chosen.rule.entry)));
                    self.leaves = true;
                }
            }
            _ => {}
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
        chosen.open = opened(cx, &chosen.rule, part, at);
    }

    fn rows(&mut self, ui: &mut Ui, seen: Rect, entry: &EntryKey, cx: &mut PlaceCx<'_>, words: &RuleWords) -> Option<Act> {
        let (view, ink) = (cx.view.clone(), cx.ink);
        let with = With { view: &view, ink, words };
        let total = self.book.total;
        let area = ui.max_rect();
        let held = self.chosen.as_ref().map(|c| c.index);
        let (up, down) = (self.beside(true).is_some(), self.beside(false).is_some());
        let under = if held.is_some() { self.under } else { 0.0 };
        ui.set_height(total as f32 * ROW + under + FOOT);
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
            let stands = if on { Stands { on, up, down } } else { Stands::default() };
            act = self.row(ui, (&*rule, index), rect, stands, with, entry).or(act.take());
            if on {
                let room = Rect::from_min_max(pos2(rect.left() + part::L, rect.bottom()), pos2(rect.right() - part::L, f32::INFINITY));
                let mut child =
                    ui.new_child(UiBuilder::new().max_rect(room).layout(way::layout(Layout::top_down(Align::Min))).id_salt("chosen rule"));
                child.spacing_mut().item_spacing = Vec2::ZERO;
                act = self.chosen_rule(&mut child, &rule, cx, words).or(act.take());
                let high = child.min_rect().height();
                measured = Some(if high > 0.0 { high + part::M } else { 0.0 });
            }
        }
        if let Some(high) = measured.filter(|h| h.is_finite() && (h - self.under).abs() > 0.5) {
            // What is said of the rule comes into view with it.
            if high > self.under {
                self.reveal = held;
            }
            self.under = high;
            ui.ctx().request_repaint();
        }
        self.after_rows(ui, entry, (Way::of(area), pos2(area.left() + part::L, top(total) + part::M)), words).or(act)
    }

    /// What stands under the last rule: the button that adds one, or the way to where the app takes them from.
    fn after_rows(&self, ui: &mut Ui, entry: &EntryKey, (way, at): (Way, egui::Pos2), words: &RuleWords) -> Option<Act> {
        if self.filed {
            let refused = self.book.beyond.refused.as_deref().map(|message| words.refusal(message, &Tongue::of(ui)));
            let (says, colour) = match &refused {
                Some(refused) => (refused.as_str(), Look::of(ui).bad),
                None if self.book.total == 0 => (words.empty_shared.as_str(), Look::of(ui).quiet),
                None => return None,
            };
            let room = Rect::from_min_size(at, vec2((ui.max_rect().right() - at.x - part::L).max(40.0), FOOT));
            paragraph(&mut ui.new_child(UiBuilder::new().max_rect(way.rect(room))), says, colour);
            return None;
        }
        let (button, act) = if self.automatic {
            match entry.name.as_str() {
                "kern" => (Button::new(words.go_kerning.as_str()), Act::Go(edit::DEF.id, json!({ "tool": "kern" }))),
                "mark" | "mkmk" => (Button::new(words.go_marks.as_str()), Act::Go(marks::DEF.id, Value::Null)),
                _ => return None,
            }
        } else if entry.kind == EntryKind::Feature {
            (Button::new(words.make.as_str()).icon(Icon::Plus).key("N"), Act::Make)
        } else {
            if self.book.total == 0 {
                let at = way.rect(Rect::from_min_size(at + vec2(0.0, part::L), vec2(200.0, 0.0))).left_center();
                lay_line(ui, at, words.empty_shared.as_str(), font(part::TEXT), Look::of(ui).quiet, 200.0);
            }
            return None;
        };
        let rect = way.rect(Rect::from_min_size(at, vec2(button.width(ui), part::field())));
        button.show(ui, rect).clicked().then_some(act)
    }

    fn row(&self, ui: &mut Ui, (rule, index): (&Rule, usize), rect: Rect, stands: Stands, with: With<'_>, entry: &EntryKey) -> Option<Act> {
        let (look, words) = (Look::of(ui), with.words);
        let mut act = None;
        let name: String = rule.says().chars().take(NAMED).collect();
        let id = ui.scope_id().with(("rule", index));
        let response = press_on(ui, rect, id, &name, true, stands.on);
        if stands.on || response.hovered() {
            ui.painter().rect_filled(rect, 0.0, if stands.on { look.soft } else { look.hover });
        }
        kit::controls::focus_ring(ui, &response, rect.shrink(2.0), look);
        let mut pressed = response.clone();

        let (way, y) = (Way::of(rect), rect.center().y);
        let line = |x: f32, wide: f32| way.rect(Rect::from_min_size(pos2(x, y), vec2(wide, 0.0))).left_center();
        let left = rect.left() + part::L;
        let mut right = rect.right() - part::L;
        lay_line(ui, line(left, KIND - part::M), words.does(rule, &entry.name), font(part::TEXT), look.quiet, KIND - part::M);
        let own = rule.is_rule() && !rule.generated;
        if own {
            let at = Rect::from_center_size(pos2(right - part::slot() / 2.0, y), Vec2::splat(part::slot()));
            let out = ui
                .push_id(index, |ui| IconButton::new(Icon::Trash, words.take_out.as_str()).key("Del").quiet().show(ui, way.rect(at)).clicked())
                .inner;
            if out {
                act = Some(Act::Do(index, "delete"));
            }
            right = at.left() - part::M;
        }
        let note = self.where_it_holds(rule, words, &Tongue::of(ui));
        if !note.is_empty() {
            let wide = NOTE.min(rect.width() * 0.25);
            let colour = if rule.idle == Some(true) || !self.warnings_of(rule).is_empty() { look.warn } else { look.quiet };
            lay_line(ui, line(right - wide, wide), &note, font(part::TEXT), colour, wide);
            right -= wide + part::M;
        }

        let room = way.rect(Rect::from_min_max(pos2((left + KIND).min(right), rect.top()), pos2(right, rect.bottom())));
        // A rule is a sentence: what it takes stands where one begins to read. The glyphs on each side keep their order.
        let way = Way::of(room);
        let zones = if own && rule.stuck().is_none() {
            let wide = ((room.width() - part::slot()) / 2.0).max(0.0);
            let from = Rect::from_min_size(pos2(room.left(), y - FIELD / 2.0), vec2(wide, FIELD));
            let to = from.translate(vec2(wide + part::slot(), 0.0));
            let between = way.pos(pos2(from.right() + part::slot() / 2.0, y));
            let [from, to] = [from, to].map(|at| way.rect(at));
            for (nth, at) in [from, to].into_iter().enumerate() {
                let field = press(ui, at, id.with(("field", nth)), &kit::named(ui, words.change.as_str(), &name), true);
                let edge = Stroke::new(1.0, if field.hovered() { look.track } else { look.edge });
                ui.painter().rect(at, look.radius_chip, look.paper, edge, StrokeKind::Inside);
                if field.clicked() {
                    act = Some(Act::Do(index, "edit"));
                }
                pressed = pressed.union(field);
            }
            arrow(ui, between, look);
            let inside = vec2(part::M, 1.0);
            let mut zones = with.takes(ui, rule, from.shrink2(inside)).1;
            zones.extend(with.gives(ui, rule, to.shrink2(inside)));
            zones
        } else {
            let (end, mut zones) = with.takes(ui, rule, room);
            let mut x = way.x(end);
            if !matches!(rule.does, Does::Not | Does::Moves | Does::Code | Does::Runs) {
                arrow(ui, way.pos(pos2(x + size::icon() / 2.0, y)), look);
                x += size::icon() + part::L;
            }
            zones.extend(with.gives(ui, rule, way.rect(Rect::from_min_max(pos2(x.min(room.right()), room.top()), room.max))));
            zones
        };
        for zone in zones {
            let Some(set) = rule.part(zone.part).get(zone.at) else { continue };
            let set_response = press(ui, zone.rect, id.with((zone.part, zone.at)), &set.says(), true);
            if set_response.hovered() {
                ui.painter().hline(zone.rect.x_range(), zone.rect.bottom() - 4.0, look.rule());
            }
            pressed = pressed.union(set_response.clone());
            if set_response.on_hover_text(set.says()).clicked() {
                act = Some(Act::Open(index, zone.part, zone.at));
            }
        }

        let shared = self.of.as_ref().is_some_and(|of| *of != rule.entry);
        let mut menu = vec![
            MenuRow::new("edit", words.change.as_str()).key("Enter").off(rule.stuck().is_some()),
            MenuRow::new("up", words.earlier.as_str()).key("Alt ↑").off(!stands.up),
            MenuRow::new("down", words.later.as_str()).key("Alt ↓").off(!stands.down),
            MenuRow::new("code", words.show_code.as_str()),
        ];
        if rule.idle == Some(true) {
            menu.push(MenuRow::new("mend", words.mend.as_str()));
        }
        if shared {
            menu.push(MenuRow::new("shared", words.open_shared.as_str()));
        }
        if rule.generated {
            menu.push(MenuRow::new("hand", words.take_over.as_str()));
        }
        menu.extend([MenuRow::Line, MenuRow::new("delete", words.take_out.as_str()).key("Del").off(!own)]);
        if let Some(what) = context_menu(ui, &pressed, words.menu.as_str(), &menu) {
            act = Some(Act::Do(index, what));
        } else if act.is_none() && clicks::twice(&response) {
            act = Some(Act::Do(index, "edit"));
        } else if act.is_none() && (response.clicked() || (pressed.secondary_clicked() && !stands.on)) {
            act = Some(Act::Choose(index));
        }
        act
    }

    /// Where a rule holds, in a few words: nowhere, its languages, the shared rules it belongs to, some weights only.
    fn where_it_holds(&self, rule: &Rule, words: &RuleWords, t: &Tongue) -> String {
        let holds = &rule.holds;
        let mut out: Vec<String> = Vec::new();
        if rule.idle.is_some() {
            out.push(words.no_effect.as_str().to_string());
        }
        if let Some(script) = &holds.script {
            let tags = if holds.languages.is_empty() { vec![String::new()] } else { holds.languages.clone() };
            let names: Vec<String> =
                tags.into_iter().map(|language| language::name_in(t, words, &(script.clone(), language), &self.languages.list)).collect();
            out.push(names.join(", "));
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

    /// What stands under the chosen rule: the glyphs of an open set, warnings, why it can't be changed.
    fn chosen_rule(&mut self, ui: &mut Ui, rule: &Rule, cx: &mut PlaceCx<'_>, words: &RuleWords) -> Option<Act> {
        let look = Look::of(ui);
        let mut act = None;
        if let Some((part, at, letters, count)) = self.chosen.as_ref().and_then(|c| c.open.as_ref()) {
            ui.add_space(part::XS);
            let class = rule.part(*part).get(*at).and_then(|s| s.class.clone());
            if let Some(class) = class {
                paragraph(ui, &format!("@{class}  {count}"), look.quiet);
            }
            let chips: Vec<Chip> = letters.iter().map(|n| Chip { name: Arc::clone(n), tip: n.to_string(), ..Chip::default() }).collect();
            let more = count.saturating_sub(letters.len());
            let picked = kit::chips(ui, "letters of the set", &cx.view, cx.ink, &chips, CHIP, |ui| {
                if more > 0 {
                    let rect = ui.allocate_space(vec2(48.0, CHIP)).1;
                    let (way, says) = (Way::of(rect), format!("+{more}"));
                    say(ui, way.pos(rect.left_center()), way.anchor(Align2::LEFT_CENTER), &says, font(part::OVER_LIST), look.quiet);
                }
            });
            act = picked.map(Act::Hold);
        }
        let warned = self.warnings_of(rule);
        for warning in warned {
            ui.add_space(part::XS);
            paragraph(ui, &plain_text::refusal(&cx.app.tongue, warning, None), look.warn);
        }
        if let Some(mends) = rule.idle {
            // A warning that names the rules says it already.
            if !warned.iter().any(|w| of_exception(w)) {
                ui.add_space(part::XS);
                let (says, colour) = if mends { (&words.idle_mend, look.warn) } else { (&words.idle, look.quiet) };
                paragraph(ui, says.as_str(), colour);
            }
            if mends {
                ui.add_space(part::XS);
                let button = Button::new(words.mend.as_str());
                let rect = ui.allocate_space(vec2(button.width(ui).min(ui.available_width().max(40.0)), part::field())).1;
                if button.show(ui, rect).clicked() {
                    act = self.chosen.as_ref().map(|c| Act::Do(c.index, "mend"));
                }
                if rule.generated {
                    ui.add_space(part::XS);
                    paragraph(ui, words.generated.as_str(), look.quiet);
                }
            }
        }
        if let Some(refused) = &self.refused {
            ui.add_space(part::XS);
            paragraph(ui, &says_refused(refused, words, &cx.app.tongue), look.bad);
        } else if !rule.generated && rule.stuck().is_some() {
            ui.add_space(part::XS);
            let says = if rule.included { &words.stuck_file } else { &words.stuck };
            paragraph(ui, says.as_str(), look.quiet);
        }
        act
    }
}

/// The set at `at` of `part` of `rule`, as an open set shows it.
fn opened(cx: &mut PlaceCx<'_>, rule: &Rule, part: Part, at: usize) -> Option<(Part, usize, Vec<Arc<str>>, usize)> {
    let set = book::whole(cx, rule).and_then(|rule| rule.part(part).get(at).cloned())?;
    Some((part, at, set.glyphs.into_iter().take(OPEN).collect(), set.count))
}

/// Whether a warning of the engine is about what an exception does not reach.
fn of_exception(warning: &str) -> bool {
    warning.starts_with("the exception `")
}

/// The sign between what a rule takes and what it gives.
fn arrow(ui: &Ui, at: egui::Pos2, look: &Look) {
    icon::paint(ui.painter(), Rect::from_center_size(at, Vec2::splat(size::icon())), Icon::Becomes, size::icon(), look.icon);
}

pub fn says_refused(refused: &Refused, words: &RuleWords, t: &Tongue) -> String {
    match refused {
        Refused::Engine(message) => words.refusal(message, t),
        Refused::Set => words.stuck_set.as_str().to_string(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::places::shared::doc::Doc;

    #[test]
    fn a_warning_is_shown_with_what_it_was_made_from() {
        let v = json!({"id": "feature:liga:0", "entry": {"kind": "feature", "name": "liga", "index": 0}, "kind": "ligature", "range": [0, 1], "text": "sub f i by f_i;"});
        let rule = Rule::read(&v).unwrap();
        let doc = Doc::read(&mut crate::places::testing::font(), None).unwrap();
        let made: Made = (doc.id, Arc::clone(&doc.font.features), Rc::clone(&doc.order));
        let mut rules = Rules { now: Some(made.clone()), ..Rules::default() };
        rules.answer("rule kept", &Ok(json!({"id": "feature:liga:0", "warnings": ["no such letter"]})));
        rules.warned_of(&rule);
        // Another font in front, other features, and back.
        let others = [(doc.id + 1, Arc::clone(&made.1), Rc::clone(&made.2)), (doc.id, Arc::new(Features::default()), Rc::clone(&made.2))];
        for (now, warned) in others.map(|now| (now, 0)).into_iter().chain([(made, 1)]) {
            rules.now = Some(now);
            assert_eq!(rules.warnings_of(&rule).len(), warned);
        }
    }
}
