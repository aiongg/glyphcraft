//! The texts of a canvas: the person's own, and the one a tool or a panel put there. On the canvas each is called a line.
//!
//! A [`Text`] is what is typed (the engine's text, with its caret and selection) and how it looks. The [`Stack`] holds
//! the person's texts from top to bottom and under them the offered one, and is the only way to change either:
//!
//! | Change | Through | Undo |
//! |---|---|---|
//! | words, a new, moved or removed text | [`Stack::write`], [`Stack::add`], [`Stack::shift`], [`Stack::remove`], [`Stack::keep`] | a step of the canvas |
//! | one text becomes several, two become one | [`Stack::split`], [`Stack::part`], [`Stack::join`] | a step of the canvas |
//! | size and line spacing at the label | [`Stack::measure`] | a step of the canvas, a whole drag one |
//! | an empty text goes when one leaves it | [`Stack::sweep`] | none |
//! | place on the axes, height lines, features, direction | [`Stack::look`] | none |
//! | the places go along with the masters and axes of the font | [`Stack::carry`] | none |
//! | an offer comes, is replaced, goes | [`Stack::offer`], [`Stack::close`] | none |
//!
//! None of them changes the font: looking at a font leaves it unmodified. The window notes the texts in it before a save
//! and before the canvas goes ([`Stack::noted`]). Another canvas may show the same font: [`joined`] is the one rule for
//! what the font holds then.

use std::collections::{BTreeMap, HashMap};
use std::ops::{Range, RangeInclusive};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use glyphcraft_model::axes;
use glyphcraft_textlayout::{Item, PLACEHOLDER, PreviewShaper, Text as Items};
use serde_json::{Map, Value, json};

use crate::places::shared::doc::Doc;
use crate::places::shared::scripts::is_drawn;
use crate::places::shared::weights::{APART, Weight, nearest_along};

/// The name of the texts in the font's record.
pub const RECORD: &str = "edit.texts";
/// Most texts of a person on a canvas.
pub const MAX_TEXTS: usize = 40;
/// Most letters of all of them together; the engine lays out 20,000 in one go.
pub const MAX_LETTERS: usize = 10_000;
/// Most letters of a line, which is what the engine shapes at once.
pub const MAX_LINE: usize = glyphcraft_textlayout::strings::MAX_STRING_ITEMS;
/// Most features a text turns on or off.
const MAX_FEATURES: usize = 64;
/// Longest key of a language, in bytes.
const MAX_KEY: usize = 64;
/// Most steps one can take back.
const MAX_STEPS: usize = 100;
/// The sizes of a text in points per em, and its line spacing in parts of the font's own.
pub const SIZES: RangeInclusive<f32> = 8.0..=1600.0;
pub const LEADS: RangeInclusive<f32> = 0.6..=4.0;

/// A text, and a row of one, for as long as the font is open: neither is written into the font. Each is given once while the
/// app runs, on whatever canvas and in whatever font, so that what is meant for one that is gone finds no other one.
pub type TextId = u64;
pub type RowId = u64;

fn new_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// A letter by what was typed, so that it stays the same one through edits of the font and another layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Spot {
    pub text: TextId,
    /// Its place among the items of the text, line breaks counted.
    pub item: usize,
    /// Which of the glyphs this item became: 0 is the letter, then the marks on it from left to right.
    pub nth: usize,
}

/// The place of a text on every axis of the font, which is its own: no other text moves it. [`super::stands::Rows`] finds the
/// weight there.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct At {
    /// What the weight there is called; empty where nothing says it.
    pub name: String,
    /// Design coordinates, one per axis. A font without axes tells its weights apart by their names.
    pub location: Vec<f64>,
}

impl At {
    pub fn of(weight: &Weight) -> At {
        At { name: weight.name.clone(), location: weight.location.clone() }
    }

    /// The place in `row` of the weight that stands exactly there, else of the one called so.
    pub fn find(&self, row: &[Weight]) -> Option<usize> {
        row.iter().position(|w| self.is(w)).or_else(|| self.named(row))
    }

    /// Whether `weight` stands at this place, on every axis.
    pub fn is(&self, weight: &Weight) -> bool {
        let pairs = || weight.location.iter().zip(&self.location);
        !weight.location.is_empty() && weight.location.len() == self.location.len() && pairs().all(|(a, b)| (a - b).abs() < APART)
    }

    fn named(&self, row: &[Weight]) -> Option<usize> {
        row.iter().position(|w| w.name == self.name).filter(|_| !self.name.is_empty())
    }

    /// The place in `row`, which may stand elsewhere on the further axes, of the weight that is as heavy along the axis `along`,
    /// then of one called so, then of the one nearest in weight.
    pub fn across(&self, row: &[Weight], along: Option<usize>) -> Option<usize> {
        let v = along.and_then(|along| self.location.get(along)).copied();
        let far = |w: &Weight| v.zip(along.and_then(|along| w.location.get(along))).map(|(a, b)| (a - b).abs());
        let there = row.iter().position(|w| self.is(w));
        let as_heavy = || row.iter().position(|w| far(w).is_some_and(|far| far < APART));
        there.or_else(as_heavy).or_else(|| self.named(row)).or_else(|| nearest_along(row, v?, along?))
    }

    /// Whether `other` is at the same place on the further axes.
    pub fn stands_beside(&self, other: &At, along: Option<usize>) -> bool {
        let pairs = self.location.iter().zip(&other.location).enumerate();
        self.location.len() == other.location.len() && pairs.filter(|(i, _)| Some(*i) != along).all(|(_, (a, b))| (a - b).abs() < APART)
    }

