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
//! | height lines, features, direction | [`Stack::look`] | none |
//! | place on the axes | [`Stack::move_to`], and [`Stack::drag_to`] while a value is dragged | none |
//! | the places and names go along with the font | [`crate::reduce`] of a [`crate::Change`] | with the step of the font |
//! | an offer comes, is replaced, goes | [`Stack::offer`], [`Stack::close`] | none |
//!
//! None of them changes the font: looking at a font leaves it unmodified. The window notes the texts in it before a save
//! and before the canvas goes ([`Stack::noted`]). Another canvas may show the same font: [`joined`] is the one rule for
//! what the font holds then.

use std::cell::OnceCell;
use std::collections::{BTreeMap, HashMap};
use std::ops::{Range, RangeInclusive};
use std::sync::Arc;

use glyphcraft_model::{Font, Glyph};
use glyphcraft_textlayout::{Charmap, Item, PLACEHOLDER, Text as Items, parse_prefix};
use serde_json::{Map, Value, json};

use crate::names::{self, Names};
use crate::passed::{Places, TextPlaces};
use crate::shared::Shared;
use crate::stand::{APART, Stand, same};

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
/// Most steps one can take back, and most states of the masters and axes whose places are kept.
const MAX_STEPS: usize = 100;
/// The sizes of a text in points per em, and its line spacing in parts of the font's own.
pub const SIZES: RangeInclusive<f32> = 8.0..=1600.0;
pub const LEADS: RangeInclusive<f32> = 0.6..=4.0;

/// A text, and a row of one, for as long as the font is open: neither is written into the font. Each is given once by the
/// state ([`Ids`]), on whatever side and in whatever font, so that what is meant for one that is gone finds no other one.
pub type TextId = u64;
pub type RowId = u64;
/// A row that has no number yet: [`Stack`] gives it one as it takes the text.
const UNNAMED: RowId = 0;

/// The next number the state gives. None is given twice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ids(u64);

impl Default for Ids {
    fn default() -> Self {
        Ids(1)
    }
}

impl Ids {
    /// The number that is given next.
    pub fn next(&self) -> u64 {
        self.0
    }

    pub(crate) fn give(&mut self) -> u64 {
        let id = self.0;
        self.0 = self.0.saturating_add(1);
        id
    }

    /// The number `wanted`, which somebody read from [`Ids::next`] on, or the next one where that was given meanwhile.
    pub(crate) fn give_as(&mut self, wanted: Option<u64>) -> u64 {
        self.0 = self.0.max(wanted.unwrap_or(0));
        self.give()
    }
}

/// What a change of the texts is made with.
pub struct With<'a> {
    pub ids: &'a mut Ids,
    /// The font the texts are of, as it is now.
    pub font: &'a Font,
    /// The number of its newest undo step.
    pub font_step: u64,
}

/// What texts are read with ([`read_texts`]).
pub struct Reader<'a> {
    pub font: &'a Font,
    pub map: &'a Charmap,
    /// The axis that counts for a text of a build in which each line had a place on one axis only.
    pub along: Option<usize>,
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

/// A place as a file holds it. Older builds find it by the name.
pub fn write_at(at: &Stand, font: &Font) -> Value {
    let master = at.master().and_then(|id| font.master(id).ok());
    let name = master.map_or("", |master| font.master_name(master));
    let mut out = json!({ "name": name, "at": at.values() });
    if let Some(out) = out.as_object_mut() {
        if let Some(master) = master {
            out.insert("master".into(), json!(master.id));
        }
        // The place counts on every axis. In a font of older builds only the weight did, and the lines stood at one place.
        if at.values().len() > 1 {
            out.insert("axes".into(), json!(true));
        }
    }
    out
}

/// The place that [`write_at`] or an older build wrote, as the font can show it. The value is untrusted.
pub fn read_at(value: &Value, with: &Reader<'_>) -> Option<Stand> {
    let font = with.font;
    let object = value.as_object()?;
    let text = |key: &str| object.get(key).and_then(Value::as_str);
    let named = |name: &str| font.masters.iter().find(|master| font.master_name(master) == name);
    let master = text("master").and_then(|id| font.master(id).ok()).or_else(|| text("name").filter(|name| !name.is_empty()).and_then(named));
    let master = master.map(|master| master.id.clone());
    let values = object.get("at").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    if values.len() != font.axes.len() || values.is_empty() {
        // Written in a font with other axes.
        return Some(master.and_then(|id| Stand::at_master(font, &id)).unwrap_or_else(|| Stand::home(font)));
    }
    let whole = values.len() == 1 || object.get("axes").and_then(Value::as_bool) == Some(true);
    // One that was written before each line had its own place on every axis has its weight where the font starts from.
    let counts = |i: usize| whole || with.along == Some(i);
    let values = values.iter().enumerate().map(|(i, v)| v.as_f64().filter(|_| counts(i)).unwrap_or(f64::NAN)).collect();
    Some(Stand::new(values, master).settled(font))
}

/// What a line has instead of its text's.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Own {
    at: Option<Stand>,
    features: Option<Vec<String>>,
}

impl Own {
    pub fn new(at: Option<Stand>, features: Option<Vec<String>>) -> Own {
        Own { at, features }
    }

    fn is_empty(&self) -> bool {
        self.at.is_none() && self.features.is_none()
    }
}

/// A text: lines under each other that look alike.
#[derive(Clone, Debug, PartialEq)]
pub struct Text {
    pub id: TextId,
    /// What is typed, the caret and the selection. Change it with [`Text::replace`], which keeps [`Text::own`] in step.
    pub items: Items,
    /// The place of its lines on every axis of the font. No other text moves it, and only [`Stack::move_to`], [`Stack::drag_to`]
    /// and a change of the font change it once the text is on a canvas.
    at: Stand,
    /// What single lines have of their own, by their number.
    own: BTreeMap<usize, Own>,
    /// How often its lines were moved on the axes, or came back at another place: with the id it says which places are meant.
    moves: u64,
    /// One for each of its lines, from top to bottom. A line keeps its own wherever it goes: into another text, and back with a
    /// step that is taken back.
    ids: Vec<RowId>,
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
    /// Nobody wrote it: it is a word the font is shown with ([`Stack::opened`]).
    pub given: bool,
}

