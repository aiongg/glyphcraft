//! A rule made from the held letter: what it does, its letters, the forms the font offers, the feature it goes into. It
//! is tried on a copy of the font and shows in the second of two lines until one keeps it.
//!
//! The rule, its trial and the command that keeps it are those of the place Features ([`Draft`], [`Trials`]).

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use craft::ui::contract::Entry as Choice;
use craft::ui::runtime::env::Env;
use egui::{Align, Key, Layout, Rect, Sense, Ui, Vec2, WidgetInfo, pos2, vec2};
use glyphcraft_textlayout::Item;

use super::list::{twice, typed, words_with};
use super::{EditFeaturesWords, Hand, KEPT, fill};
use crate::places::PlaceCx;
use crate::places::edit::Canvas;
use crate::places::edit::texts::{Offer, Trial};
use crate::places::features::book::Part;
use crate::places::features::draft::{Draft, Endings, Lack, Slot, What};
use crate::places::features::language::{self, Languages};
use crate::places::features::maker::formed;
use crate::places::features::picture::Pen;
use crate::places::features::rules::paragraph;
use crate::places::features::trial::{Trials, Want};
use crate::places::features::words::{KINDS, RuleWords};
use crate::places::kit::{self, Chip, Icon, lay_line};
use crate::places::proof::effects;
use crate::places::proof::set::Setting;
use crate::places::shared::doc::Doc;
use crate::places::shared::order::Flow;
use crate::places::shared::words::Words;
use crate::places::tokens::{Look, bold, font, gap, size};

/// Who offers the two lines.
pub const BY: &str = "rule";
/// The heights of a slot: its caption, its field, its letters; and the letters there and in an offer.
const CAPTION: f32 = 18.0;
const FIELD: f32 = 30.0;
const PICTURE: f32 = 36.0;
const LETTERS: f32 = 26.0;
const CHIP: f32 = 30.0;
/// Letters drawn of a slot, and languages listed.
const FEW: usize = 4;
const LANGUAGES: usize = 80;
/// How many passes a slot is given the keyboard for.
const WISH: u8 = 6;
/// Most numbered sets a font can have.
const SETS: usize = 20;

/// How far the rule is.
enum State {
    Lacks(String),
    Trying,
    Works(Vec<String>),
    Refused(String),
}

/// A rule that is being made.
pub struct Make {
    pub doc: u64,
    draft: Draft,
    pub tag: String,
    /// The feature was chosen; until then it goes by what the rule does.
    chosen: bool,
    /// The feature the name of the taken form tells.
    told: Option<String>,
    endings: Endings,
    trials: Trials,
    pub refused: Option<String>,
    /// The letters and the feature of the lines offered last.
    offered: Option<(Vec<Item>, String)>,
    /// A slot had the keyboard in the last pass.
    typing: bool,
    /// The slot that is to have the keyboard, and for how many passes more.
    wish: Option<((Part, usize), u8)>,
}

impl Make {
    /// A rule that gives the letter `name` another form.
    pub fn of(doc: &Doc, name: &Arc<str>) -> Make {
        let mut draft = Draft::new(What::Form, false, doc.order.flow(name) == Flow::ToLeft);
        draft.input = vec![Slot::of(doc, std::slice::from_ref(name), false)];
        Make {
            doc: doc.id,
            draft,
            tag: String::new(),
            chosen: false,
            told: None,
            endings: Endings::default(),
            trials: Trials::default(),
            refused: None,
            offered: None,
            typing: false,
            wish: None,
        }
    }