    /// The same weight at the place `location` has on the further axes.
    pub fn beside(&self, location: &[f64], along: Option<usize>) -> At {
        let own = along.and_then(|along| self.location.get(along)).copied();
        let mut location = location.to_vec();
        if let Some((slot, own)) = along.and_then(|along| location.get_mut(along)).zip(own) {
            *slot = own;
        }
        At { name: String::new(), location }
    }

    pub fn write(&self) -> Value {
        let mut out = json!({ "name": self.name, "at": self.location });
        // The place counts on every axis. In a font of older builds only the weight did, and the lines stood at one place.
        if self.location.len() > 1
            && let Some(out) = out.as_object_mut()
        {
            out.insert("axes".into(), json!(true));
        }
        out
    }

    pub fn read(value: &Value) -> Option<At> {
        let name = value.get("name")?.as_str()?.chars().take(200).collect();
        let location = value.get("at").and_then(Value::as_array).map(|l| l.iter().take(64).filter_map(Value::as_f64).collect());
        Some(At { name, location: location.unwrap_or_default() })
    }

    /// [`At::read`] of a text of `doc`. One that was written before each line had its own place on every axis has its weight
    /// where the font starts from.
    fn read_in(value: &Value, doc: &Doc) -> Option<At> {
        let at = At::read(value)?;
        let fits = at.location.len() == doc.font.axes.len();
        if !fits || value.get("axes").and_then(Value::as_bool) == Some(true) {
            return Some(at);
        }
        let Some(origin) = axes::origin(&doc.font).or(doc.font.masters.first()) else { return Some(at) };
        let home: Vec<f64> = (0..doc.font.axes.len()).map(|i| axes::design_value(&origin.location, i)).collect();
        Some(At { location: at.beside(&home, doc.along).location, ..at })
    }
}

/// What a line has instead of its text's.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Own {
    pub at: Option<At>,
    pub features: Option<Vec<String>>,
}

/// A text: lines under each other that look alike.
#[derive(Clone, Debug, PartialEq)]
pub struct Text {
    pub id: TextId,
    /// What is typed, the caret and the selection. Change it with [`Text::replace`], which keeps [`Text::own`] in step.
    pub items: Items,
    /// The place of its lines on the axes, the weight among them.
    pub at: At,
    /// What single lines have of their own, by their number.
    pub own: BTreeMap<usize, Own>,
    /// One for each of its lines, from top to bottom. A line keeps its own wherever it goes: into another text, and back with a
    /// step that is taken back.
    pub(super) ids: Vec<RowId>,
    /// Points per em where the view is not zoomed.
    pub size: f32,
    /// Line spacing: 1 is the font's own.
    pub lead: f32,
    /// The height lines show.
    pub heights: bool,
    /// Letters that have colors are black all the same.
    pub black: bool,
    /// Features beyond the defaults or turned off, as `textPreview.layout` takes them: `ss01`, `-liga`, `aalt=2`.
    pub features: Vec<String>,
    /// From right to left; `None`: each line as its first letter is read.
    pub rtl: Option<bool>,
    /// The language it is set in, by its key (`latin/de`); `None`: what the letters say.
    pub language: Option<String>,
    /// The letters stand side by side as they are, not joined or taken apart by the font's features, until somebody
    /// writes in the text.
    pub plain: bool,
    /// Nobody wrote it: it is a word the font is shown with ([`Stack::words`]).
    pub given: bool,
}

impl Text {
    pub fn new(items: Vec<Item>, at: At, size: f32) -> Text {
        let mut text = Text {
            id: 0,
            items: Items::new(),
            at,
            own: BTreeMap::new(),
            ids: vec![new_id()],
            size: size.clamp(*SIZES.start(), *SIZES.end()),
            lead: 1.0,
            heights: true,
            black: false,
            features: Vec::new(),
            rtl: None,
            language: None,
            plain: false,
            given: false,
        };
        let _ = text.replace(0..0, items);
        text
    }

    /// The items of each line, without its break. There is always one line.
    pub fn rows(&self) -> Vec<Range<usize>> {
        let mut rows = Vec::new();
        let mut from = 0;
        for (i, item) in self.items.items().iter().enumerate() {
            if *item == Item::LineBreak {
                rows.push(from..i);
                from = i + 1;
            }
        }
        rows.push(from..self.items.len());
        rows
    }

    /// The line an item or a caret place is in.
    pub fn row_of(&self, item: usize) -> usize {
        breaks(self.items.items().get(..item.min(self.items.len())).unwrap_or_default())
    }

    /// The name of a line.
    pub fn row_id(&self, row: usize) -> Option<RowId> {
        self.ids.get(row).copied()
    }

    /// The line called `id` now.
    pub fn row_with(&self, id: RowId) -> Option<usize> {
        self.ids.iter().position(|row| *row == id)
    }

    /// Calls every line anew: this text is another one than that it was made from.
    fn renamed(mut self) -> Text {
        self.ids.iter_mut().for_each(|id| *id = new_id());
        self
    }

    /// The place of a line on the axes.
    pub fn at_of(&self, row: usize) -> &At {
        self.own.get(&row).and_then(|own| own.at.as_ref()).unwrap_or(&self.at)
    }

    /// The language as the shaper takes it. One the person added has no tag that a font knows.
    pub fn locale(&self) -> Option<&str> {
        let (_, id) = self.language.as_deref()?.split_once('/')?;
        let plain = id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        Some(id).filter(|id| plain && !id.is_empty() && id.len() <= 35 && !id.starts_with("own-"))
    }

    pub fn features_of(&self, row: usize) -> &[String] {
        self.own.get(&row).and_then(|own| own.features.as_ref()).unwrap_or(&self.features)
    }