impl Text {
    pub fn new(items: Vec<Item>, at: Stand, size: f32) -> Text {
        let mut text = Text {
            id: 0,
            items: Items::new(),
            at,
            own: BTreeMap::new(),
            moves: 0,
            ids: vec![UNNAMED],
            size: sized(size, 1.0).0,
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

    /// The same text whose lines have `own` of their own, from top to bottom. For a text that is made to be shown.
    pub fn with_own(mut self, own: impl IntoIterator<Item = Own>) -> Text {
        let rows = self.ids.len();
        self.own = own.into_iter().take(rows).enumerate().filter(|(_, own)| !own.is_empty()).collect();
        self.fold();
        self
    }

    /// The same text with every line at `at`. For a text that is made to be shown.
    pub fn standing(mut self, at: Stand) -> Text {
        self.own.values_mut().for_each(|own| own.at = None);
        self.own.retain(|_, own| !own.is_empty());
        Text { at, ..self }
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

    /// No line has a number: this text is another one than that it was made from.
    fn renamed(mut self) -> Text {
        self.ids.iter_mut().for_each(|id| *id = UNNAMED);
        self
    }

    /// The place of the text on the axes: that of each line without one of its own.
    pub fn at(&self) -> &Stand {
        &self.at
    }

    /// The place of a line on the axes.
    pub fn at_of(&self, row: usize) -> &Stand {
        self.own.get(&row).and_then(|own| own.at.as_ref()).unwrap_or(&self.at)
    }

    /// Whether a line has a place of its own.
    pub fn has_own_places(&self) -> bool {
        self.own.values().any(|own| own.at.is_some())
    }

    /// The places of the lines, from top to bottom.
    pub fn places(&self) -> impl Iterator<Item = &Stand> {
        (0..self.ids.len()).map(|row| self.at_of(row))
    }

    /// Gives a line the place `to`: of its own, where any line has one.
    fn set_row(&mut self, row: usize, to: Stand) {
        if self.has_own_places() {
            self.own.entry(row).or_default().at = Some(to);
        } else {
            self.at = to;
        }
    }

    /// Takes every line to `to` on the axes on which all of them agree.
    fn go_along(&mut self, to: &Stand, font: &Font) {
        if !self.has_own_places() {
            self.at = to.clone();
            return;
        }
        let agreed: Vec<usize> = (0..to.values().len()).filter(|i| agree(self.places(), *i).is_some()).collect();
        let along = |at: &Stand| {
            let wanted = agreed.iter().filter_map(|i| Some((*i, *to.values().get(*i)?)));
            moved(at, wanted, to, font)
        };
        self.at = along(&self.at);
        for at in self.own.values_mut().filter_map(|own| own.at.as_mut()) {
            *at = along(at);
        }
    }

    /// The only line of a text has the place of the text.
    fn fold(&mut self) {
        if self.ids.len() == 1
            && let Some(at) = self.own.get_mut(&0).and_then(|own| own.at.take())
        {
            (self.at, self.moves) = (at, self.moves + 1);
            self.own.retain(|_, own| !own.is_empty());
        }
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

    /// Gives a line other features: its own where it has some, else those of the text.
    pub fn set_features_of(&mut self, row: usize, new: Vec<String>) {
        match self.own.get_mut(&row).and_then(|own| own.features.as_mut()) {
            Some(own) => *own = new,
            None => self.features = new,
        }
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
            self.ids.splice(from..to, std::iter::repeat_n(UNNAMED, new));
            let own = std::mem::take(&mut self.own);
            let here = own.get(&row).cloned();
            let stays = own.into_iter().filter(|(at, _)| *at <= row || *at > row + gone);
            self.own = stays.map(|(at, own)| (if at <= row { at } else { at - gone + new }, own)).collect();
            if let Some(here) = here {
                self.own.extend((row + 1..=row + new).map(|at| (at, here.clone())));
            }
            self.fold();
        }
        true
    }

    /// Breaks every line that is longer than a line can be, at its last space within reach.
    pub fn wrap(&mut self) {
        let caret = self.items.cursor();
        while let Some(long) = self.rows().into_iter().find(|row| row.len() > MAX_LINE) {
            let room = self.items.items().get(long.start..long.start + MAX_LINE).unwrap_or_default();
            let space = room.iter().rposition(|item| matches!(item, Item::Glyph { typed: Some(' '), .. } | Item::Missing(' ')));
            let (cut, gone) = space.filter(|at| *at > 0).map_or((long.start + MAX_LINE, 0), |at| (long.start + at, 1));
            if !self.replace(cut..cut + gone, vec![Item::LineBreak]) {
                break;
            }
        }
        let caret = caret.min(self.items.len());
        self.items.set_cursor(caret);
    }

    /// The empty text that stays where this one was the last.
    fn emptied(&self, id: TextId) -> Text {
        Text { id, lead: self.lead, heights: self.heights, ..Text::new(Vec::new(), self.at.clone(), self.size) }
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
        text.fold();
        text
    }

    /// The same text with each of its places where `to` says, which gets the line, or `None` for that of the text.
    fn with_places(&self, to: impl Fn(Option<RowId>, &Stand) -> Stand) -> Text {
        let mut text = self.clone();
        text.at = to(None, &self.at);
        for (row, own) in &mut text.own {
            if let Some(at) = &mut own.at {
                *at = to(self.ids.get(*row).copied(), at);
            }
        }
        text
    }

    /// This text of a step in the place of `now`, which is the same one as it is now: with the words of the step, and looking
    /// as it does now. A line that is there now keeps its place. One that comes back has its own, but where it agreed on an axis
    /// with the others then, and they agree now, it goes along with them.
    fn come_back(&self, now: &Text, font: &Font) -> Text {
        let there: Vec<Option<&Stand>> = self.ids.iter().map(|id| now.row_with(*id).map(|row| now.at_of(row))).collect();
        let mut others: Vec<(&Stand, &Stand)> = there.iter().enumerate().filter_map(|(row, now)| Some((self.at_of(row), (*now)?))).collect();
        if others.is_empty() {
            others.push((&self.at, &now.at));
        }
        let back = |then: &Stand| {
            let agreed = |i: usize| {
                let v = then.values().get(i)?;
                others.iter().all(|(then, _)| then.values().get(i).is_some_and(|other| (other - v).abs() < APART)).then_some(())?;
                Some((i, agree(others.iter().map(|(_, now)| *now), i)?))
            };
            let Some((_, first)) = others.first() else { return then.clone() };
            if then.values().is_empty() {
                // Without axes there is only the master.
                let one = others.iter().all(|(was, now)| *was == then && now == first);
                return if one { (*first).clone() } else { then.clone() };
            }
            moved(then, (0..then.values().len()).filter_map(agreed), first, font)
        };
        let places: Vec<Stand> = there.iter().enumerate().map(|(row, now)| now.cloned().unwrap_or_else(|| back(self.at_of(row)))).collect();
        let mut text = Text {
            items: self.items.clone(),
            own: self.own.clone(),
            ids: self.ids.clone(),
            given: self.given,
            moves: now.moves + u64::from(there.contains(&None)),
            ..now.clone()
        };
        for (row, place) in places.into_iter().enumerate() {
            text.own.entry(row).or_default().at = Some(place).filter(|place| *place != text.at);
        }
        text.own.retain(|_, own| !own.is_empty());
        text.fold();
        text
    }

    /// The same text with `room` between its lines for the numbers under the letters.
    pub fn with_numbers(self, room: f32) -> Text {
        Text { lead: (1.0 + room / self.size).min(*LEADS.end()), ..self }
    }

    /// As the record holds it.
    pub fn saved(&self, codes: &Codes<'_>) -> Value {
        let font = codes.font;
        let mut out = json!({
            "text": spell_in(self.items.items(), Some(codes)), "weight": write_at(&self.at, font), "size": self.size, "lead": self.lead,
            "heights": self.heights, "black": self.black, "features": self.features, "rtl": self.rtl, "language": self.language, "plain": self.plain,
        });
        let lines: Map<String, Value> = self
            .own
            .iter()
            .map(|(row, own)| (row.to_string(), json!({ "weight": own.at.as_ref().map(|at| write_at(at, font)), "features": own.features })))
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

    fn read(value: &Value, with: &Reader<'_>, limit: usize) -> Option<Text> {
        let items = parse_prefix(with.map, value.get("text")?.as_str()?, limit).map(|(items, _)| items).unwrap_or_default();
        let number = |key: &str, range: &RangeInclusive<f32>, or: f32| {
            let n = value.get(key).and_then(Value::as_f64).map(|v| v as f32).filter(|v| v.is_finite());
            n.unwrap_or(or).clamp(*range.start(), *range.end())
        };
        let at = |value: &Value| value.get("weight").and_then(|at| read_at(at, with));
        let mut text = Text::new(items, at(value).unwrap_or_else(|| Stand::home(with.font)), number("size", &SIZES, 120.0));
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
        text.fold();
        Some(text)
    }
}

/// The value on the axis `i` that all of `places` have; `None` where they differ or none has one.
fn agree<'p>(mut places: impl Iterator<Item = &'p Stand>, i: usize) -> Option<f64> {
    let first = *places.next()?.values().get(i)?;
    places.all(|at| at.values().get(i).is_some_and(|v| (v - first).abs() < APART)).then_some(first)
}

/// `at` with other values on some axes. Where that comes out at the place `to`, it is `to`, with the master meant there.
fn moved(at: &Stand, values: impl Iterator<Item = (usize, f64)>, to: &Stand, font: &Font) -> Stand {
    let new = values.fold(at.clone(), |at, (i, v)| at.with(i, v));
    if same(new.values(), at.values()) {
        return at.clone();
    }
    if same(new.values(), to.values()) {
        return to.clone();
    }
    Stand::new(new.values().to_vec(), None).settled(font)
}

/// A size and a line spacing that a text can have. What is no number is the least.
fn sized(size: f32, lead: f32) -> (f32, f32) {
    let fit = |v: f32, range: &RangeInclusive<f32>| if v.is_nan() { *range.start() } else { v.clamp(*range.start(), *range.end()) };
    (fit(size, &SIZES), fit(lead, &LEADS))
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

/// Items as one types them: a glyph without a character as `/name `, a slash as `/ `. [`parse_prefix`] reads it.
pub fn spell(items: &[Item]) -> String {
    spell_in(items, None)
}

/// A font that texts are written for.
pub struct Codes<'f> {
    font: &'f Font,
    /// The glyph each character stands for, once a typed letter asks for it.
    glyphs: OnceCell<HashMap<u32, &'f Arc<Glyph>>>,
}

impl<'f> Codes<'f> {
    pub fn of(font: &'f Font) -> Codes<'f> {
        Codes { font, glyphs: OnceCell::new() }
    }

    /// Whether the glyph `name` is there and `c` is another one's or nobody's.
    fn lost(&self, name: &str, c: char) -> bool {
        let font = self.font;
        let glyphs = self.glyphs.get_or_init(|| font.encoded_glyphs());
        font.glyph(name).is_some() && glyphs.get(&u32::from(c)).is_none_or(|glyph| glyph.name.as_str() != name)
    }

    /// Whether any of `items` is such a letter.
    fn loses(&self, items: &[Item]) -> bool {
        items.iter().any(|item| matches!(item, Item::Glyph { name, typed: Some(c) } if self.lost(name, *c)))
    }
}

/// [`spell`], where a typed letter whose character does not stand for its glyph any more goes by its name, as it shows.
fn spell_in(items: &[Item], codes: Option<&Codes<'_>>) -> String {
    let mut out = String::new();
    let lost = |name: &str, c: char| codes.is_some_and(|codes| codes.lost(name, c));
    for item in items {
        match item {
            Item::Glyph { name, typed: Some(c) } if lost(name, *c) => {
                out.push('/');
                out.push_str(name);
                out.push(' ');
            }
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
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    /// Who offers it: a tool's or a pane's id.
    pub by: &'static str,
    /// What it shows, by which its maker knows it: `V A`, `Every weight`.
    pub name: String,
    pub text: Text,
    /// The item to hold in it.
    pub hold: Option<usize>,
}

/// A text the font held when this canvas read it, or that a canvas noted in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Known {
    /// As the font holds it.
    there: Shared<Value>,
    /// The same as a text here. It goes along with the masters, axes and names of the font, as every text does.
    was: Shared<Text>,
    /// `was` went along since: the font is to hold that in the place of `there`.
    carried: bool,
    /// `was` as it is here while nobody changes it: of the size that suits the paper ([`Stack::fit`]).
    here: Shared<Text>,
    /// Another canvas took it out of the font.
    gone: bool,
}

impl Known {
    fn new(there: &Value, text: &Shared<Text>) -> Known {
        Known { there: Shared::new(there.clone()), was: Shared::clone(text), carried: false, here: Shared::clone(text), gone: false }
    }

    /// What the font is to hold for it while nobody changes it. As it stands there a typed letter would come back as another glyph once
    /// its character stands for that.
    fn held(&self, codes: &Codes<'_>) -> Value {
        if self.carried || codes.loses(self.was.items.items()) { self.was.saved(codes) } else { Value::clone(&self.there) }
    }
}

fn list(value: &Value) -> &[Value] {
    value.get("texts").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default()
}

/// What a canvas notes in a font ([`joined`]), as every canvas of the font is told of it ([`follow`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    /// What the font held.
    pub before: Value,
    /// What it holds from now on.
    pub now: Value,
    /// For each text of `now` the one of `before` that it is, `None` for one that comes in.
    from: Vec<Option<usize>>,
}

/// For each of `mine` the one of `known` that it is, which `here` has as they are saved. None is two of them. One that another canvas took
/// out is the very line that shows here still, and no other that is like it: that was typed since.
fn met(known: &[Known], here: &[Value], mine: &[(Value, &Shared<Text>)]) -> Vec<Option<usize>> {
    let mut free: Vec<(usize, &Known, &Value)> = known.iter().zip(here).enumerate().map(|(at, (known, here))| (at, known, here)).collect();
    let mut take = |saved: &Value, fits: &dyn Fn(&Known) -> bool| {
        let nth = free.iter().position(|(_, known, here)| *here == saved && fits(known))?;
        Some(free.remove(nth).0)
    };
    let mut met: Vec<Option<usize>> = mine.iter().map(|(saved, text)| take(saved, &|known: &Known| known.here.id == text.id)).collect();
    let is_there = |known: &Known| !known.gone;
    // Where one of two went elsewhere and the other one here, the one that is left is that of the font.
    for (at, (saved, _)) in met.iter_mut().zip(mine) {
        let gone = at.and_then(|at| known.get(at)).is_some_and(|known| known.gone);
        if gone && let Some(other) = take(saved, &is_there) {
            *at = Some(other);
        }
    }
    for (at, (saved, _)) in met.iter_mut().zip(mine).filter(|(at, _)| at.is_none()) {
        *at = take(saved, &is_there);
    }
    met
}

/// For each of `there` the one of `known` that stands there in the font: as it was noted last, or as it is `held` now, for the font can be
/// an earlier version again. None is two of them. Names that were exchanged can make one of the other: what was noted counts first, unless
/// more of them are found the other way.
fn stood(known: &[Known], held: &[Value], there: &[Value]) -> Vec<Option<usize>> {
    let pair = |held_first: bool| {
        let mut free: Vec<(usize, &Known, &Value)> = known.iter().zip(held).enumerate().map(|(at, (known, held))| (at, known, held)).collect();
        free.retain(|(_, known, _)| !known.gone);
        let mut stood = vec![None; there.len()];
        for by_held in [held_first, !held_first] {
            for (at, text) in stood.iter_mut().zip(there).filter(|(at, _)| at.is_none()) {
                let nth = free.iter().position(|(_, known, held)| if by_held { *held == text } else { *known.there == *text });
                *at = nth.map(|nth| free.remove(nth).0);
            }
        }
        (stood, free.len())
    };
    let ((noted, missed), (again, missed_again)) = (pair(false), pair(true));
    if missed_again < missed { again } else { noted }
}

/// The texts for `font` to hold that holds `there`, from a canvas that has `mine` ([`Stack::kept`]) and knew `known`. Of texts that are
/// the same the font gets as many more or fewer as there are here than this canvas knew:
///
/// - what is new or changed here comes in, also beside another one like it;
/// - what is as it was here stays, unless another canvas took it out or changed it;
/// - what the font has besides, which another canvas noted, stays too.
///
/// So a text that was changed on two canvases is there twice, and one that was taken out on one of them and left alone on
/// the other is gone. The order is the one here. A word nobody wrote goes beside a text somebody did.
pub fn joined(font: &Font, known: &[Known], mine: &[Shared<Text>], there: &Value) -> Note {
    let codes = Codes::of(font);
    let mine: Vec<(Value, &Shared<Text>)> = mine.iter().map(|text| (text.saved(&codes), text)).collect();
    let here: Vec<Value> = known.iter().map(|known| known.here.saved(&codes)).collect();
    let held: Vec<Value> = known.iter().map(|known| known.held(&codes)).collect();
    let mut texts: Vec<(Value, Option<usize>)> = Vec::new();
    for ((saved, _), at) in mine.iter().zip(met(known, &here, &mine)) {
        // A copy of a known text is written as that one is.
        let like = at.or_else(|| here.iter().position(|here| here == saved));
        if at.and_then(|at| known.get(at)).is_none_or(|known| !known.gone) {
            texts.push((like.and_then(|at| held.get(at)).unwrap_or(saved).clone(), None));
        }
    }
    let own = texts.len();
    for (nth, (text, at)) in list(there).iter().zip(stood(known, &held, list(there))).enumerate() {
        if let Some(held) = at.and_then(|at| held.get(at)) {
            // It is among those from here, or was taken out here.
            if let Some((_, from)) = texts.iter_mut().take(own).find(|(text, from)| from.is_none() && text == held) {
                *from = Some(nth);
            }
        } else {
            let like = known.iter().zip(&held).find(|(known, _)| !known.gone && *known.there == *text);
            texts.push((like.map_or(text, |(_, held)| held).clone(), Some(nth)));
        }
    }
    let written = |text: &Value| text.get("given").and_then(Value::as_bool) != Some(true);
    if texts.iter().any(|(text, _)| written(text)) {
        texts.retain(|(text, _)| written(text));
    }
    let (now, from): (Vec<Value>, Vec<Option<usize>>) = texts.into_iter().unzip();
    Note { before: there.clone(), now: json!({ "texts": now }), from }
}

/// Where a known text is in the font while [`follow`] goes through a note.
#[derive(Clone, Copy, PartialEq)]
enum Place<'a> {
    /// It stood there before, as this.
    Stood(&'a Value),
    /// It did not, though no canvas took it out.
    Absent,
    /// Another canvas had taken it out.
    Away,
    /// The note is worked in.
    Told,
}

struct Entry<'a> {
    known: Known,
    held: Value,
    /// The text here that is this one. Without one it was taken out here.
    shows: Option<&'a Shared<Text>>,
    place: Place<'a>,
}

impl Entry<'_> {
    fn stood_as(&self, text: &Value) -> bool {
        matches!(self.place, Place::Stood(there) if there == text)
    }

    /// The font has it, as `text`.
    fn stands(&mut self, text: &Value) {
        self.known.carried = *text != self.held;
        self.known.there = Shared::new(text.clone());
        (self.known.gone, self.place) = (false, Place::Told);
    }

    /// The font has it no longer. While it shows here it is known as one that is gone, so that no save brings it back.
    fn goes(&mut self) {
        (self.known.gone, self.place) = (true, Place::Told);
    }

    /// What is known of it from now on. Of one that is gone from the font there is nothing to know unless that very line shows here:
    /// another one like it was typed since.
    fn told(mut self) -> Option<Known> {
        match self.shows {
            Some(text) if !self.known.gone || text.id == self.known.here.id => self.known.here = Shared::clone(text),
            _ if self.known.gone => return None,
            _ => {}
        }
        Some(self.known)
    }
}

/// Brings `known` up to date for a canvas that has `mine`, after a canvas noted `note` in `font`. A canvas that notes its texts once more
/// then changes nothing.
pub fn follow(font: &Font, known: &mut Vec<Known>, mine: &[Shared<Text>], note: &Note) {
    let (before, now) = (list(&note.before), list(&note.now));
    let codes = Codes::of(font);
    let mine: Vec<(Value, &Shared<Text>)> = mine.iter().map(|text| (text.saved(&codes), text)).collect();
    let here: Vec<Value> = known.iter().map(|known| known.here.saved(&codes)).collect();
    let held: Vec<Value> = known.iter().map(|known| known.held(&codes)).collect();
    let (met, stood) = (met(known, &here, &mine), stood(known, &held, before));

    // The texts here that are none of the known ones. Each as the font gets it, and with what it is written as.
    let mut new: Vec<(Value, &Shared<Text>, Shared<Text>)> = Vec::new();
    for ((saved, text), _) in mine.iter().zip(&met).filter(|(_, at)| at.is_none()) {
        let like = here.iter().position(|here| here == saved).and_then(|at| known.get(at));
        let was = like.map_or(*text, |like| &like.was);
        new.push((like.map_or_else(|| saved.clone(), |like| like.held(&codes)), *text, Shared::clone(was)));
    }
    let mut entries: Vec<Entry> = Vec::new();
    for (at, (known, held)) in std::mem::take(known).into_iter().zip(held).enumerate() {
        let there = stood.iter().position(|stood| *stood == Some(at)).and_then(|nth| before.get(nth));
        let place = if known.gone { Place::Away } else { there.map_or(Place::Absent, Place::Stood) };
        let shows = met.iter().position(|met| *met == Some(at)).and_then(|nth| mine.get(nth)).map(|(_, text)| *text);
        let mut entry = Entry { known, held, shows, place };
        if entry.shows.is_none()
            && !entry.known.gone
            && let Some(nth) = new.iter().position(|(text, ..)| *text == entry.held)
        {
            // It was taken out and written again.
            entry.shows = Some(new.remove(nth).1);
        }
        // Of one that is neither here nor in the font there is nothing left to say.
        if entry.shows.is_some() || there.is_some() {
            entries.push(entry);
        }
    }

    // Texts of the font that are the same can't be told from each other: of those, one goes that was taken out here too, else one that
    // this canvas never had, else one that shows here.
    let mut same: Vec<&Value> = Vec::new();
    for entry in &entries {
        if let Place::Stood(text) = entry.place
            && !same.contains(&text)
        {
            same.push(text);
        }
    }
    for text in same {
        let from = now.iter().zip(&note.from).filter(|(_, from)| from.and_then(|nth| before.get(nth)) == Some(text));
        let mut stay: Vec<&Value> = from.map(|(now, _)| now).collect();
        let had = before.iter().filter(|before| *before == text).count();
        let own = entries.iter().filter(|entry| entry.stood_as(text)).count();
        let taken = entries.iter().filter(|entry| entry.stood_as(text) && entry.shows.is_none()).count();
        let lost = had.saturating_sub(stay.len());
        entries.iter_mut().filter(|entry| entry.stood_as(text) && entry.shows.is_none()).take(lost).for_each(Entry::goes);
        let lost = lost.saturating_sub(taken).saturating_sub(had.saturating_sub(own));
        entries.iter_mut().rev().filter(|entry| entry.stood_as(text)).take(lost).for_each(Entry::goes);
        // The canvas that noted them wrote those it knew as they are now, and left the others as they stood.
        for now in [true, false] {
            for entry in entries.iter_mut().filter(|entry| entry.stood_as(text)) {
                let wanted = if now { &entry.held } else { text };
                if let Some(nth) = stay.iter().position(|text| *text == wanted) {
                    entry.stands(stay.swap_remove(nth));
                }
            }
        }
        entries.iter_mut().filter(|entry| entry.stood_as(text)).for_each(Entry::goes);
    }

    // What comes in is what the font had lost, else what is new here, else one that another canvas had taken out.
    let mut added: Vec<Known> = Vec::new();
    for (text, _) in now.iter().zip(&note.from).filter(|(_, from)| from.is_none()) {
        if let Some(entry) = entries.iter_mut().find(|entry| entry.place == Place::Absent && entry.held == *text) {
            entry.stands(text);
        } else if let Some(nth) = new.iter().position(|(new, ..)| new == text) {
            let (_, here, was) = new.remove(nth);
            added.push(Known { here: Shared::clone(here), ..Known::new(text, &was) });
        } else if let Some(entry) = entries.iter_mut().find(|entry| entry.place == Place::Away && entry.held == *text) {
            entry.stands(text);
        }
    }
    known.extend(entries.into_iter().filter_map(Entry::told));
    known.append(&mut added);
}

/// The person's texts before a step, and the number of the font's newest undo step then.
#[derive(Clone, Debug, PartialEq)]
struct Step {
    texts: Shared<Vec<Shared<Text>>>,
    font_step: u64,
    /// The text whose size or line spacing the step changed. Other steps leave both as they are.
    measured: Option<TextId>,
}

/// A value of a line that is being dragged. The line shows it, and is still at the place it had: a save writes that one.
#[derive(Clone, Debug, PartialEq)]
struct Drag {
    text: TextId,
    row: RowId,
    /// The text as it was before.
    from: Shared<Text>,
}

/// What [`Stack::look`] changes about a text.
#[derive(Clone, Debug, PartialEq)]
pub enum Look {
    Heights(bool),
    Black(bool),
    Plain(bool),
    /// The features of a row: its own where it has some, else those of the text.
    Features(usize, Vec<String>),
    Direction(Option<bool>),
    Language(Option<String>),
    /// The size and the line spacing, without a step.
    Size(f32, f32),
    /// Items in the place of a range. They belong to a step of the font, with which they come and go.
    Instead(Range<usize>, Vec<Item>),
}

/// The texts of a canvas.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stack {
    mine: Vec<Shared<Text>>,
    strip: Option<Offer>,
    /// Offers that became texts of the person's, for a step back to offer them again.
    taken: Vec<Offer>,
    done: Vec<Step>,
    undone: Vec<Step>,
    /// The text one types in: what is typed there goes on with the last step.
    typing: Option<TextId>,
    /// The text whose size or line spacing is being dragged: that goes on with the last step ([`Stack::measured`]).
    measuring: Option<TextId>,
    /// The person changed something since the texts were read.
    changed: bool,
    /// The texts are words the font is shown with until somebody writes ([`Stack::opened`]).
    words: bool,
    /// What the font is known to hold ([`joined`]).
    pub known: Shared<Vec<Known>>,
    drag: Option<Drag>,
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
    pub fn mine(&self) -> &[Shared<Text>] {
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

    /// Begins a step.
    fn step(&mut self, with: &mut With<'_>) {
        self.end_drag(with);
        self.undone.clear();
        self.done.push(Step { texts: Shared::new(self.mine.clone()), font_step: with.font_step, measured: None });
        if self.done.len() > MAX_STEPS {
            self.done.remove(0);
        }
        (self.typing, self.measuring) = (None, None);
        self.changed = true;
        self.revision += 1;
    }

    /// Gives every row that has none a number. Each change that can make rows ends with it.
    fn name(&mut self, ids: &mut Ids) {
        let unnamed = |text: &Text| text.ids.contains(&UNNAMED);
        let mut give = |text: &mut Text| text.ids.iter_mut().filter(|id| **id == UNNAMED).for_each(|id| *id = ids.give());
        for text in self.mine.iter_mut().filter(|text| unnamed(text)) {
            give(Shared::make_mut(text));
        }
        if let Some(offer) = self.strip.as_mut().filter(|offer| unnamed(&offer.text)) {
            give(&mut offer.text);
        }
    }

    /// Changes how a text looks. No step.
    pub fn look(&mut self, with: &mut With<'_>, id: TextId, look: &Look) {
        self.end_drag(with);
        let Some(old) = self.get(id) else { return };
        let mut new = old.clone();
        match look {
            Look::Heights(on) => new.heights = *on,
            Look::Black(on) => new.black = *on,
            Look::Plain(on) => new.plain = *on,
            Look::Features(row, features) => new.set_features_of(*row, features.iter().take(MAX_FEATURES).cloned().collect()),
            Look::Direction(rtl) => new.rtl = *rtl,
            Look::Language(key) => new.language = key.clone().filter(|key| key.len() <= MAX_KEY),
            Look::Size(size, lead) => (new.size, new.lead) = sized(*size, *lead),
            Look::Instead(range, items) => {
                let more = items.len().saturating_sub(range.len());
                if more > MAX_LETTERS.saturating_sub(self.letters()) || !new.replace(range.clone(), items.clone()) {
                    return;
                }
            }
        }
        if new != *old {
            self.changed |= self.is_mine(id);
            self.put_places(new);
            self.name(with.ids);
        }
    }

    fn is_mine(&self, id: TextId) -> bool {
        self.mine.iter().any(|text| text.id == id)
    }

    /// `text` as this font can show it. Every place that comes in goes through here or through [`read_at`].
    fn fitted(text: &Text, font: &Font) -> Text {
        text.with_places(|_, at| at.clone().settled(font))
    }

    /// Puts `new` in the place of the text it was made of.
    fn put_places(&mut self, new: Text) {
        if let Some(offer) = self.strip.as_mut().filter(|offer| offer.text.id == new.id) {
            offer.text = new;
        } else if let Some(text) = self.mine.iter_mut().find(|text| text.id == new.id) {
            *text = Shared::new(new);
        }
        self.revision += 1;
        self.looks += 1;
    }

    /// Takes a line to another place on the axes: the only way there is. Lines of one text that have places of their own go
    /// together on the axes on which all of them agree. Then a line that stands at `to` is the one to go on with, and where none
    /// does, `row` goes there. Returns that line; `None`, and nothing happens, for a line that is gone.
    pub fn move_to(&mut self, with: &mut With<'_>, id: TextId, row: RowId, to: Stand) -> Option<RowId> {
        self.end_drag(with);
        let old = self.get(id)?;
        let at = old.row_with(row)?;
        let to = to.settled(with.font);
        let mut text = old.clone();
        text.go_along(&to, with.font);
        let there = |row: &usize| *text.at_of(*row) == to;
        let held = Some(at).filter(there).or_else(|| (0..text.ids.len()).find(there));
        if held.is_none() {
            text.set_row(at, to);
        }
        let row = text.row_id(held.unwrap_or(at));
        if !old.places().eq(text.places()) {
            text.moves += 1;
            self.changed |= self.is_mine(id);
            self.put_places(text);
        }
        row
    }

    /// Shows a line at `to` while a value of it is dragged, whatever lines stand there. [`Stack::end_drag`] moves it.
    pub fn drag_to(&mut self, with: &mut With<'_>, id: TextId, row: RowId, to: Stand) {
        if self.drag.as_ref().is_some_and(|drag| (drag.text, drag.row) != (id, row)) {
            self.end_drag(with);
        }
        let Some(from) = self.drag.as_ref().map(|drag| Shared::clone(&drag.from)).or_else(|| self.get(id).cloned().map(Shared::new)) else { return };
        let Some(at) = from.row_with(row) else { return };
        let to = to.settled(with.font);
        let mut text = Text::clone(&from);
        text.go_along(&to, with.font);
        if *text.at_of(at) != to {
            text.set_row(at, to);
        }
        let shows = self.get(id).is_some_and(|now| now.places().eq(text.places()));
        self.drag = Some(Drag { text: id, row, from });
        if !shows {
            self.put_places(text);
        }
    }

    /// The line and row whose value is being dragged.
    pub fn dragged(&self) -> Option<(TextId, RowId)> {
        self.drag.as_ref().map(|drag| (drag.text, drag.row))
    }

    /// The button is up: the line that was dragged moves to where it shows, as [`Stack::move_to`] does it. Returns the line to go
    /// on with.
    pub fn end_drag(&mut self, with: &mut With<'_>) -> Option<(TextId, RowId)> {
        let (id, row, to) = self.back_from_drag()?;
        Some((id, self.move_to(with, id, row, to)?))
    }

    /// The dragged line goes back to where it was.
    pub fn cancel_drag(&mut self) {
        self.back_from_drag();
    }

    /// The font changes under a line that is dragged: it moves to where it shows, which was a place of the font until now. Returns
    /// the line.
    pub(crate) fn settle_drag(&mut self) -> Option<(TextId, RowId)> {
        let drag = self.drag.take()?;
        let shown = self.get(drag.text)?;
        if !shown.places().eq(drag.from.places()) {
            let text = Text { moves: drag.from.moves + 1, ..shown.clone() };
            self.changed |= self.is_mine(drag.text);
            self.put_places(text);
        }
        Some((drag.text, drag.row))
    }

    fn back_from_drag(&mut self) -> Option<(TextId, RowId, Stand)> {
        let drag = self.drag.take()?;
        let shown = self.get(drag.text)?;
        let to = shown.at_of(shown.row_with(drag.row)?).clone();
        self.put_places(Text::clone(&drag.from));
        Some((drag.text, drag.row, to))
    }

    /// `text` where it stands while no value of it is dragged.
    fn at_rest<'t>(&'t self, text: &'t Shared<Text>) -> &'t Shared<Text> {
        self.drag.as_ref().filter(|drag| drag.text == text.id).map_or(text, |drag| &drag.from)
    }

    /// Every text there is, also in the steps one can take back and as the font is known to hold it.
    fn all(&self) -> impl Iterator<Item = &Text> {
        let steps = self.done.iter().chain(&self.undone).flat_map(|step| step.texts.iter());
        let known = self.known.iter().flat_map(|known| [&known.was, &known.here]);
        steps.chain(&self.mine).chain(known).map(|text| &**text).chain(self.strip.iter().map(|offer| &offer.text))
    }

    /// Adds where every text stands to `places`.
    pub(crate) fn note_places(&self, places: &mut Places) {
        for text in self.all() {
            let slot = places.texts.entry((text.id, text.moves));
            let noted = slot.or_insert_with(|| TextPlaces { at: text.at.clone(), rows: BTreeMap::new() });
            noted.rows.extend(text.own.iter().filter_map(|(row, own)| Some((text.row_id(*row)?, own.at.clone()?))));
        }
    }

    /// Takes the place of each text and row that [`Stack::all`] gives to where `to` says. It gets the place noted
    /// for it, if there is one, and the place now.
    pub(crate) fn carry_places(&mut self, known: Option<&Places>, to: impl Fn(Option<&Stand>, &Stand) -> Stand) {
        self.each(|text| {
            let noted = known.and_then(|places| places.texts.get(&(text.id, text.moves)));
            text.with_places(|row, at| {
                let there = noted.and_then(|places| match row {
                    Some(row) => places.rows.get(&row),
                    None => Some(&places.at),
                });
                to(there, at)
            })
        });
    }

    /// The letters of the font have other names. The texts go on showing them, those of the steps too.
    pub(crate) fn rename(&mut self, names: &Names<'_>) {
        let renamed = |text: &Text| {
            let mut new = text.clone();
            // One that is gone stays written.
            names::rename(&mut new.items, names, names::Taken::Stay);
            new
        };
        let before = self.revision;
        self.each(renamed);
        // Nothing was typed: the view does not go to the caret.
        self.looks += self.revision.saturating_sub(before);
        for offer in &mut self.taken {
            offer.text = renamed(&offer.text);
        }
    }

    /// Changes each text that [`Stack::all`] gives. That is no step.
    fn each(&mut self, new: impl Fn(&Text) -> Text) {
        // A text that several steps have is one still. The old ones are kept until the end, so that no new one has their address.
        let mut seen: HashMap<*const Text, (Shared<Text>, Shared<Text>)> = HashMap::new();
        let mut swap = |text: &mut Shared<Text>| {
            let (_, there) = seen.entry(Shared::as_ptr(text)).or_insert_with(|| {
                let there = new(text);
                (Shared::clone(text), if there == **text { Shared::clone(text) } else { Shared::new(there) })
            });
            let other = !Shared::ptr_eq(text, there);
            *text = Shared::clone(there);
            other
        };
        let mut changed = false;
        for text in &mut self.mine {
            changed |= swap(text);
        }
        for step in self.done.iter_mut().chain(&mut self.undone) {
            let mut texts = Vec::clone(&step.texts);
            let mut other = false;
            for text in &mut texts {
                other |= swap(text);
            }
            if other {
                step.texts = Shared::new(texts);
            }
        }
        // What the font is known to hold goes along, so that a text nobody changed stays known.
        let mut known = Vec::clone(&self.known);
        let mut other = false;
        for text in &mut known {
            let carried = swap(&mut text.was);
            text.carried |= carried;
            other |= swap(&mut text.here) || carried;
        }
        if other {
            self.known = Shared::new(known);
        }
        self.changed |= changed && !self.words;
        if let Some(offer) = &mut self.strip {
            let there = new(&offer.text);
            changed |= there != offer.text;
            offer.text = there;
        }
        self.revision += u64::from(changed);
    }

    /// Moves with every change of what stands in the texts, and not with a change of how they look.
    pub fn rewritten(&self) -> u64 {
        self.revision.saturating_sub(self.looks)
    }

    /// Gives a text another size or line spacing. Changes that follow each other in one text are one step until
    /// [`Stack::measured`].
    pub fn measure(&mut self, with: &mut With<'_>, id: TextId, size: f32, lead: f32) {
        self.end_drag(with);
        let (size, lead) = sized(size, lead);
        let Some(now) = self.get(id).filter(|text| (text.size, text.lead) != (size, lead)) else { return };
        if self.is_mine(now.id) && (self.measuring != Some(id) || self.done.last().is_none_or(|step| step.font_step != with.font_step)) {
            self.step(with);
            if let Some(step) = self.done.last_mut() {
                step.measured = Some(id);
            }
            self.measuring = Some(id);
        }
        self.look(with, id, &Look::Size(size, lead));
    }

    /// The button is up: the next size or line spacing is a step of its own.
    pub fn measured(&mut self) {
        self.measuring = None;
    }

    /// Whether the size or the line spacing of a text is on its way: the next one goes on with the step ([`Stack::measured`]).
    pub fn measuring(&self) -> bool {
        self.measuring.is_some()
    }

    /// Puts the caret of a text and the other end of its selection. It is no change of the text: nothing is laid out
    /// again and nothing is noted for a save.
    pub fn caret(&mut self, with: &mut With<'_>, id: TextId, anchor: usize, cursor: usize) {
        self.end_drag(with);
        let len = self.get(id).map_or(0, |text| text.items.len());
        let (anchor, cursor) = (anchor.min(len), cursor.min(len));
        if let Some(offer) = self.strip.as_mut().filter(|offer| offer.text.id == id) {
            offer.text.items.select(anchor, cursor);
        } else if let Some(text) = self.mine.iter_mut().find(|text| text.id == id)
            && (text.items.cursor() != cursor || text.items.selection() != (anchor.min(cursor)..anchor.max(cursor)))
        {
            Shared::make_mut(text).items.select(anchor, cursor);
            self.typing = None;
        }
    }

    /// Puts `items` in the place of `range` in a text, and breaks lines that are too long then. Changes that follow each other in
    /// one text are one step until [`Stack::rest`]. The offered text becomes the person's last one. `false`, with nothing
    /// changed, where the canvas has no room for so many letters; taking some out always works.
    pub fn write(&mut self, with: &mut With<'_>, id: TextId, range: Range<usize>, items: Vec<Item>) -> bool {
        self.end_drag(with);
        let Some(old) = self.get(id).filter(|_| !range.is_empty() || !items.is_empty()) else { return false };
        let (offered, len) = (!self.is_mine(id), old.items.len());
        let mut new = old.clone();
        if !new.replace(range, items) {
            return false;
        }
        new.wrap();
        new.given = false;
        let others = if offered { self.letters().saturating_add(len) } else { self.letters() };
        let more = new.items.len().saturating_sub(len);
        if (more > 0 && more > MAX_LETTERS.saturating_sub(others)) || (offered && self.mine.len() >= MAX_TEXTS) {
            return false;
        }
        if self.typing != Some(id) || self.done.last().is_none_or(|step| step.font_step != with.font_step) {
            self.step(with);
        }
        let Some(at) = self.place(id) else { return false };
        if let Some(text) = self.mine.get_mut(at) {
            *text = Shared::new(new);
        }
        self.name(with.ids);
        self.typing = Some(id);
        self.revision += 1;
        true
    }

    /// Typing stopped: what comes next is a step of its own.
    pub fn rest(&mut self) {
        self.typing = None;
    }

    /// Adds a text of the person's at `at` from the top, the last one without it. `None` when the canvas is full.
    pub fn add(&mut self, with: &mut With<'_>, text: &Text, at: Option<usize>) -> Option<TextId> {
        if self.mine.len() >= MAX_TEXTS || self.letters() + text.items.len() > MAX_LETTERS {
            return None;
        }
        self.step(with);
        let id = with.ids.give();
        let text = Text { id, moves: 0, ..Stack::fitted(text, with.font).renamed() };
        self.mine.insert(at.unwrap_or(usize::MAX).min(self.mine.len()), Shared::new(text));
        self.name(with.ids);
        Some(id)
    }

    /// The same text once more under the one it is a copy of.
    pub fn twice(&mut self, with: &mut With<'_>, id: TextId) -> Option<TextId> {
        self.end_drag(with);
        let at = self.mine.iter().position(|text| text.id == id)?;
        let text = Shared::clone(self.mine.get(at)?);
        self.add(with, &text, Some(at + 1))
    }

    /// Takes a text out. The last one leaves an empty one in its place: there is always one to write in. Returns the text
    /// that stands where it stood, or over it.
    pub fn remove(&mut self, with: &mut With<'_>, id: TextId) -> Option<TextId> {
        self.end_drag(with);
        let at = self.mine.iter().position(|text| text.id == id)?;
        self.step(with);
        let gone = self.mine.remove(at);
        if self.mine.is_empty() && self.strip.is_none() {
            self.mine.push(Shared::new(gone.emptied(with.ids.give())));
            self.name(with.ids);
        }
        self.texts().take(at + 1).last().map(|text| text.id)
    }

    /// Whether [`Stack::sweep`] would take something out.
    pub fn litter(&self, stays: Option<TextId>) -> bool {
        self.texts().count() > 1 && self.mine.iter().any(|text| text.items.is_empty() && Some(text.id) != stays)
    }

    /// Takes the empty texts out, except the one in use. That is no step: when nothing else happened since an empty text was
    /// made, the step that made it goes too.
    pub fn sweep(&mut self, with: &mut With<'_>, stays: Option<TextId>) {
        if !self.litter(stays) {
            return;
        }
        self.end_drag(with);
        let first = self.mine.first().cloned();
        self.mine.retain(|text| !text.items.is_empty() || Some(text.id) == stays);
        if self.mine.is_empty() && self.strip.is_none() {
            self.mine.extend(first);
        }
        let same = |step: &Step| step.texts.len() == self.mine.len() && step.texts.iter().zip(&self.mine).all(|(a, b)| Shared::ptr_eq(a, b));
        if self.done.last().is_some_and(same) {
            self.done.pop();
        }
        self.typing = None;
        self.revision += 1;
    }

    /// The offered text becomes the person's last one, in the step under way.
    fn adopt(&mut self) {
        let Some(offer) = self.strip.take() else { return };
        self.mine.push(Shared::new(offer.text.clone()));
        self.taken.retain(|old| old.text.id != offer.text.id);
        self.taken.push(offer);
        if self.taken.len() > MAX_STEPS {
            self.taken.remove(0);
        }
    }

    /// The place of a text among the person's. The offered one becomes the last of them.
    fn place(&mut self, id: TextId) -> Option<usize> {
        if self.strip.as_ref().is_some_and(|offer| offer.text.id == id) {
            self.adopt();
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
    pub fn split(&mut self, with: &mut With<'_>, id: TextId) -> Option<TextId> {
        self.end_drag(with);
        let text = self.get(id)?.clone();
        // An offered text becomes the person's with it.
        let offered = self.strip.as_ref().is_some_and(|offer| offer.text.id == id);
        if self.mine.len() + usize::from(offered) >= MAX_TEXTS {
            return None;
        }
        let (chosen, len) = (text.items.selection(), text.items.len());
        self.step(with);
        let at = self.place(id)?;
        let new = with.ids.give();
        if chosen.end == 0 && len > 0 {
            let mut empty = Text { id: new, given: false, ..text.renamed() };
            let _ = empty.replace(0..len, Vec::new());
            self.mine.insert(at, Shared::new(empty));
            self.name(with.ids);
            return Some(new);
        }
        let mut under = Text { id: new, ..text.cut(chosen.end..len) };
        under.items.set_cursor(0);
        let over = text.cut(0..chosen.start);
        // The line that was broken goes on over the break, and what stood behind it is a new one.
        if let Some(first) = under.ids.first_mut().filter(|first| over.ids.contains(&**first)) {
            *first = UNNAMED;
        }
        if let Some(slot) = self.mine.get_mut(at) {
            *slot = Shared::new(over);
        }
        self.mine.insert(at + 1, Shared::new(under));
        self.name(with.ids);
        Some(new)
    }

    /// Makes a line of its own of each row that the line breaks among the items `new` of a text begin, in the step that wrote
    /// them. The caret stands behind `new` and stays there. Empty rows between others are left out, and what the canvas has no
    /// room for stays as rows of the last line. Returns the line with the caret.
    pub fn part(&mut self, with: &mut With<'_>, id: TextId, new: Range<usize>) -> Option<TextId> {
        self.end_drag(with);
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
        let mut lines: Vec<Shared<Text>> = Vec::with_capacity(rows.len());
        for row in rows {
            let id = if lines.is_empty() { id } else { with.ids.give() };
            let mut line = Text { id, ..text.cut(row) };
            line.items.set_cursor(line.items.len().saturating_sub(behind));
            lines.push(Shared::new(line));
        }
        let last = lines.last()?.id;
        self.mine.splice(at..=at, lines);
        self.name(with.ids);
        self.revision += 1;
        Some(last)
    }

    /// Puts what stands in a text behind the one over it, which keeps its look. Returns that one, with the caret where the two
    /// meet. `None` for the first one.
    pub fn join(&mut self, with: &mut With<'_>, id: TextId) -> Option<(TextId, usize)> {
        self.end_drag(with);
        let mut whole = self.beside(id, -1)?.clone();
        let (under, rows) = self.get(id).map(|text| (text.items.items().to_vec(), text.ids.clone()))?;
        let (caret, last) = (whole.items.len(), whole.ids.len());
        if !whole.replace(caret..caret, under) {
            return None;
        }
        // The first line of the lower one goes on in the last of the upper one, and the others stay what they were.
        whole.ids.iter_mut().skip(last).zip(rows.into_iter().skip(1)).for_each(|(slot, id)| *slot = id);
        whole.wrap();
        whole.items.set_cursor(caret);
        whole.given = false;
        self.step(with);
        let at = self.place(id)?;
        self.mine.remove(at);
        let over = whole.id;
        if let Some(slot) = self.mine.iter_mut().find(|text| text.id == over) {
            *slot = Shared::new(whole);
        }
        self.name(with.ids);
        Some((over, caret))
    }

    /// Every letter of the person's texts from the first to the last, with its place.
    pub fn letters_in_order(&self) -> Vec<(TextId, usize, Item)> {
        let of = |text: &Shared<Text>| text.items.items().iter().cloned().enumerate().map(|(i, item)| (text.id, i, item)).collect::<Vec<_>>();
        self.mine.iter().flat_map(of).collect()
    }

    /// The first letter that is another one than in `before` ([`Stack::letters_in_order`]); the one before it in a text that is
    /// shorter now. Of several that came in, the first that is no space.
    pub fn changed_since(&self, before: &[(TextId, usize, Item)]) -> Option<Spot> {
        self.mine.iter().find_map(|text| {
            let (old, now) = (before.iter().filter(|(id, ..)| *id == text.id).map(|(.., item)| item), text.items.items());
            let same = old.clone().zip(now).take_while(|(a, b)| a == b).count();
            let had = old.count();
            if same == had && same == now.len() {
                return None;
            }
            let space = |item: &Item| matches!(item, Item::Glyph { typed: Some(c), .. } if c.is_whitespace());
            let come = now.iter().skip(same).take(now.len().saturating_sub(had));
            let item = if now.len() < had { same.saturating_sub(1) } else { same + come.take_while(|item| space(item)).count() };
            let item = if item < now.len() { item } else { same };
            (item < now.len()).then_some(Spot { text: text.id, item, nth: 0 })
        })
    }

    /// Moves a text `by` places down.
    pub fn shift(&mut self, with: &mut With<'_>, id: TextId, by: isize) {
        let Some(at) = self.mine.iter().position(|text| text.id == id) else { return };
        let to = at.saturating_add_signed(by).min(self.mine.len().saturating_sub(1));
        if to != at {
            self.step(with);
            let text = self.mine.remove(at);
            self.mine.insert(to, text);
        }
    }

    /// Offers a text under the others, in the place of the one offered last. Returns the letter to hold.
    pub fn offer(&mut self, with: &mut With<'_>, offer: &Offer) -> Option<Spot> {
        if self.drag.as_ref().is_some_and(|drag| self.strip.as_ref().is_some_and(|old| old.text.id == drag.text)) {
            self.drag = None;
        }
        let id = with.ids.give();
        let text = Text { id, moves: 0, ..Stack::fitted(&offer.text, with.font).renamed() };
        let spot = offer.hold.filter(|item| *item < text.items.len()).map(|item| Spot { text: id, item, nth: 0 });
        self.strip = Some(Offer { text, ..offer.clone() });
        self.name(with.ids);
        self.revision += 1;
        spot
    }

    /// The offered text becomes the person's last one, and keeps its id. `None` when there is none, or no room.
    pub fn keep(&mut self, with: &mut With<'_>) -> Option<TextId> {
        self.end_drag(with);
        let offered = &self.strip.as_ref()?.text;
        let (id, more) = (offered.id, offered.items.len());
        if self.mine.len() >= MAX_TEXTS || self.letters() + more > MAX_LETTERS {
            return None;
        }
        self.step(with);
        self.adopt();
        Some(id)
    }

    /// Takes the offered text away. Where it is the only one, an empty one stays in its place.
    pub fn close(&mut self, with: &mut With<'_>) -> Option<Offer> {
        self.end_drag(with);
        let offer = self.strip.take()?;
        if self.mine.is_empty() {
            self.mine.push(Shared::new(offer.text.emptied(with.ids.give())));
            self.name(with.ids);
        }
        self.revision += 1;
        Some(offer)
    }

    /// Takes the last step back when it came after the font's last one; `false` when the font's undo is next.
    pub fn undo(&mut self, with: &mut With<'_>) -> bool {
        self.end_drag(with);
        if !self.is_next(false, with.font_step) {
            return false;
        }
        let Some(step) = self.done.pop() else { return false };
        let now = self.put(&step.texts, step.measured, true, with);
        self.undone.push(Step { texts: Shared::new(now), ..step });
        true
    }

    /// Does the step again that was taken back last; `false` when the font's redo is next.
    pub fn redo(&mut self, with: &mut With<'_>) -> bool {
        self.end_drag(with);
        if !self.is_next(true, with.font_step) {
            return false;
        }
        let Some(step) = self.undone.pop() else { return false };
        let now = self.put(&step.texts, step.measured, false, with);
        self.done.push(Step { texts: Shared::new(now), ..step });
        true
    }

    /// Whether the texts have the next step back, or with `redo` the next one again, and not the font, whose newest undo step
    /// has the number `font_step`.
    pub fn is_next(&self, redo: bool, font_step: u64) -> bool {
        if redo {
            self.undone.last().is_some_and(|step| step.font_step <= font_step)
        } else {
            self.done.last().is_some_and(|step| step.font_step >= font_step)
        }
    }

    /// Whether the next step back, or with `redo` the next one again, is one of a size or a line spacing.
    pub fn measures(&self, redo: bool) -> bool {
        let steps = if redo { &self.undone } else { &self.done };
        steps.last().is_some_and(|step| step.measured.is_some())
    }

    /// Shows the words of `texts`; one that is still there keeps how it looks and where it stands now, but for the size and the line spacing of
    /// `measured`. A step `back` can offer a text again. Returns what showed before.
    fn put(&mut self, texts: &[Shared<Text>], measured: Option<TextId>, back: bool, with: &mut With<'_>) -> Vec<Shared<Text>> {
        let old = std::mem::take(&mut self.mine);
        let dress = |text: &Shared<Text>| match old.iter().find(|now| now.id == text.id) {
            Some(now) if !Shared::ptr_eq(now, text) => {
                let (size, lead) = if measured == Some(text.id) { (text.size, text.lead) } else { (now.size, now.lead) };
                Shared::new(Text { size, lead, ..text.come_back(now, with.font) })
            }
            _ => Shared::clone(text),
        };
        self.mine = texts.iter().map(dress).collect();
        // A text that came of an offer is offered again once a step back takes it away, and no longer once it is there.
        let holds = |texts: &[Shared<Text>], id: TextId| texts.iter().any(|text| text.id == id);
        if self.strip.as_ref().is_some_and(|offer| holds(&self.mine, offer.text.id)) {
            self.strip = None;
        }
        if back && self.strip.is_none() {
            let gone = |offer: &&Offer| holds(&old, offer.text.id) && !holds(&self.mine, offer.text.id);
            let again = self.taken.iter().find(gone).cloned();
            self.strip = again.map(|offer| Offer { text: Stack::fitted(&offer.text, with.font), ..offer });
        }
        // The step can be from while a text was offered, and be the only one with none of the person's.
        self.ensure_one(old.first(), with);
        (self.typing, self.measuring) = (None, None);
        self.changed = true;
        self.revision += 1;
        old
    }

    /// There is always a text to write in: an empty one like `like` where there would be none.
    fn ensure_one(&mut self, like: Option<&Shared<Text>>, with: &mut With<'_>) {
        if self.mine.is_empty() && self.strip.is_none() {
            let id = with.ids.give();
            let new = || Text { id, ..Text::new(Vec::new(), Stand::home(with.font), 120.0) };
            self.mine.push(Shared::new(like.map_or_else(new, |text| text.emptied(id))));
            self.name(with.ids);
        }
    }

    /// The person's texts as a font or a window keeps them: words nobody wrote are left out beside a text somebody did, and
    /// an offered text always.
    pub fn kept(&self, font: &Font) -> Value {
        let codes = Codes::of(font);
        json!({ "texts": self.kept_texts().iter().map(|text| text.saved(&codes)).collect::<Vec<_>>() })
    }

    fn kept_texts(&self) -> Vec<Shared<Text>> {
        let all = self.is_given();
        self.mine.iter().filter(|text| all || !text.given).map(|text| Shared::clone(self.at_rest(text))).collect()
    }

    /// [`Stack::kept`] when the person changed something since the texts were read, for a save: also after
    /// the font took them, for it takes the same texts once.
    pub fn noted(&self, font: &Font) -> Option<Value> {
        self.changed.then(|| self.kept(font))
    }

    /// What to note in the font, which holds `there`, so that it has the texts of this canvas as well ([`joined`]).
    pub fn joined(&self, font: &Font, there: &Value) -> Note {
        joined(font, &self.known, &self.kept_texts(), there)
    }

    /// Whether the person changed something since the texts were read: only then are they noted.
    pub fn is_changed(&self) -> bool {
        self.changed
    }

    /// Whether nobody wrote any of the texts, however they were made to look.
    pub fn is_given(&self) -> bool {
        self.mine.iter().all(|text| text.given)
    }

    /// Whether the texts are somebody's.
    pub fn made(&self) -> bool {
        !self.words || self.changed
    }

    /// Whether `font` lacks most of what is written: the texts were made with another font. Once something is drawn in a
    /// font, it lacks the letters that are not.
    pub fn foreign(&self, font: &Font, is_drawn: impl Fn(&Glyph) -> bool) -> bool {
        let any = font.glyphs.iter().any(|g| is_drawn(g));
        let drawn = |name: &str| font.glyph(name).is_some_and(|g| is_drawn(g));
        let lacks = |item: &&Item| match item {
            Item::Missing(_) => true,
            Item::Glyph { name, typed } => any && !typed.is_some_and(char::is_whitespace) && !drawn(name),
            Item::Placeholder | Item::LineBreak => false,
        };
        let items = || self.mine.iter().flat_map(|text| text.items.items());
        items().filter(lacks).count() * 2 > items().count()
    }

    /// Gives the texts of the size `from` the size `to`. It is no change of the person's.
    pub fn fit(&mut self, with: &mut With<'_>, from: f32, to: f32) {
        let to = sized(to, 1.0).0;
        if from == to || !self.texts().any(|text| text.size == from) {
            return;
        }
        self.end_drag(with);
        if let Some(offer) = self.strip.as_mut().filter(|offer| offer.text.size == from) {
            offer.text.size = to;
        }
        let codes = Codes::of(with.font);
        let here: Vec<Value> = self.known.iter().map(|known| known.here.saved(&codes)).collect();
        for text in self.mine.iter_mut().filter(|text| text.size == from) {
            let before = text.saved(&codes);
            Shared::make_mut(text).size = to;
            if here.contains(&before) {
                let known = Shared::make_mut(&mut self.known).iter_mut().zip(&here).filter(|(_, here)| **here == before);
                known.for_each(|(known, _)| Shared::make_mut(&mut known.here).size = to);
            }
        }
        self.revision += 1;
    }

    /// The texts of a font that is opened, from top to bottom. `own`: what the font itself holds, which they were read from.
    /// `given`: they are words nobody asked for, which are kept nowhere until the person changes something.
    pub fn opened(with: &mut With<'_>, texts: &[Text], own: Option<&Value>, given: bool) -> Stack {
        let mut stack = Stack { words: given, revision: 1, ..Stack::default() };
        let mut room = MAX_LETTERS;
        for text in texts.iter().take(MAX_TEXTS) {
            if text.items.len() > room {
                break;
            }
            room -= text.items.len();
            let new = Text { id: with.ids.give(), moves: 0, given: given || text.given, ..Stack::fitted(text, with.font).renamed() };
            stack.mine.push(Shared::new(new));
        }
        stack.ensure_one(None, with);
        stack.name(with.ids);
        if let Some(own) = own {
            // Those with words are the ones that were read, in this order.
            let there = list(own).iter().filter(|text| text.get("text").is_some_and(Value::is_string));
            stack.known = Shared::new(there.zip(&stack.mine).map(|(there, text)| Known::new(there, text)).collect());
        }
        stack
    }

    /// A canvas noted `note` in the font ([`follow`]).
    pub(crate) fn follow_record(&mut self, font: &Font, note: &Note) {
        let mine = self.kept_texts();
        follow(font, Shared::make_mut(&mut self.known), &mine, note);
    }
}

/// The texts that `value` holds as [`Stack::kept`] gives them. The value is untrusted.
pub fn read_texts(value: &Value, with: &Reader<'_>) -> Vec<Text> {
    let mut room = MAX_LETTERS;
    let mut out = Vec::new();
    for value in list(value).iter().take(MAX_TEXTS) {
        if let Some(text) = Text::read(value, with, room) {
            room = room.saturating_sub(text.items.len());
            out.push(text);
        }
    }
    out
}