    /// Draws it; `true` when it was cancelled.
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ui: &mut Ui,
        setting: &Setting,
        hand: &Hand,
        named: &Languages,
        vocabulary: &mut Words,
        canvas: &mut Canvas,
        cx: &mut PlaceCx<'_>,
        words: &EditFeaturesWords,
    ) -> bool {
        let doc = Rc::clone(&cx.view.doc);
        let rules = Env::of(ui).words::<RuleWords>();
        self.endings.sync(&doc);
        if !self.chosen {
            let told = self.told.clone().filter(|_| self.draft.what == What::Form && !self.draft.beside);
            self.tag = told.unwrap_or_else(|| suggested(&doc, &self.draft));
        }
        self.draft.takes_over = doc.font.features.features.iter().any(|e| e.name == self.tag && e.automatic);
        for slot in self.draft.input.iter_mut().chain(self.draft.results.iter_mut()).filter(|s| s.run && s.fixed.is_none()) {
            if slot.formed.as_ref().is_none_or(|(text, _)| *text != slot.text) {
                let letters = formed(&doc, setting, &self.tag, &slot.text);
                slot.formed = letters.map(|letters| (slot.text.clone(), letters));
            }
        }
        let command = self.draft.command(&doc, &self.tag);
        let want = command.as_ref().ok().map(|(name, params)| Want {
            doc: (doc.id, doc.revision),
            weight: cx.focus.weight,
            command: *name,
            params: params.clone(),
        });
        let state = self.state(ui, &command.err(), want.as_ref(), cx, words, &rules);
        let before = (self.draft.clone(), self.tag.clone());

        head(ui, &state, words);
        // At the top, so that they show however many letters and forms follow.
        let (keep, cancel) = self.ends(ui, want.is_some() && !matches!(state, State::Refused(_)), words, &rules);
        ui.add_space(gap::S);
        self.kind(ui, words);
        let mut typing = false;
        for part in self.draft.parts() {
            for at in 0..self.draft.slots(part).len() {
                typing |= self.slot(ui, part, at, cx, words);
            }
        }
        self.wish = self.wish.and_then(|(slot, left)| Some((slot, left.checked_sub(1)?)));
        if self.wish.is_some() {
            ui.ctx().request_repaint();
        }
        let enter = ui.input(|i| i.key_pressed(Key::Enter)) && (typing || self.typing);
        self.typing = typing;
        self.offers(ui, &doc, cx, words);
        self.feature(ui, &doc, words);
        self.language(ui, named, words, &rules);
        match &state {
            State::Refused(why) => {
                ui.add_space(gap::S);
                paragraph(ui, why, Look::of(ui).bad);
            }
            State::Works(warnings) => {
                for warning in warnings {
                    ui.add_space(gap::S);
                    paragraph(ui, warning, Look::of(ui).warn);
                }
            }
            State::Lacks(_) | State::Trying => {}
        }
        ui.add_space(gap::L);
        if before != (self.draft.clone(), self.tag.clone()) {
            // What was refused is about the rule as it was.
            self.refused = None;
            ui.ctx().request_repaint();
        }
        if cancel {
            return true;
        }
        if let Some(want) = &want {
            self.lines(setting, want, hand, vocabulary, canvas, cx, words);
            if keep || (enter && !matches!(state, State::Refused(_))) {
                cx.ask(KEPT, want.command, want.params.clone());
            }
        } else {
            canvas.stack.show_trial(None);
        }
        false
    }

    fn state(
        &mut self,
        ui: &Ui,
        lack: &Option<Lack>,
        want: Option<&Want>,
        cx: &mut PlaceCx<'_>,
        words: &EditFeaturesWords,
        rules: &RuleWords,
    ) -> State {
        if let Some(message) = &self.refused {
            return State::Refused(rules.refusal(message));
        }
        let Some(want) = want else {
            let says = match lack {
                Some(Lack::Result | Lack::Parts | Lack::One) => words.lacks_form.as_str().to_string(),
                Some(Lack::Beside) => words.lacks_beside.as_str().to_string(),
                Some(Lack::Count(from, to)) => format!("{from} → {to}"),
                Some(Lack::Unknown(letter)) => fill(words.lacks_glyph.as_str(), "letter", letter),
                Some(Lack::Letters | Lack::Two | Lack::Same) | None => words.lacks_letters.as_str().to_string(),
            };
            return State::Lacks(says);
        };
        if let Some(wake) = self.trials.step(want, cx) {
            ui.ctx().request_repaint_after(Duration::from_secs_f64(wake.clamp(0.01, 1.0)));
        }
        match self.trials.of(want).map(|tried| &tried.said) {
            None => State::Trying,
            Some(Ok(warnings)) => State::Works(warnings.clone()),
            Some(Err(message)) => State::Refused(rules.refusal(message)),
        }
    }

    fn kind(&mut self, ui: &mut Ui, words: &EditFeaturesWords) {
        let now = match self.draft.what {
            What::Form | What::Not => (self.draft.what, self.draft.beside),
            what => (what, false),
        };
        let name = |kind: (What, bool)| match kind {
            (What::Form, false) => &words.form,
            (What::Form, true) => &words.beside,
            (What::Join, _) => &words.join,
            (What::Split, _) => &words.split,
            (What::Choice, _) => &words.choice,
            (What::Not, _) => &words.not,
        };
        let kinds: Vec<Choice<(What, bool)>> = KINDS.iter().map(|kind| Choice::new(*kind, name(*kind).as_str().to_string())).collect();
        let width = ui.available_width();
        if let Some((what, beside)) = kit::pick(ui, words.kind.as_str(), &now, &kinds, width) {
            self.draft.turn(what, beside);
            self.wish = self.draft.free().map(|slot| (slot, WISH));
        }
    }

    /// A place of the rule: what it is, the field one types letters into, and the letters. Whether it has the keyboard.
    fn slot(&mut self, ui: &mut Ui, part: Part, at: usize, cx: &PlaceCx<'_>, words: &EditFeaturesWords) -> bool {
        let look = Look::of(ui);
        let caption = match part {
            Part::Before => words.before.as_str(),
            Part::Input => words.letters.as_str(),
            Part::After => words.after.as_str(),
            Part::Results => words.becomes.as_str(),
        };
        let to_left = self.draft.to_left;
        let take = self.wish.is_some_and(|(slot, _)| slot == (part, at));
        let Some(slot) = self.draft.slots_mut(part).get_mut(at) else { return false };
        let wide = ui.available_width();
        let top = ui.allocate_space(vec2(wide, size::line(CAPTION))).1;
        lay_line(ui, top.left_center() + vec2(gap::XS, 0.0), caption, font(size::SMALL), look.quiet, wide - gap::S);
        let field = ui.allocate_space(vec2(wide, size::row(FIELD))).1;
        let mut has = false;
        let mut clear = false;
        if let Some(fixed) = &slot.fixed {
            // A list too long to type.
            let end = Rect::from_min_max(pos2(field.right() - size::icon_button(), field.top()), field.max);
            lay_line(ui, field.left_center() + vec2(gap::XS, 0.0), &fixed.set.says(), font(size::TEXT), look.text, end.left() - field.left());
            let response = kit::press(ui, end, cx.slot.with(("edit rule clear", part, at)), words.clear.as_str(), true);
            kit::icon::paint(ui.painter(), end, Icon::Close, size::icon(), look.icon);
            clear = response.on_hover_text(words.clear.as_str()).clicked();
        } else {
            has = kit::find(ui, field, cx.slot.with(("edit rule", part, at)), caption, &mut slot.text, take).has_focus;
            if has && take {
                self.wish = None;
            }
        }
        if clear {
            *slot = Slot { run: slot.run, one: slot.one, ..Slot::default() };
        }
        if let Some(other) = slot.other_reading(&cx.view.doc) {
            let either = Env::of(ui).words::<RuleWords>().either.as_str().to_string();
            if ui.push_id(("other reading", part, at), |ui| kit::button(ui, &format!("{either} {}", other.says), false, true)).inner.clicked() {
                slot.text = other.text;
            }
        }
        let shown = slot.shown(&cx.view.doc);
        if !shown.is_empty() {
            let below = ui.allocate_space(vec2(wide, PICTURE)).1;
            let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(below));
            let pen = Pen { painter, view: &cx.view, ink: cx.ink, look, size: LETTERS };
            pen.sets(&shown, to_left && slot.run, (below.left() + gap::XS, below.center().y), FEW, look.ink);
        }
        has
    }

    /// The forms the font has for the letters: a press takes them.
    fn offers(&mut self, ui: &mut Ui, doc: &Doc, cx: &PlaceCx<'_>, words: &EditFeaturesWords) {
        let offers = self.draft.offers(doc, &self.endings);
        if offers.is_empty() {
            return;
        }
        let have: Vec<Arc<str>> = self.draft.results.iter().flat_map(|slot| slot.letters(doc)).collect();
        let chip = |offer: &crate::places::features::draft::Offer| {
            let name = offer.results.first().cloned().unwrap_or_default();
            Chip {
                tip: format!("{}: {name}", words.becomes.as_str()),
                name,
                under: offer.label.clone(),
                held: have == offer.results,
                loose: true,
                ..Chip::default()
            }
        };
        let chips: Vec<Chip> = offers.iter().map(chip).collect();
        ui.add_space(gap::XS);
        let picked = kit::chips(ui, "forms", &cx.view, cx.ink, &chips, CHIP, |_| {});
        if let Some(offer) = picked.and_then(|name| offers.into_iter().find(|offer| offer.results.first() == Some(&name))) {
            self.told = tag_of_ending(&offer.label);
            self.draft.take(doc, &offer.results);
        }
    }

    fn feature(&mut self, ui: &mut Ui, doc: &Doc, words: &EditFeaturesWords) {
        let look = Look::of(ui);
        let top = ui.allocate_space(vec2(ui.available_width(), size::line(CAPTION))).1;
        lay_line(ui, top.left_center() + vec2(gap::XS, 0.0), words.feature.as_str(), font(size::SMALL), look.quiet, top.width());
        let mut tags: Vec<String> = Vec::new();
        let own = doc.font.features.features.iter().filter(|e| !e.disabled).map(|e| e.name.clone());
        let more = ["liga", "dlig", "calt", "ccmp", "salt"].map(String::from);
        for tag in own.chain(free_set(doc)).chain(more).chain([self.tag.clone()]) {
            if !tag.is_empty() && !tags.contains(&tag) {
                tags.push(tag);
            }
        }
        let label = |tag: &String| {
            let name = effects::title(doc, tag);
            if name == *tag { tag.clone() } else { format!("{tag}  {name}") }
        };
        let choices: Vec<Choice<String>> = tags.iter().map(|tag| Choice::new(tag.clone(), label(tag))).collect();
        let width = ui.available_width();
        if let Some(tag) = kit::pick(ui, words.feature.as_str(), &self.tag, &choices, width) {
            self.tag = tag;
            self.chosen = true;
        }
    }

    /// The language the rule is for, among those the code of the font names.
    fn language(&mut self, ui: &mut Ui, named: &Languages, words: &EditFeaturesWords, rules: &RuleWords) {
        if named.list.is_empty() {
            return;
        }
        let mut list: Vec<(String, language::Language)> =
            named.list.iter().take(LANGUAGES).map(|one| (language::name(rules, one, &named.list), one.clone())).collect();
        list.sort();
        let mut choices = vec![Choice::new(None, rules.everywhere.as_str().to_string())];
        choices.extend(list.into_iter().map(|(name, one)| Choice::new(Some(one), name)));
        let width = ui.available_width();
        if let Some(language) = kit::pick(ui, words.only.as_str(), &self.draft.language, &choices, width) {
            self.draft.language = language;
        }
    }

    /// Keep and Cancel; which of them was pressed.
    fn ends(&self, ui: &mut Ui, can: bool, words: &EditFeaturesWords, rules: &RuleWords) -> (bool, bool) {
        // Keeping it makes code the app writes one's own.
        let keep = if self.draft.takes_over { rules.keep_take.as_str() } else { words.keep.as_str() };
        let mut out = (false, false);
        let high = size::control() + 2.0;
        ui.allocate_ui_with_layout(vec2(ui.available_width(), high), Layout::left_to_right(Align::Center).with_main_wrap(true), |ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(gap::XS);
            out.0 = kit::button(ui, keep, false, can).clicked();
            out.1 = kit::button(ui, words.cancel.as_str(), false, true).clicked();
        });
        out
    }

    /// The two lines on the canvas: offered when the letters or the feature are others than before, and the second one
    /// shaped with the rule while it is not in the font.
    #[allow(clippy::too_many_arguments)]
    fn lines(
        &mut self,
        setting: &Setting,
        want: &Want,
        hand: &Hand,
        vocabulary: &mut Words,
        canvas: &mut Canvas,
        cx: &mut PlaceCx<'_>,
        words: &EditFeaturesWords,
    ) {
        let doc = Rc::clone(&cx.view.doc);
        let sample = self.draft.sample(&doc);
        let line = if sample.is_empty() || !sample.contains(' ') {
            let run = self.draft.input.iter().any(|slot| slot.run) || self.draft.beside;
            let letters: Vec<Arc<str>> = match sample.is_empty() {
                true => self.draft.input.iter().flat_map(|slot| slot.letters(&doc)).take(FEW).collect(),
                false if run => sample.chars().filter_map(|c| doc.letter(c).cloned()).collect(),
                false => self.draft.input.iter().flat_map(|slot| slot.letters(&doc)).take(1).collect(),
            };
            words_with(vocabulary, &letters, cx)
        } else {
            typed(&doc, &sample)
        };
        let now = (line, self.tag.clone());
        if self.offered.as_ref() != Some(&now) {
            let text = twice(canvas, cx, hand, now.0.clone(), &self.tag);
            let name = fill(words.compare.as_str(), "feature", &effects::title(&doc, &self.tag));
            canvas.offer(Offer { by: BY, name, text, hold: None }, cx);
            self.offered = Some(now);
        }
        let strip = canvas.stack.strip().filter(|offer| offer.by == BY).map(|offer| offer.text.id);
        let shaper = self.trials.of(want).and_then(|tried| tried.setting(setting)).and_then(|with| with.shaper().cloned());
        canvas.stack.show_trial(strip.zip(shaper).map(|(text, shaper)| Trial { text, row: 1, shaper }));
    }
}