    /// Puts `items` in the place of `range`, with the caret after them. A new line has what the line it was made in has of
    /// its own. `false`, with nothing changed, when it would be longer than a text can be.
    pub fn replace(&mut self, range: Range<usize>, items: Vec<Item>) -> bool {
        let row = self.row_of(range.start);
        let gone = breaks(self.items.items().get(range.clone()).unwrap_or_default());
        let new = breaks(&items);
        if self.items.replace(range, items).is_err() {
            return false;
        }
        self.plain = false;
        if gone != new {
            let from = (row + 1).min(self.ids.len());
            let to = (from + gone).min(self.ids.len());
            self.ids.splice(from..to, std::iter::repeat_with(new_id).take(new));
            let own = std::mem::take(&mut self.own);
            let here = own.get(&row).cloned();
            let stays = own.into_iter().filter(|(at, _)| *at <= row || *at > row + gone);
            self.own = stays.map(|(at, own)| (if at <= row { at } else { at - gone + new }, own)).collect();
            if let Some(here) = here {
                self.own.extend((row + 1..=row + new).map(|at| (at, here.clone())));
            }
        }
        true
    }

    /// The items `range` as a text that looks the same. Its first row keeps what it had of its own.
    fn cut(&self, range: Range<usize>) -> Text {
        let mut text = Text { given: false, ..self.clone() };
        let first = text.row_of(range.start);
        let (own, id) = (text.own.get(&first).cloned(), text.row_id(first));
        let _ = text.replace(range.end..text.items.len(), Vec::new());
        let _ = text.replace(0..range.start, Vec::new());
        text.own.remove(&0);
        text.own.extend(own.map(|own| (0, own)));
        if let Some((slot, id)) = text.ids.first_mut().zip(id) {
            *slot = id;
        }
        text
    }

    /// The same text with its places on the axes where `to` says; `None` where none of them moves.
    fn carried(&self, to: &impl Fn(&At) -> Option<At>) -> Option<Text> {
        let (at, own) = (to(&self.at), self.own.iter().filter_map(|(row, own)| Some((*row, to(own.at.as_ref()?)?))).collect::<Vec<_>>());
        if at.is_none() && own.is_empty() {
            return None;
        }
        let mut text = self.clone();
        text.at = at.unwrap_or(text.at);
        for (row, at) in own {
            if let Some(own) = text.own.get_mut(&row) {
                own.at = Some(at);
            }
        }
        Some(text)
    }

    /// As the record and [`Stack::saved`] hold it.
    pub fn saved(&self) -> Value {
        let mut out = json!({
            "text": spell(self.items.items()), "weight": self.at.write(), "size": self.size, "lead": self.lead,
            "heights": self.heights, "black": self.black, "features": self.features, "rtl": self.rtl, "language": self.language, "plain": self.plain,
        });
        let lines: Map<String, Value> = self
            .own
            .iter()
            .map(|(row, own)| (row.to_string(), json!({ "weight": own.at.as_ref().map(At::write), "features": own.features })))
            .collect();
        if let Some(out) = out.as_object_mut() {
            if !lines.is_empty() {
                out.insert("lines".into(), Value::Object(lines));
            }
            if self.given {
                out.insert("given".into(), json!(true));
            }
        }
        out
    }

    fn read(value: &Value, doc: &Doc, limit: usize) -> Option<Text> {
        let items = doc.items(value.get("text")?.as_str()?, limit);
        let number = |key: &str, range: &RangeInclusive<f32>, or: f32| {
            let n = value.get(key).and_then(Value::as_f64).map(|v| v as f32).filter(|v| v.is_finite());
            n.unwrap_or(or).clamp(*range.start(), *range.end())
        };
        let at = |value: &Value| value.get("weight").and_then(|at| At::read_in(at, doc));
        let mut text = Text::new(items, at(value).unwrap_or_default(), number("size", &SIZES, 120.0));
        text.lead = number("lead", &LEADS, 1.0);
        text.heights = value.get("heights").and_then(Value::as_bool).unwrap_or(true);
        text.black = value.get("black").and_then(Value::as_bool).unwrap_or(false);
        text.features = features(value.get("features")).unwrap_or_default();
        text.rtl = value.get("rtl").and_then(Value::as_bool);
        text.language = value.get("language").and_then(Value::as_str).filter(|key| key.len() <= MAX_KEY).map(str::to_string);
        text.plain = value.get("plain").and_then(Value::as_bool).unwrap_or(false);
        text.given = value.get("given").and_then(Value::as_bool).unwrap_or(false);
        let rows = text.rows().len();
        for (row, own) in value.get("lines").and_then(Value::as_object).into_iter().flatten().take(rows) {
            if let Some(row) = row.parse::<usize>().ok().filter(|row| *row < rows) {
                text.own.insert(row, Own { at: at(own), features: features(own.get("features")) });
            }
        }
        Some(text)
    }
}

fn breaks(items: &[Item]) -> usize {
    items.iter().filter(|item| **item == Item::LineBreak).count()
}

/// The features a text or a line was kept with; `None` when none were.
pub fn features(value: Option<&Value>) -> Option<Vec<String>> {
    let list = value?.as_array()?.iter().take(MAX_FEATURES).filter_map(Value::as_str);
    Some(list.map(|f| f.chars().take(16).collect()).collect())
}

