//! The features of the font, each with its example and its switch for the text at hand, and the two lines that show a
//! text without a feature and with it.

use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::contract::{Entry as Choice, Trigger};
use craft::ui::menu::Menu;
use egui::{Align2, Rect, StrokeKind, Ui, pos2, vec2};
use glyphcraft_textlayout::Item;

use super::{EditFeaturesWords, Features, Hand, fill, is_on, turned};
use crate::places::edit::texts::{Offer, Own, SIZES, Spot, Text};
use crate::places::edit::{Canvas, item, lay};
use crate::places::kit::{self, Icon, lay_line, press_on, say};
use crate::places::proof::effects::{self, Sample};
use crate::places::proof::pane::example;
use crate::places::shared::doc::Doc;
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{PlaceCx, inset};
use crate::shell::font_info_tabs::{EntryKey, EntryKind};

/// Who offers the two lines.
pub const BY: &str = "features";
/// The rows of a feature with an example, of one without, and of a title; the letters of an example.
const ROW: f32 = 54.0;
const LOW: f32 = 34.0;
const HEAD: f32 = 32.0;
const LETTERS: f32 = 24.0;
/// The height of a pill.
const PILL: f32 = 20.0;
/// The part of the paper that two lines may fill at least, however high the line under them is.
const SHARE: f64 = 0.5;
/// Most letters of the text one works in that go into a line, and words that hold the letters of an example.
const LONGEST: usize = 40;
const WORDS: usize = 2;

/// What a press in the panel does.
pub enum Act {
    Switch(String, bool),
    /// The tag, what the two lines are called and the example.
    Compare(String, String, Option<Sample>),
    Defaults,
    Make,
    Open(Option<EntryKey>),
}

/// A feature of the font.
pub struct Listed {
    pub tag: String,
    pub title: String,
    /// Where it stands; `None` for one that is no entry, such as kerning.
    key: Option<EntryKey>,
    /// It is switched off in the font, so no text can have it.
    pub off: bool,
}

/// What the entry at `index` is called: a set by its own name in the font.
fn title(doc: &Doc, tag: &str, index: Option<usize>) -> String {
    let entry = index.and_then(|index| doc.font.features.features.get(index));
    let own = entry.and_then(|e| e.labels.first()).map(|label| label.value.trim()).filter(|name| !name.is_empty());
    own.map_or_else(|| effects::title(doc, tag), str::to_string)
}

/// The items of characters, a stroke among them.
pub fn typed(doc: &Doc, text: &str) -> Vec<Item> {
    let of = |c: char| match doc.letter(c) {
        Some(name) => Item::Glyph { name: Arc::clone(name), typed: Some(c) },
        None => Item::Missing(c),
    };
    text.chars().filter(|c| !c.is_control()).map(of).collect()
}

/// The size for a text of two lines over the one worked in: that of `text`, or as much less as lets both show.
fn beside(canvas: &Canvas, text: &Text) -> f32 {
    let of = canvas.held().map(|(line, _)| line).or_else(|| canvas.laid.lines.iter().find(|line| Some(line.text) == canvas.text().map(|t| t.id)));
    let Some((line, now)) = of.and_then(|line| Some((line, canvas.stack.get(line.text)?))) else { return text.size };
    let high = f64::from(canvas.desk().height()) / canvas.eye.zoom;
    let own = line.bottom - line.top;
    let room = (high - own - 2.0 * lay::HEAD).max(high * SHARE);
    // The height of a line of `text` at the size it has.
    let one = own * f64::from(text.size) / f64::from(now.size) * f64::from(text.lead) / f64::from(now.lead);
    let size = f64::from(text.size) * (room / (2.0 * one)).min(1.0);
    if size.is_finite() { (size.floor() as f32).clamp(*SIZES.start(), *SIZES.end()) } else { text.size }
}