/// The title and, at its end, how far the rule is: an icon with its words in the tooltip.
fn head(ui: &mut Ui, state: &State, words: &EditFeaturesWords) {
    let look = Look::of(ui);
    let rect = ui.allocate_space(vec2(ui.available_width(), size::control())).1;
    lay_line(ui, rect.left_center() + vec2(gap::XS, 0.0), words.make.as_str(), bold(size::TEXT), look.text, rect.width() - 2.0 * size::icon());
    let (icon, colour, says) = match state {
        State::Lacks(says) => (Icon::Dots, look.quiet, says.as_str()),
        State::Trying => (Icon::Dots, look.hold, words.trying.as_str()),
        State::Works(warnings) if warnings.is_empty() => (Icon::Check, look.good, words.works.as_str()),
        State::Works(_) => (Icon::Warning, look.warn, words.works.as_str()),
        State::Refused(_) => (Icon::Warning, look.bad, words.refused.as_str()),
    };
    let side = size::icon();
    let square = Rect::from_center_size(pos2(rect.right() - gap::XS - side / 2.0, rect.center().y), Vec2::splat(side));
    let response = ui.interact(square, ui.scope_id().with("rule state"), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Label, true, says));
    kit::icon::paint(ui.painter(), square, icon, side, colour);
    let _ = response.on_hover_text(says);
}