/// Where the item at `at` of `old` stands in `new`, which one change in one place made of it: what was before and after
/// the change stays with its letter. An item that is gone gives the one before it.
pub fn followed(old: &[Item], new: &[Item], at: usize) -> usize {
    let same = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    if at < same {
        return at;
    }
    let (rest, now) = (old.get(same..).unwrap_or_default(), new.get(same..).unwrap_or_default());
    let after = rest.iter().rev().zip(now.iter().rev()).take_while(|(a, b)| a == b).count();
    if at + after >= old.len() { (at + new.len()).saturating_sub(old.len()) } else { same.saturating_sub(1) }
}

/// Items as one types them: a glyph without a character as `/name `, a slash as `/ `. [`Doc::items`] reads it.
pub fn spell(items: &[Item]) -> String {
    let mut out = String::new();
    for item in items {
        match item {
            Item::Glyph { typed: Some('/'), .. } | Item::Missing('/') => out.push_str("/ "),
            Item::Glyph { typed: Some(c), .. } | Item::Missing(c) => out.push(*c),
            Item::Glyph { name, typed: None } => {
                out.push('/');
                out.push_str(name);
                out.push(' ');
            }
            Item::Placeholder => {
                out.push('/');
                out.push_str(PLACEHOLDER);
                out.push(' ');
            }
            Item::LineBreak => out.push('\n'),
        }
    }
    out
}

/// A text a tool or a panel puts on the canvas. It looks and acts like the others. The next one takes its place until the
/// person changes something about it.
#[derive(Clone, Debug)]
pub struct Offer {
    /// Who offers it: a tool's or a pane's id.
    pub by: &'static str,
    /// What it shows, by which its maker knows it: `V A`, `Every weight`.
    pub name: String,
    pub text: Text,
    /// The item to hold in it.
    pub hold: Option<usize>,
}

/// A line that shows a rule before it is kept: it is shaped with a copy of the font that has the rule.
#[derive(Clone)]
pub struct Trial {
    pub text: TextId,
    pub row: usize,
    pub shaper: Arc<PreviewShaper>,
}

impl Trial {
    fn same(&self, other: &Trial) -> bool {
        (self.text, self.row) == (other.text, other.row) && Arc::ptr_eq(&self.shaper, &other.shaper)
    }
}

/// A text the font held when this canvas read it, or that this canvas noted in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Known {
    /// As the font holds it.
    there: Value,
    /// As [`Text::saved`] gives it while nobody changed it here.
    here: Value,
    /// Another canvas took it out of the font.
    gone: bool,
}

fn list(value: &Value) -> &[Value] {
    value.get("texts").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default()
}

/// The texts for a font to hold that holds `there`, from a canvas that has `mine` ([`Stack::kept`]) and knew `known`:
///
/// - what is new or changed here;
/// - what is as it was here, unless another canvas took it out or changed it;
/// - what the font has besides, which another canvas noted.
///
/// So a text that was changed on two canvases is there twice, and one that was taken out on one of them and left alone on
/// the other is gone. The order is the one here. A word nobody wrote goes beside a text somebody did.
pub fn joined(known: &[Known], mine: &Value, there: &Value) -> Value {
    let here = |text: &Value| match known.iter().find(|known| known.here == *text) {
        Some(known) => (!known.gone).then(|| known.there.clone()),
        None => Some(text.clone()),
    };
    let mut texts: Vec<Value> = list(mine).iter().filter_map(here).collect();
    for text in list(there) {
        if !known.iter().any(|known| known.there == *text) && !texts.contains(text) {
            texts.push(text.clone());
        }
    }
    let written = |text: &Value| text.get("given").and_then(Value::as_bool) != Some(true);
    if texts.iter().any(written) {
        texts.retain(written);
    }
    json!({ "texts": texts })
}

/// Brings `known` up to date for a canvas that has `mine`, after a canvas noted `now` in a font that held `before`.
pub fn follow(known: &mut Vec<Known>, mine: &Value, before: &Value, now: &Value) {
    let (mine, before, now) = (list(mine), list(before), list(now));
    for text in known.iter_mut() {
        if now.contains(&text.there) {
            text.gone = false;
        } else if before.contains(&text.there) {
            text.gone = true;
        }
    }
    known.retain(|text| !text.gone || mine.contains(&text.here));
    for text in mine.iter().filter(|text| now.contains(text)) {
        if !known.iter().any(|known| known.here == *text) {
            known.push(Known { there: text.clone(), here: text.clone(), gone: false });
        }
    }
}

/// The person's texts before a step, and how many undo steps the font had then.
struct Step {
    texts: Vec<Rc<Text>>,
    depth: usize,
    /// The text whose size or line spacing the step changed. Other steps leave both as they are.
    measured: Option<TextId>,
}

/// The texts of a canvas.
#[derive(Default)]
pub struct Stack {
    mine: Vec<Rc<Text>>,
    strip: Option<Offer>,
    done: Vec<Step>,
    undone: Vec<Step>,
    /// The text one types in: what is typed there goes on with the last step.
    typing: Option<TextId>,
    /// The text whose size or line spacing is being dragged: that goes on with the last step ([`Stack::measured`]).
    measuring: Option<TextId>,
    /// The person changed something since the texts were read.
    changed: bool,
    /// The texts are words the font is shown with until somebody writes ([`Stack::words`]).
    words: bool,
    /// What the font is known to hold ([`joined`]).
    pub known: Vec<Known>,
    trial: Option<Trial>,
    /// Moves with every change of what shows.
    pub revision: u64,
    /// How many of these changes were about how a text looks ([`Stack::look`]).
    looks: u64,
}

impl Stack {
    /// The person's texts, then the offered one, from top to bottom.
    pub fn texts(&self) -> impl Iterator<Item = &Text> {
        self.mine.iter().map(|text| &**text).chain(self.strip.iter().map(|offer| &offer.text))
    }