/// `line` twice: without `tag`, and with it. It looks like the text at hand, with the rest of its features.
pub fn twice(canvas: &Canvas, cx: &PlaceCx<'_>, hand: &Hand, line: Vec<Item>, tag: &str) -> Text {
    let line: Vec<Item> = line.into_iter().filter(|item| *item != Item::LineBreak).collect();
    let mut items = line.clone();
    items.push(Item::LineBreak);
    items.extend(line);
    let own = |on: bool| Own { at: None, features: Some(turned(&hand.features, tag, on)) };
    let mut text = canvas.like(items, cx);
    text.size = beside(canvas, &text);
    text.language.clone_from(&hand.language);
    text.rtl = hand.rtl;
    text.own = BTreeMap::from([(0, own(false)), (1, own(true))]);
    text
}

/// Whether a line that begins at the edge of the paper shows the item `at` of `text`, at the size the text has.
fn in_view(canvas: &Canvas, text: &Text, at: usize) -> bool {
    let found = canvas.laid.find(Spot { text: text.id, item: at, nth: 0 });
    let Some(line) = found.and_then(|(line, _)| canvas.laid.lines.get(line)) else { return true };
    let Some(letter) = found.and_then(|(_, letter)| line.letters.get(letter)) else { return true };
    let far = if line.to_left { line.width - letter.x } else { letter.x + letter.drawn.width };
    far * line.scale <= f64::from(canvas.desk().width()) / canvas.eye.zoom
}

/// The line of `text` that holds the `len` items from `at`, or the words around them when the line is long or they would
/// be out of view in it.
fn around(canvas: &Canvas, text: &Text, at: usize, len: usize) -> Vec<Item> {
    let all = text.items.items();
    let row = text.rows().into_iter().find(|row| row.contains(&at)).unwrap_or(0..0);
    let space = |i: &usize| matches!(all.get(*i), Some(Item::Missing(' ') | Item::Glyph { typed: Some(' '), .. }));
    let words = if row.len() <= LONGEST && in_view(canvas, text, at + len.saturating_sub(1)) {
        row
    } else {
        let from = (row.start..at).rev().find(space).map_or(row.start, |i| i + 1);
        from..(at + len..row.end).find(space).unwrap_or(row.end).max(from)
    };
    all.get(words).unwrap_or_default().iter().take(LONGEST).cloned().collect()
}

/// Where `names` follow each other in `text`.
fn place(text: &Text, names: &[Arc<str>]) -> Option<usize> {
    if names.is_empty() {
        return None;
    }
    let is = |(item, name): (&Item, &Arc<str>)| matches!(item, Item::Glyph { name: have, .. } if **have == **name);
    text.items.items().windows(names.len()).position(|some| some.iter().zip(names).all(is))
}

/// The title over a group.
fn head(ui: &mut Ui, words: &str) {
    let rect = ui.allocate_space(vec2(ui.available_width(), size::row(HEAD))).1;
    say(ui, pos2(rect.left() + gap::S, rect.bottom() - 13.0), Align2::LEFT_CENTER, words, bold(size::TEXT), Look::of(ui).text);
}

impl Features {
    /// The features of the font in the order of its code, then those of files and shared code, and kerning.
    pub(super) fn listed(&self, cx: &PlaceCx<'_>) -> Vec<Listed> {
        let doc = &cx.view.doc;
        let mut out: Vec<Listed> = Vec::new();
        for (index, entry) in doc.font.features.features.iter().enumerate().filter(|(_, e)| !e.name.trim().is_empty()) {
            if let Some(there) = out.iter_mut().find(|one| one.tag == entry.name) {
                there.off &= entry.disabled;
                continue;
            }
            let key = EntryKey { kind: EntryKind::Feature, name: entry.name.clone(), index };
            out.push(Listed { title: title(doc, &entry.name, Some(index)), tag: entry.name.clone(), key: Some(key), off: entry.disabled });
        }
        for filed in &self.files.list {
            if out.iter().all(|one| one.tag != filed.tag) {
                out.push(Listed { title: title(doc, &filed.tag, None), tag: filed.tag.clone(), key: Some(filed.entry.clone()), off: false });
            }
        }
        if out.iter().all(|one| one.tag != "kern") {
            out.push(Listed { title: title(doc, "kern", None), tag: "kern".into(), key: None, off: false });
        }
        out
    }