/// The first numbered set the font does not have.
fn free_set(doc: &Doc) -> Option<String> {
    let has = |tag: &String| doc.font.features.features.iter().any(|e| e.name == *tag);
    (1..=SETS).map(|n| format!("ss{n:02}")).find(|tag| !has(tag))
}

/// The feature that the ending of a form names: `.ss03`, `.sc`.
fn tag_of_ending(ending: &str) -> Option<String> {
    let last = ending.rsplit('.').next().filter(|last| *last != ending)?;
    let known = match last {
        "sc" => "smcp",
        "onum" | "osf" => "onum",
        "lf" => "lnum",
        "tf" => "tnum",
        last => last,
    };
    let numbered = known.len() == 4 && (known.starts_with("ss") || known.starts_with("cv"));
    let real = effects::name(known) != known;
    ((numbered && known.chars().skip(2).all(|c| c.is_ascii_digit())) || (known.len() == 4 && real)).then(|| known.to_string())
}

/// The feature a rule of this kind goes into, until one is chosen.
fn suggested(doc: &Doc, draft: &Draft) -> String {
    let tag = match draft.what {
        What::Form if draft.beside => "calt",
        What::Form => return free_set(doc).unwrap_or_else(|| "salt".into()),
        What::Join => "liga",
        What::Split => "ccmp",
        What::Choice => "salt",
        What::Not => "calt",
    };
    tag.to_string()
}

#[cfg(test)]
mod tests {
    use super::tag_of_ending;

    #[test]
    fn the_ending_of_a_form_names_its_feature() {
        let of = |ending: &str| tag_of_ending(ending);
        assert_eq!((of(".ss03").as_deref(), of(".sc").as_deref(), of(".swsh").as_deref()), (Some("ss03"), Some("smcp"), Some("swsh")));
        assert_eq!((of(".alt"), of("f_i"), of(".zzzz")), (None, None, None));
    }
}