    /// The person's texts.
    pub fn mine(&self) -> &[Rc<Text>] {
        &self.mine
    }

    pub fn strip(&self) -> Option<&Offer> {
        self.strip.as_ref()
    }

    pub fn get(&self, id: TextId) -> Option<&Text> {
        self.texts().find(|text| text.id == id)
    }

    fn letters(&self) -> usize {
        self.mine.iter().map(|text| text.items.len()).sum()
    }

    /// Begins a step; `depth` is the number of undo steps the font has.
    fn step(&mut self, depth: usize) {
        self.undone.clear();
        self.done.push(Step { texts: self.mine.clone(), depth, measured: None });
        if self.done.len() > MAX_STEPS {
            self.done.remove(0);
        }
        (self.typing, self.measuring) = (None, None);
        self.changed = true;
        self.revision += 1;
    }

    /// Changes how a text looks, or where its caret is. No step.
    pub fn look(&mut self, id: TextId, change: impl FnOnce(&mut Text)) {
        if let Some(offer) = self.strip.as_mut().filter(|offer| offer.text.id == id) {
            change(&mut offer.text);
        } else if let Some(text) = self.mine.iter_mut().find(|text| text.id == id) {
            change(Rc::make_mut(text));
            self.changed = true;
        } else {
            return;
        }
        self.revision += 1;
        self.looks += 1;
    }

    /// The masters or the axes of the font changed: every place on the axes goes where `to` says, also in the steps one can take
    /// back. A save notes the places anew where the texts are somebody's.
    pub fn carry(&mut self, to: impl Fn(&At) -> Option<At>) {
        // A text that several steps have is one still. The old ones are kept until the end, so that no new one has their address.
        let mut seen: HashMap<*const Text, (Rc<Text>, Option<Rc<Text>>)> = HashMap::new();
        let mut moved = false;
        let before = self.mine.clone();
        let steps = self.done.iter_mut().chain(&mut self.undone).flat_map(|step| &mut step.texts);
        for text in self.mine.iter_mut().chain(steps) {
            let (_, new) = seen.entry(Rc::as_ptr(text)).or_insert_with(|| (Rc::clone(text), text.carried(&to).map(Rc::new)));
            if let Some(new) = new {
                *text = Rc::clone(new);
                moved = true;
            }
        }
        if let Some(offer) = &mut self.strip
            && let Some(new) = offer.text.carried(&to)
        {
            offer.text = new;
            moved = true;
        }
        let mine = before.iter().zip(&self.mine).any(|(old, new)| !Rc::ptr_eq(old, new));
        self.changed |= mine && !self.words;
        self.revision += u64::from(moved);
    }

    /// Puts rows with a place of their own where their text stands on the further axes: a step that was taken back has them where
    /// they stood then, and a place on the axes is no step.
    pub fn align(&mut self, along: Option<usize>) {
        if along.is_none() {
            return;
        }
        let mut moved = false;
        for text in &mut self.mine {
            let strays = |own: &Own| own.at.as_ref().is_some_and(|at| !at.stands_beside(&text.at, along));
            if text.own.values().any(strays) {
                let text = Rc::make_mut(text);
                for at in text.own.values_mut().filter_map(|own| own.at.as_mut()) {
                    *at = at.beside(&text.at.location, along);
                }
                moved = true;
            }
        }
        self.revision += u64::from(moved);
    }

    /// Moves with every change of what stands in the texts, and not with a change of how they look.
    pub fn rewritten(&self) -> u64 {
        self.revision.saturating_sub(self.looks)
    }

    /// Gives a text another size or line spacing. Changes that follow each other in one text are one step until
    /// [`Stack::measured`].
    pub fn measure(&mut self, id: TextId, depth: usize, size: f32, lead: f32) {
        let (size, lead) = (size.clamp(*SIZES.start(), *SIZES.end()), lead.clamp(*LEADS.start(), *LEADS.end()));
        let Some(now) = self.get(id).filter(|text| (text.size, text.lead) != (size, lead)) else { return };
        let mine = self.mine.iter().any(|text| text.id == now.id);
        if mine && (self.measuring != Some(id) || self.done.last().is_none_or(|step| step.depth != depth)) {
            self.step(depth);
            if let Some(step) = self.done.last_mut() {
                step.measured = Some(id);
            }
            self.measuring = Some(id);
        }
        self.look(id, |text| (text.size, text.lead) = (size, lead));
    }

    /// The button is up: the next size or line spacing is a step of its own.
    pub fn measured(&mut self) {
        self.measuring = None;
    }

    /// Puts the caret of a text and the other end of its selection. It is no change of the text: nothing is laid out
    /// again and nothing is noted for a save.
    pub fn caret(&mut self, id: TextId, anchor: usize, cursor: usize) {
        if let Some(offer) = self.strip.as_mut().filter(|offer| offer.text.id == id) {
            offer.text.items.select(anchor, cursor);
        } else if let Some(text) = self.mine.iter_mut().find(|text| text.id == id)
            && (text.items.cursor() != cursor || text.items.selection() != (anchor.min(cursor)..anchor.max(cursor)))
        {
            Rc::make_mut(text).items.select(anchor, cursor);
            self.typing = None;
        }
    }