    pub(super) fn list(&self, ui: &mut Ui, hand: &Hand, canvas: &Canvas, cx: &mut PlaceCx<'_>, words: &EditFeaturesWords) -> Option<Act> {
        let mut act = None;
        let all = self.listed(cx);
        let glyph = Arc::clone(&cx.focus.glyph);
        let held = canvas.held().is_some_and(|(_, letter)| !letter.name.is_empty());
        let change = |tag: &str| self.changes.list.iter().find(|(t, _)| held && t == tag);
        let (first, rest): (Vec<Listed>, Vec<Listed>) = all.into_iter().partition(|one| change(&one.tag).is_some());
        let (rest, always): (Vec<Listed>, Vec<Listed>) = rest.into_iter().partition(|one| effects::optional(&one.tag));
        let offered = canvas.stack.strip().filter(|offer| offer.by == BY).map(|offer| offer.name.as_str());
        inset(ui, gap::S, |ui| {
            if !hand.features.is_empty() && kit::row(ui, Some(Icon::Undo), words.defaults.as_str(), "", false).clicked() {
                act = Some(Act::Defaults);
            }
            if held {
                head(ui, &cx.view.doc.show(&glyph));
                for one in &first {
                    let sample = change(&one.tag).and_then(|(_, sample)| sample.as_ref()).or_else(|| self.effects.of(&one.tag));
                    act = self.row(ui, one, ROW, sample, hand, offered, cx, words).or(act.take());
                }
                if kit::row(ui, Some(Icon::Plus), words.make.as_str(), "", false).clicked() {
                    act = Some(Act::Make);
                }
            }
            head(ui, words.font.as_str());
            for one in &rest {
                act = self.row(ui, one, ROW, self.effects.of(&one.tag), hand, offered, cx, words).or(act.take());
            }
        });
        if !always.is_empty() {
            cx.folded_section(ui, "editFeaturesAlways", words.always.as_str(), |ui, cx| {
                for one in &always {
                    act = self.row(ui, one, LOW, None, hand, offered, cx, words).or(act.take());
                }
            });
        }
        ui.add_space(gap::S);
        inset(ui, gap::S, |ui| {
            if kit::row(ui, None, words.open.as_str(), "", false).clicked() {
                act = Some(Act::Open(None));
            }
        });
        act
    }

    /// A feature: its name, its tag as the switch, its example. The rest of the row compares.
    #[allow(clippy::too_many_arguments)]
    fn row(
        &self,
        ui: &mut Ui,
        one: &Listed,
        high: f32,
        sample: Option<&Sample>,
        hand: &Hand,
        offered: Option<&str>,
        cx: &PlaceCx<'_>,
        words: &EditFeaturesWords,
    ) -> Option<Act> {
        let look = Look::of(ui);
        // Rows without an example are lower once it is known that there is none.
        let high = if sample.is_none() && (one.off || self.effects.none(&one.tag)) { LOW } else { high };
        let rect = ui.allocate_space(vec2(ui.available_width(), size::row(high))).1;
        if !ui.is_rect_visible(rect) {
            return None;
        }
        let mut act = None;
        let id = ui.scope_id().with(("feature", &one.tag));
        let compares = fill(words.compare.as_str(), "feature", &one.title);
        let shows = offered == Some(compares.as_str());
        let says = if one.off { words.open.as_str().to_string() + ": " + &one.title } else { compares.clone() };
        let response = press_on(ui, rect, id, &says, true, shows);
        if shows || response.hovered() {
            ui.painter().rect_filled(rect, look.radius, if shows { look.soft } else { look.hover });
        }
        kit::controls::focus_ring(ui, &response, rect, look);
        let on = !one.off && is_on(&hand.features, &one.tag);
        let y = if high > LOW { rect.top() + 16.0 } else { rect.center().y };
        let tag = kit::lay(ui.painter(), &one.tag, font(size::SMALL), look.text).size().x;
        let pill = Rect::from_min_max(pos2(rect.right() - tag - gap::L - gap::XS, y - PILL / 2.0), pos2(rect.right() - gap::XS, y + PILL / 2.0));
        let left = rect.left() + gap::S;
        let colour = if one.off { look.pale } else { look.text };
        lay_line(ui, pos2(left, y), &one.title, font(size::TEXT), colour, (pill.left() - gap::S - left).max(0.0));
        if let Some(sample) = sample.filter(|_| high > LOW) {
            let colour = if one.off { look.pale } else { look.ink };
            example(ui, &cx.view, cx.ink, sample, pos2(left, rect.top() + 37.0), (LETTERS, rect.width() - 2.0 * gap::S), colour);
        }
        let response = response.on_hover_text(says);
        if response.clicked() {
            act = Some(if one.off { Act::Open(one.key.clone()) } else { Act::Compare(one.tag.clone(), compares, sample.cloned()) });
        }
        let name = if one.off { words.off_in_font.as_str().to_string() } else { fill(words.here.as_str(), "feature", &one.title) };
        let switch = press_on(ui, pill, id.with("here"), &name, !one.off, on);
        let ground = if on { look.hold } else { look.paper };
        ui.painter().rect(pill, PILL / 2.0, ground, look.control_edge(!one.off && switch.hovered()), StrokeKind::Inside);
        kit::controls::focus_ring(ui, &switch, pill, look);
        let colour = match (one.off, on) {
            (true, _) => look.pale,
            (false, true) => look.on_hold,
            (false, false) => look.quiet,
        };
        say(ui, pill.center(), Align2::CENTER_CENTER, &one.tag, font(size::SMALL), colour);
        if switch.on_hover_text(name).clicked() {
            act = Some(Act::Switch(one.tag.clone(), !on));
        }
        let choices = [Choice::new(true, words.open.as_str().to_string())];
        if Menu::new(words.open.as_str().to_string()).opened_by(&response, Trigger::Context).pick(ui, &choices).picked.is_some() {
            act = Some(Act::Open(one.key.clone()));
        }
        act
    }