    /// Changes the words of a text with [`Text::replace`]. Changes that follow each other in one text are one step until
    /// [`Stack::rest`]. The offered text becomes the person's last one.
    pub fn write(&mut self, id: TextId, depth: usize, change: impl FnOnce(&mut Text)) {
        let offered = self.strip.as_ref().is_some_and(|offer| offer.text.id == id);
        if self.typing != Some(id) || self.done.last().is_none_or(|step| step.depth != depth) {
            self.step(depth);
        }
        if offered && let Some(offer) = self.strip.take() {
            self.trial = None;
            self.mine.push(Rc::new(offer.text));
        }
        let room = MAX_LETTERS.saturating_sub(self.letters());
        if let Some(text) = self.mine.iter_mut().find(|text| text.id == id) {
            let mut new = Text::clone(text);
            change(&mut new);
            // A full canvas takes no more letters; taking some out always works.
            if new.items.len().saturating_sub(text.items.len()) <= room {
                new.given = false;
                *text = Rc::new(new);
            }
        }
        self.typing = Some(id);
        self.revision += 1;
    }

    /// Typing stopped: what comes next is a step of its own.
    pub fn rest(&mut self) {
        self.typing = None;
    }

    /// Adds a text of the person's at `at` from the top, the last one without it. `None` when the canvas is full.
    pub fn add(&mut self, depth: usize, mut text: Text, at: Option<usize>) -> Option<TextId> {
        if self.mine.len() >= MAX_TEXTS || self.letters() + text.items.len() > MAX_LETTERS {
            return None;
        }
        self.step(depth);
        text = Text { id: new_id(), ..text.renamed() };
        let id = text.id;
        self.mine.insert(at.unwrap_or(usize::MAX).min(self.mine.len()), Rc::new(text));
        Some(id)
    }

    /// The same text once more under the one it is a copy of.
    pub fn twice(&mut self, depth: usize, id: TextId) -> Option<TextId> {
        let at = self.mine.iter().position(|text| text.id == id)?;
        let text = Text::clone(self.mine.get(at)?);
        self.add(depth, text, Some(at + 1))
    }

    /// Takes a text out. The last one leaves an empty one in its place: there is always one to write in. Returns the text
    /// that stands where it stood, or over it.
    pub fn remove(&mut self, depth: usize, id: TextId) -> Option<TextId> {
        let at = self.mine.iter().position(|text| text.id == id)?;
        self.step(depth);
        let gone = self.mine.remove(at);
        if self.mine.is_empty() && self.strip.is_none() {
            let empty = Text { id: new_id(), lead: gone.lead, heights: gone.heights, ..Text::new(Vec::new(), gone.at.clone(), gone.size) };
            self.mine.push(Rc::new(empty));
        }
        self.texts().take(at + 1).last().map(|text| text.id)
    }

    /// Whether [`Stack::sweep`] would take something out.
    pub fn litter(&self, stays: Option<TextId>) -> bool {
        self.texts().count() > 1 && self.mine.iter().any(|text| text.items.is_empty() && Some(text.id) != stays)
    }

    /// Takes the empty texts out, except the one in use. That is no step: when nothing else happened since an empty text was
    /// made, the step that made it goes too.
    pub fn sweep(&mut self, stays: Option<TextId>) {
        if !self.litter(stays) {
            return;
        }
        let first = self.mine.first().cloned();
        self.mine.retain(|text| !text.items.is_empty() || Some(text.id) == stays);
        if self.mine.is_empty() && self.strip.is_none() {
            self.mine.extend(first);
        }
        let same = |step: &Step| step.texts.len() == self.mine.len() && step.texts.iter().zip(&self.mine).all(|(a, b)| Rc::ptr_eq(a, b));
        if self.done.last().is_some_and(same) {
            self.done.pop();
        }
        self.typing = None;
        self.revision += 1;
    }

    /// The place of a text among the person's. The offered one becomes the last of them.
    fn place(&mut self, id: TextId) -> Option<usize> {
        if self.strip.as_ref().is_some_and(|offer| offer.text.id == id)
            && let Some(offer) = self.strip.take()
        {
            self.trial = None;
            self.mine.push(Rc::new(offer.text));
        }
        self.mine.iter().position(|text| text.id == id)
    }

    /// The text `by` places under another.
    pub fn beside(&self, id: TextId, by: isize) -> Option<&Text> {
        let at = self.texts().position(|text| text.id == id)?;
        self.texts().nth(at.checked_add_signed(by)?)
    }

    /// Breaks a text in two at its caret, in the place of what is selected. What stands behind the caret is a text of its own
    /// under it that looks the same. Returns the one to go on in: the lower one, or, where nothing stands before the caret, an
    /// empty one over the text. `None` when the canvas is full.
    pub fn split(&mut self, depth: usize, id: TextId) -> Option<TextId> {
        let text = self.get(id)?.clone();
        // An offered text becomes the person's with it.
        let offered = self.strip.as_ref().is_some_and(|offer| offer.text.id == id);
        if self.mine.len() + usize::from(offered) >= MAX_TEXTS {
            return None;
        }
        let (chosen, len) = (text.items.selection(), text.items.len());
        self.step(depth);
        let at = self.place(id)?;
        let new = new_id();
        if chosen.end == 0 && len > 0 {
            let mut empty = Text { id: new, given: false, ..text.renamed() };
            let _ = empty.replace(0..len, Vec::new());
            self.mine.insert(at, Rc::new(empty));
            return Some(new);
        }
        let mut under = Text { id: new, ..text.cut(chosen.end..len) };
        under.items.set_cursor(0);
        let over = text.cut(0..chosen.start);
        // The line that was broken goes on over the break, and what stood behind it is a new one.
        if let Some(first) = under.ids.first_mut().filter(|first| over.ids.contains(&**first)) {
            *first = new_id();
        }
        if let Some(slot) = self.mine.get_mut(at) {
            *slot = Rc::new(over);
        }
        self.mine.insert(at + 1, Rc::new(under));
        Some(new)
    }

    /// Makes a line of its own of each row that the line breaks among the items `new` of a text begin, in the step that wrote
    /// them. The caret stands behind `new` and stays there. Empty rows between others are left out, and what the canvas has no
    /// room for stays as rows of the last line. Returns the line with the caret.
    pub fn part(&mut self, id: TextId, new: Range<usize>) -> Option<TextId> {
        let at = self.mine.iter().position(|text| text.id == id)?;
        let text = Text::clone(self.mine.get(at)?);
        let (len, room) = (text.items.len(), MAX_TEXTS.saturating_sub(self.mine.len()));
        let behind = len.checked_sub(new.end)?;
        let items = text.items.items();
        let mut rows: Vec<Range<usize>> = Vec::new();
        let mut from = 0;
        for i in new.filter(|i| items.get(*i) == Some(&Item::LineBreak)) {
            if rows.len() >= room {
                break;
            }
            if i > from {
                rows.push(from..i);
            }
            from = i + 1;
        }
        rows.push(from..len);
        let mut lines: Vec<Rc<Text>> = Vec::with_capacity(rows.len());
        for row in rows {
            let id = if lines.is_empty() { id } else { new_id() };
            let mut line = Text { id, ..text.cut(row) };
            line.items.set_cursor(line.items.len().saturating_sub(behind));
            lines.push(Rc::new(line));
        }
        let last = lines.last()?.id;
        self.mine.splice(at..=at, lines);
        self.revision += 1;
        Some(last)
    }

    /// Puts what stands in a text behind the one over it, which keeps its look. Returns that one, with the caret where the two
    /// meet. `None` for the first one.
    pub fn join(&mut self, depth: usize, id: TextId) -> Option<(TextId, usize)> {
        let mut whole = self.beside(id, -1)?.clone();
        let (under, rows) = self.get(id).map(|text| (text.items.items().to_vec(), text.ids.clone()))?;
        let (caret, last) = (whole.items.len(), whole.ids.len());
        if !whole.replace(caret..caret, under) {
            return None;
        }
        // The first line of the lower one goes on in the last of the upper one, and the others stay what they were.
        whole.ids.iter_mut().skip(last).zip(rows.into_iter().skip(1)).for_each(|(slot, id)| *slot = id);
        super::typing::wrap(&mut whole);
        whole.items.set_cursor(caret);
        whole.given = false;
        self.step(depth);
        let at = self.place(id)?;
        self.mine.remove(at);
        let over = whole.id;
        if let Some(slot) = self.mine.iter_mut().find(|text| text.id == over) {
            *slot = Rc::new(whole);
        }
        Some((over, caret))
    }

    /// Every letter of the person's texts from the first to the last, with its place.
    pub fn letters_in_order(&self) -> Vec<(TextId, usize, Item)> {
        let of = |text: &Rc<Text>| text.items.items().iter().cloned().enumerate().map(|(i, item)| (text.id, i, item)).collect::<Vec<_>>();
        self.mine.iter().flat_map(of).collect()
    }

    /// Moves a text `by` places down.
    pub fn shift(&mut self, depth: usize, id: TextId, by: isize) {
        let Some(at) = self.mine.iter().position(|text| text.id == id) else { return };
        let to = at.saturating_add_signed(by).min(self.mine.len().saturating_sub(1));
        if to != at {
            self.step(depth);
            let text = self.mine.remove(at);
            self.mine.insert(to, text);
        }
    }

    /// Offers a text under the others, in the place of the one offered last. Returns the letter to hold.
    pub fn offer(&mut self, mut offer: Offer) -> Option<Spot> {
        offer.text = Text { id: new_id(), ..offer.text.renamed() };
        let spot = offer.hold.map(|item| Spot { text: offer.text.id, item, nth: 0 });
        self.strip = Some(offer);
        self.trial = None;
        self.revision += 1;
        spot
    }

    pub fn trial(&self) -> Option<&Trial> {
        self.trial.as_ref()
    }

    /// Shows a rule that is being made in a line, or no longer. It ends with the offered text it stands in.
    pub fn show_trial(&mut self, trial: Option<Trial>) {
        let same = match (&self.trial, &trial) {
            (Some(a), Some(b)) => a.same(b),
            (a, b) => a.is_none() && b.is_none(),
        };
        if !same {
            self.trial = trial;
            self.revision += 1;
        }
    }

    /// The offered text becomes the person's last one, and keeps its id. `None` when there is none, or no room.
    pub fn keep(&mut self, depth: usize) -> Option<TextId> {
        let more = self.strip.as_ref()?.text.items.len();
        if self.mine.len() >= MAX_TEXTS || self.letters() + more > MAX_LETTERS {
            return None;
        }
        self.step(depth);
        let text = self.strip.take()?.text;
        self.trial = None;
        let id = text.id;
        self.mine.push(Rc::new(text));
        Some(id)
    }

    pub fn close(&mut self) -> Option<Offer> {
        self.revision += 1;
        self.trial = None;
        self.strip.take()
    }

    /// Takes the last step back when it came after the font's last one; `false` when the font's undo is next. `depth` is
    /// the number of undo steps the font has now.
    pub fn undo(&mut self, depth: usize) -> bool {
        if self.done.last().is_none_or(|step| step.depth < depth) {
            return false;
        }
        let Some(step) = self.done.pop() else { return false };
        let now = self.put(step.texts, step.measured);
        self.undone.push(Step { texts: now, ..step });
        true
    }