    /// Offers two lines, without the feature and with it: the line of the text at hand that it changes, else words with
    /// the letters of its example. The same press again takes them away.
    pub(super) fn compare(&mut self, tag: &str, title: String, sample: Option<&Sample>, hand: &Hand, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        if canvas.stack.strip().is_some_and(|offer| offer.by == BY && offer.name == title) {
            canvas.close(cx);
            return;
        }
        let line = self.line(sample, canvas, cx);
        if line.is_empty() {
            return;
        }
        let text = twice(canvas, cx, hand, line, tag);
        // The letter one holds stays, and with it the text the switches act on.
        canvas.offer(Offer { by: BY, name: title, text, hold: None }, cx);
    }

    fn line(&mut self, sample: Option<&Sample>, canvas: &Canvas, cx: &PlaceCx<'_>) -> Vec<Item> {
        let doc = Rc::clone(&cx.view.doc);
        if let Some(sample) = sample {
            if let Some((text, at)) = canvas.text().and_then(|text| Some((text, place(text, &sample.before)?))) {
                return around(canvas, text, at, sample.before.len());
            }
            return self.words_with(&sample.before, cx);
        }
        let held = canvas.held_spot();
        let here = canvas.text().map(|text| around(canvas, text, held.filter(|spot| spot.text == text.id).map_or(0, |spot| spot.item), 1));
        here.filter(|line| !line.is_empty()).unwrap_or_else(|| typed(&doc, &self.words.first(cx)))
    }

    /// Words that hold `letters`, or the letters alone where no word does.
    fn words_with(&mut self, letters: &[Arc<str>], cx: &PlaceCx<'_>) -> Vec<Item> {
        words_with(&mut self.words, letters, cx)
    }
}

/// Words that hold `letters`, or the letters alone where no word does.
pub fn words_with(words: &mut crate::places::shared::words::Words, letters: &[Arc<str>], cx: &PlaceCx<'_>) -> Vec<Item> {
    let doc = &cx.view.doc;
    let Some(text) = letters.iter().map(|name| effects::character(doc, name)).collect::<Option<String>>() else {
        return letters.iter().map(|name| item(doc, name)).collect();
    };
    if text.chars().any(char::is_alphabetic) {
        let found = words.holding(cx, &text);
        if !found.is_empty() {
            return typed(doc, &found.iter().take(WORDS).map(String::as_str).collect::<Vec<_>>().join(" "));
        }
    }
    typed(doc, &text)
}