    /// Does the step again that was taken back last; `false` when the font's redo is next.
    pub fn redo(&mut self, depth: usize) -> bool {
        if self.undone.last().is_none_or(|step| step.depth > depth) {
            return false;
        }
        let Some(step) = self.undone.pop() else { return false };
        let now = self.put(step.texts, step.measured);
        self.done.push(Step { texts: now, ..step });
        true
    }

    /// Whether the next step back, or with `redo` the next one again, is one of a size or a line spacing.
    pub fn measures(&self, redo: bool) -> bool {
        let steps = if redo { &self.undone } else { &self.done };
        steps.last().is_some_and(|step| step.measured.is_some())
    }

    /// Shows the words of `texts`; one that is still there keeps how it looks now, but for the size and the line spacing of
    /// `measured`. Returns what showed before.
    fn put(&mut self, texts: Vec<Rc<Text>>, measured: Option<TextId>) -> Vec<Rc<Text>> {
        let old = std::mem::take(&mut self.mine);
        let dress = |text: Rc<Text>| match old.iter().find(|now| now.id == text.id) {
            Some(now) if !Rc::ptr_eq(now, &text) => {
                let (size, lead) = if measured == Some(text.id) { (text.size, text.lead) } else { (now.size, now.lead) };
                Rc::new(Text {
                    items: text.items.clone(),
                    own: text.own.clone(),
                    ids: text.ids.clone(),
                    given: text.given,
                    size,
                    lead,
                    ..Text::clone(now)
                })
            }
            _ => text,
        };
        self.mine = texts.into_iter().map(dress).collect();
        (self.typing, self.measuring) = (None, None);
        self.changed = true;
        self.revision += 1;
        old
    }

    /// The texts with all that [`Stack::read`] takes. The offered one is among them as words nobody wrote.
    pub fn saved(&self) -> Value {
        let offered = self.strip.iter().map(|offer| Text { given: true, ..offer.text.clone() }.saved());
        json!({ "texts": self.mine.iter().map(|text| text.saved()).chain(offered).collect::<Vec<_>>() })
    }

    /// The person's texts as a font or a window keeps them: words nobody wrote are left out beside a text somebody did, and
    /// an offered text always.
    pub fn kept(&self) -> Value {
        let all = self.is_given();
        let texts = self.mine.iter().filter(|text| all || !text.given).map(|text| text.saved());
        json!({ "texts": texts.collect::<Vec<_>>() })
    }

    /// [`Stack::kept`] when the person changed something since the texts were read, for [`crate::places::Place::notes`]:
    /// also after the font took them, for it takes the same texts once.
    pub fn noted(&self) -> Option<Value> {
        self.changed.then(|| self.kept())
    }

    /// Whether nobody wrote any of the texts, however they were made to look.
    pub fn is_given(&self) -> bool {
        self.mine.iter().all(|text| text.given)
    }

    /// Shows words nobody asked for: they are kept nowhere until the person changes something.
    pub fn words(&mut self, value: &Value, doc: &Doc) {
        self.read(value, doc);
        self.mine.iter_mut().for_each(|text| Rc::make_mut(text).given = true);
        self.words = true;
    }

    /// Whether the texts are somebody's.
    pub fn made(&self) -> bool {
        !self.words || self.changed
    }

    /// Whether `doc` lacks most of what is written: the texts were made with another font. Once something is drawn in a
    /// font, it lacks the letters that are not.
    pub fn foreign(&self, doc: &Doc) -> bool {
        let any = doc.font.glyphs.iter().any(|g| is_drawn(g));
        let drawn = |name: &str| doc.font.glyph(name).is_some_and(|g| is_drawn(g));
        let lacks = |item: &&Item| match item {
            Item::Missing(_) => true,
            Item::Glyph { name, typed } => any && !typed.is_some_and(char::is_whitespace) && !drawn(name),
            Item::Placeholder | Item::LineBreak => false,
        };
        let items = || self.mine.iter().flat_map(|text| text.items.items());
        items().filter(lacks).count() * 2 > items().count()
    }

    /// Gives the texts of the size `from` the size `to`. It is no change of the person's.
    pub fn fit(&mut self, from: f32, to: f32) {
        if let Some(offer) = self.strip.as_mut().filter(|offer| offer.text.size == from) {
            offer.text.size = to;
        }
        for text in self.mine.iter_mut().filter(|text| text.size == from) {
            let before = text.saved();
            Rc::make_mut(text).size = to;
            for known in self.known.iter_mut().filter(|known| known.here == before) {
                known.here = text.saved();
            }
        }
        self.revision += 1;
    }

    /// The person changed the texts before they were read: they are noted in the font.
    pub fn unsaved(&mut self) {
        self.changed = true;
    }

    /// Takes texts as [`Stack::saved`] gives them: at the first pass over a font. The value is untrusted.
    pub fn read(&mut self, value: &Value, doc: &Doc) {
        *self = Stack { revision: self.revision + 1, looks: self.looks, known: std::mem::take(&mut self.known), ..Stack::default() };
        for value in value.get("texts").and_then(Value::as_array).into_iter().flatten().take(MAX_TEXTS) {
            if let Some(mut text) = Text::read(value, doc, MAX_LETTERS.saturating_sub(self.letters())) {
                text.id = new_id();
                self.mine.push(Rc::new(text));
            }
        }
    }

    /// Takes the texts the font itself holds.
    pub fn read_own(&mut self, value: &Value, doc: &Doc) {
        self.read(value, doc);
        // Those with words are the ones that were read, in this order.
        let there = list(value).iter().filter(|text| text.get("text").is_some_and(Value::is_string));
        self.known = there.zip(&self.mine).map(|(there, text)| Known { there: there.clone(), here: text.saved(), gone: false }).collect();
    }
}
