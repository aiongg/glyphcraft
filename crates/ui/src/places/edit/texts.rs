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
//! | the places go along with the masters and axes of the font | [`Stack::carry`] | with the step of the font |
//! | an offer comes, is replaced, goes | [`Stack::offer`], [`Stack::close`] | none |
//!
//! None of them changes the font: looking at a font leaves it unmodified. The window notes the texts in it before a save
//! and before the canvas goes ([`Stack::noted`]). Another canvas may show the same font: [`joined`] is the one rule for
//! what the font holds then.

use std::cell::OnceCell;
use std::collections::{BTreeMap, HashMap};
use std::ops::{Range, RangeInclusive};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use glyphcraft_model::{Axes, Font, Glyph, Master};
use glyphcraft_textlayout::{Item, PLACEHOLDER, PreviewShaper, Text as Items};
use serde_json::{Map, Value, json};

use crate::app::carry::{NO_GLYPH, Names};
use crate::places::shared::doc::Doc;
use crate::places::shared::scripts::is_drawn;
use crate::places::shared::stand::{Stand, same};
use crate::places::shared::weights::APART;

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

/// A place as a file holds it. Older builds find it by the name.
pub fn write_at(at: &Stand, font: Option<&Font>) -> Value {
    let master = at.master().and_then(|id| font?.master(id).ok());
    let name = master.zip(font).map_or("", |(master, font)| font.master_name(master));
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

/// The place that [`write_at`] or an older build wrote, as `doc` can show it. The value is untrusted.
pub fn read_at(value: &Value, doc: &Doc) -> Option<Stand> {
    let font = &*doc.font;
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
    let counts = |i: usize| whole || doc.along == Some(i);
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
    /// and [`Stack::carry`] change it once the text is on a canvas.
    at: Stand,
    /// What single lines have of their own, by their number.
    own: BTreeMap<usize, Own>,
    /// How often its lines were moved on the axes, or came back at another place: with the id it says which places are meant.
    moves: u64,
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
    pub fn new(items: Vec<Item>, at: Stand, size: f32) -> Text {
        let mut text = Text {
            id: 0,
            items: Items::new(),
            at,
            own: BTreeMap::new(),
            moves: 0,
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

    /// The same text with room between its lines for the numbers under the letters.
    pub fn with_numbers(self) -> Text {
        Text { lead: (1.0 + super::NUMBERS / self.size).min(*LEADS.end()), ..self }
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

    /// Calls every line anew: this text is another one than that it was made from.
    fn renamed(mut self) -> Text {
        self.ids.iter_mut().for_each(|id| *id = new_id());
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
    fn go_along(&mut self, to: &Stand, font: Option<&Font>) {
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
            self.ids.splice(from..to, std::iter::repeat_with(new_id).take(new));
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

    /// The text with the names its glyphs have now; `None` when none of them has another one.
    fn with_names(&self, names: &Names<'_>) -> Option<Text> {
        let other = |name: &str, typed: Option<char>| match (names.new_name(name)?, typed) {
            // Another glyph has the name of a removed one now: a typed letter is what its character says, and one that was
            // entered by its name means the glyph that has it.
            (NO_GLYPH, Some(c)) => Some(Item::Missing(c)),
            (NO_GLYPH, None) => None,
            (new, typed) => Some(Item::Glyph { name: new.into(), typed }),
        };
        let mut items = self.items.clone();
        items.replace_glyphs(other).then(|| Text { items, ..self.clone() })
    }

    /// The empty text that stays where this one was the last.
    fn emptied(&self) -> Text {
        Text { id: new_id(), lead: self.lead, heights: self.heights, ..Text::new(Vec::new(), self.at.clone(), self.size) }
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
    fn come_back(&self, now: &Text, font: Option<&Font>) -> Text {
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

    /// As the record and [`Stack::saved`] hold it.
    pub(super) fn saved(&self, codes: Option<&Codes<'_>>) -> Value {
        let font = codes.map(|codes| codes.font);
        let mut out = json!({
            "text": spell_in(self.items.items(), codes), "weight": write_at(&self.at, font), "size": self.size, "lead": self.lead,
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

    fn read(value: &Value, doc: &Doc, limit: usize) -> Option<Text> {
        let items = doc.items(value.get("text")?.as_str()?, limit);
        let number = |key: &str, range: &RangeInclusive<f32>, or: f32| {
            let n = value.get(key).and_then(Value::as_f64).map(|v| v as f32).filter(|v| v.is_finite());
            n.unwrap_or(or).clamp(*range.start(), *range.end())
        };
        let at = |value: &Value| value.get("weight").and_then(|at| read_at(at, doc));
        let mut text = Text::new(items, at(value).unwrap_or_else(|| Stand::home(&doc.font)), number("size", &SIZES, 120.0));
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
fn moved(at: &Stand, values: impl Iterator<Item = (usize, f64)>, to: &Stand, font: Option<&Font>) -> Stand {
    let new = values.fold(at.clone(), |at, (i, v)| at.with(i, v));
    if same(new.values(), at.values()) {
        return at.clone();
    }
    if same(new.values(), to.values()) {
        return to.clone();
    }
    let new = Stand::new(new.values().to_vec(), None);
    font.map_or_else(|| new.clone(), |font| new.clone().settled(font))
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
    spell_in(items, None)
}

/// A font that texts are written for.
pub(super) struct Codes<'f> {
    font: &'f Font,
    /// The glyph each character stands for, once a typed letter asks for it.
    glyphs: OnceCell<HashMap<u32, &'f Arc<Glyph>>>,
}

impl<'f> Codes<'f> {
    pub(super) fn of(font: &'f Font) -> Codes<'f> {
        Codes { font, glyphs: OnceCell::new() }
    }

    /// Whether the glyph `name` is there and `c` is another one's or nobody's.
    fn lost(&self, name: &str, c: char) -> bool {
        let font = self.font;
        let glyphs = self.glyphs.get_or_init(|| font.encoded_glyphs());
        font.glyph(name).is_some() && glyphs.get(&u32::from(c)).is_none_or(|glyph| glyph.name.as_str() != name)
    }
}

/// [`spell`], where a typed letter whose character does not stand for its glyph any more goes by its name, as it shows
/// ([`super::lay::lay`]).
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
    /// As [`Stack::saved`] gives it while nobody changed it here.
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

/// The person's texts before a step, and the number of the font's newest undo step then.
struct Step {
    texts: Vec<Rc<Text>>,
    font_step: u64,
    /// The text whose size or line spacing the step changed. Other steps leave both as they are.
    measured: Option<TextId>,
}

/// Where the lines of a text stand: the place of the text, and those that lines have of their own.
#[derive(Clone, Debug)]
struct Places {
    at: Stand,
    rows: HashMap<RowId, Stand>,
}

/// The places of the texts, by the text and how often it was moved ([`Text::moves`]).
type Noted = HashMap<(TextId, u64), Places>;

/// The masters and axes of a font, and the places while it had them.
#[derive(Clone)]
struct Left {
    masters: Arc<Vec<Master>>,
    axes: Axes,
    places: Noted,
}

impl Left {
    fn is_of(&self, font: &Font) -> bool {
        Arc::ptr_eq(&self.masters, &font.masters) && self.axes.shares(&font.axes)
    }
}

/// The places of texts from before each change of the masters or axes, for the stack that is read from [`Stack::saved`]: it
/// has the same texts in the same order, under other ids.
pub struct Past {
    /// Each text by its id, how often it was moved, and its lines.
    texts: Vec<(TextId, u64, Vec<RowId>)>,
    left: Vec<Left>,
}

impl Past {
    /// The places of the text `nth` in `places`, under the ids of `text`.
    fn of(&self, nth: usize, places: &Noted, text: &Text) -> Option<((TextId, u64), Places)> {
        let (id, moves, rows) = self.texts.get(nth)?;
        let there = places.get(&(*id, *moves))?;
        let row = |(row, at): (&RowId, &Stand)| Some((text.row_id(rows.iter().position(|id| id == row)?)?, at.clone()));
        Some(((text.id, text.moves), Places { at: there.at.clone(), rows: there.rows.iter().filter_map(row).collect() }))
    }
}

fn same_masters(a: &Font, b: &Font) -> bool {
    Arc::ptr_eq(&a.masters, &b.masters) && a.axes.shares(&b.axes)
}

/// A value of a line that is being dragged. The line shows it, and is still at the place it had: a save writes that one.
struct Drag {
    text: TextId,
    row: RowId,
    /// The text as it was before.
    from: Rc<Text>,
    /// Somebody dragged it in this pass.
    seen: bool,
}

/// The texts of a canvas.
#[derive(Default)]
pub struct Stack {
    mine: Vec<Rc<Text>>,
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
    /// The texts are words the font is shown with until somebody writes ([`Stack::words`]).
    words: bool,
    /// What the font is known to hold ([`joined`]).
    pub known: Vec<Known>,
    trial: Option<Trial>,
    /// The font that the places on the axes are of.
    font: Option<Arc<Font>>,
    /// The font and the places at the beginning of a change of the font that is still open.
    begun: Option<(Arc<Font>, Noted)>,
    /// The places from before each change of the masters or axes, for when the font gets these back.
    left: Vec<Left>,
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

    /// Begins a step; `font_step` is the number of the font's newest undo step.
    fn step(&mut self, font_step: u64) {
        self.end_drag();
        self.undone.clear();
        self.done.push(Step { texts: self.mine.clone(), font_step, measured: None });
        if self.done.len() > MAX_STEPS {
            self.done.remove(0);
        }
        (self.typing, self.measuring) = (None, None);
        self.changed = true;
        self.revision += 1;
    }

    /// Changes how a text looks, or where its caret is. No step.
    pub fn look(&mut self, id: TextId, change: impl FnOnce(&mut Text)) {
        self.end_drag();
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

    /// `text` as this font can show it. Every place that comes in goes through here or through [`read_at`].
    fn fitted(&self, text: Text) -> Text {
        match &self.font {
            Some(font) => text.with_places(|_, at| at.clone().settled(font)),
            None => text,
        }
    }

    /// Puts `new` in the place of the text it was made of.
    fn put_places(&mut self, new: Text) {
        if let Some(offer) = self.strip.as_mut().filter(|offer| offer.text.id == new.id) {
            offer.text = new;
        } else if let Some(text) = self.mine.iter_mut().find(|text| text.id == new.id) {
            *text = Rc::new(new);
        }
        self.revision += 1;
        self.looks += 1;
    }

    /// Takes a line to another place on the axes: the only way there is. Lines of one text that have places of their own go
    /// together on the axes on which all of them agree. Then a line that stands at `to` is the one to go on with, and where none
    /// does, `row` goes there. Returns that line; `None`, and nothing happens, for a line that is gone.
    pub fn move_to(&mut self, id: TextId, row: RowId, to: Stand) -> Option<RowId> {
        self.end_drag();
        let old = self.get(id)?;
        let at = old.row_with(row)?;
        let font = self.font.clone();
        let to = font.as_ref().map_or(to.clone(), |font| to.settled(font));
        let mut text = old.clone();
        text.go_along(&to, font.as_deref());
        let there = |row: &usize| *text.at_of(*row) == to;
        let held = Some(at).filter(there).or_else(|| (0..text.ids.len()).find(there));
        if held.is_none() {
            text.set_row(at, to);
        }
        let row = text.row_id(held.unwrap_or(at));
        if !old.places().eq(text.places()) {
            text.moves += 1;
            self.changed |= self.mine.iter().any(|mine| mine.id == id);
            self.put_places(text);
        }
        row
    }

    /// Shows a line at `to` while a value of it is dragged, whatever lines stand there. [`Stack::end_drag`] moves it.
    pub fn drag_to(&mut self, id: TextId, row: RowId, to: Stand) {
        if self.drag.as_ref().is_some_and(|drag| (drag.text, drag.row) != (id, row)) {
            self.end_drag();
        }
        let Some(from) = self.drag.as_ref().map(|drag| Rc::clone(&drag.from)).or_else(|| self.get(id).cloned().map(Rc::new)) else { return };
        let Some(at) = from.row_with(row) else { return };
        let font = self.font.clone();
        let to = font.as_ref().map_or(to.clone(), |font| to.settled(font));
        let mut text = Text::clone(&from);
        text.go_along(&to, font.as_deref());
        if *text.at_of(at) != to {
            text.set_row(at, to);
        }
        let shows = self.get(id).is_some_and(|now| now.places().eq(text.places()));
        self.drag = Some(Drag { text: id, row, from, seen: true });
        if !shows {
            self.put_places(text);
        }
    }

    /// The line and row whose value is being dragged.
    pub fn dragged(&self) -> Option<(TextId, RowId)> {
        self.drag.as_ref().map(|drag| (drag.text, drag.row))
    }

    /// The pass is over. A drag that nobody went on with in it has ended, unless a button is still `down`. Returns the line to go
    /// on with.
    pub fn pass_over(&mut self, down: bool) -> Option<(TextId, RowId)> {
        if self.drag.as_mut().is_some_and(|drag| std::mem::take(&mut drag.seen)) || down {
            return None;
        }
        self.end_drag()
    }

    /// The button is up: the line that was dragged moves to where it shows, as [`Stack::move_to`] does it. Returns the line to go
    /// on with.
    pub fn end_drag(&mut self) -> Option<(TextId, RowId)> {
        let (id, row, to) = self.back_from_drag()?;
        Some((id, self.move_to(id, row, to)?))
    }

    /// The dragged line goes back to where it was.
    pub fn cancel_drag(&mut self) {
        self.back_from_drag();
    }

    fn back_from_drag(&mut self) -> Option<(TextId, RowId, Stand)> {
        let drag = self.drag.take()?;
        let shown = self.get(drag.text)?;
        let to = shown.at_of(shown.row_with(drag.row)?).clone();
        self.put_places(Text::clone(&drag.from));
        Some((drag.text, drag.row, to))
    }

    /// `text` where it stands while no value of it is dragged.
    fn at_rest<'t>(&'t self, text: &'t Text) -> &'t Text {
        self.drag.as_ref().filter(|drag| drag.text == text.id).map_or(text, |drag| &drag.from)
    }

    /// Every text there is, also in the steps one can take back.
    fn all(&self) -> impl Iterator<Item = &Text> {
        let steps = self.done.iter().chain(&self.undone).flat_map(|step| &step.texts);
        steps.chain(&self.mine).map(|text| &**text).chain(self.strip.iter().map(|offer| &offer.text))
    }

    fn noted_places(&self) -> Noted {
        let mut out = Noted::new();
        for text in self.all() {
            let places = out.entry((text.id, text.moves)).or_insert_with(|| Places { at: text.at.clone(), rows: HashMap::new() });
            let own = text.own.iter().filter_map(|(row, own)| Some((text.row_id(*row)?, own.at.clone()?)));
            places.rows.extend(own);
        }
        out
    }

    /// Glyphs of the font have other names: the texts go on showing them, those of the steps too. It is no step. What the font
    /// holds of the texts is written with the new names at the next save.
    pub(super) fn rename(&mut self, names: &Names<'_>) {
        // The steps share most texts, and go on sharing them. The old ones are kept until the end, so that no new one is taken for one
        // of them.
        let mut seen: HashMap<*const Text, (Rc<Text>, Rc<Text>)> = HashMap::new();
        let mut rename = |text: &mut Rc<Text>| {
            let old = Rc::clone(text);
            let (_, new) = seen.entry(Rc::as_ptr(&old)).or_insert_with(|| {
                let new = old.with_names(names).map_or_else(|| Rc::clone(&old), Rc::new);
                (Rc::clone(&old), new)
            });
            *text = Rc::clone(new);
            !Rc::ptr_eq(text, &old)
        };
        let mut mine = false;
        for text in &mut self.mine {
            mine |= rename(text);
        }
        let steps = self.done.iter_mut().chain(&mut self.undone).flat_map(|step| &mut step.texts);
        for text in steps.chain(self.drag.iter_mut().map(|drag| &mut drag.from)) {
            rename(text);
        }
        let mut offered = false;
        for offer in self.strip.iter_mut().chain(&mut self.taken) {
            if let Some(text) = offer.text.with_names(names) {
                offer.text = text;
                offered = true;
            }
        }
        // Words nobody asked for stay such.
        self.changed |= mine && !self.words;
        if mine || offered {
            // Nothing was typed: the view does not go to the caret.
            self.revision += 1;
            self.looks += 1;
        }
    }

    /// The font is `now`: every place on the axes goes along with its masters and axes, also in the steps one can take back. When
    /// the masters and axes are ones the font had before, as after Undo, each text that nobody moved since is where it was then.
    /// While a change of the font is `open`, the places are always worked out from those at its beginning, so that a master
    /// dragged past a line and back leaves it where it is.
    ///
    /// A save notes the places anew where the texts are somebody's.
    pub fn carry(&mut self, now: &Arc<Font>, open: bool) {
        let Some(before) = self.font.replace(Arc::clone(now)) else { return };
        if !same_masters(&before, now) {
            // The drag was one in the font as it was.
            self.font = Some(Arc::clone(&before));
            self.end_drag();
            self.font = Some(Arc::clone(now));
            if self.begun.is_none() {
                let places = self.noted_places();
                if open {
                    self.begun = Some((Arc::clone(&before), places));
                } else {
                    let known = self.left.iter().position(|left| left.is_of(now)).map(|at| self.left.remove(at).places);
                    self.leave(&before, places);
                    self.go(known.as_ref().map(|places| (&**now, places)), &before, now);
                }
            }
            if let Some((font, places)) = self.begun.take() {
                self.go(Some((&font, &places)), &before, now);
                self.begun = Some((font, places));
            }
        }
        if !open
            && let Some((font, places)) = self.begun.take()
            && !same_masters(&font, now)
        {
            self.leave(&font, places);
        }
    }

    fn leave(&mut self, font: &Font, places: Noted) {
        self.left.retain(|left| !left.is_of(font));
        if self.left.len() >= MAX_STEPS {
            self.left.remove(0);
        }
        self.left.push(Left { masters: Arc::clone(&font.masters), axes: font.axes.clone(), places });
    }

    /// Takes all places to the font `now`: from those `known` in another font, else from where they are, in the font `before`.
    fn go(&mut self, known: Option<(&Font, &Noted)>, before: &Font, now: &Font) {
        let new = |text: &Text| {
            let noted = known.and_then(|(font, places)| Some((font, places.get(&(text.id, text.moves))?)));
            text.with_places(|row, at| {
                let there = noted.and_then(|(font, places)| {
                    let at = match row {
                        Some(row) => places.rows.get(&row)?,
                        None => &places.at,
                    };
                    Some(if same_masters(font, now) { at.clone() } else { at.carried(font, now) })
                });
                there.unwrap_or_else(|| at.carried(before, now))
            })
        };
        // A text that several steps have is one still. The old ones are kept until the end, so that no new one has their address.
        let mut seen: HashMap<*const Text, (Rc<Text>, Rc<Text>)> = HashMap::new();
        let mut moved = false;
        let mine = self.mine.clone();
        let steps = self.done.iter_mut().chain(&mut self.undone).flat_map(|step| &mut step.texts);
        for text in self.mine.iter_mut().chain(steps) {
            let (_, there) = seen.entry(Rc::as_ptr(text)).or_insert_with(|| {
                let there = new(text);
                (Rc::clone(text), if there == **text { Rc::clone(text) } else { Rc::new(there) })
            });
            moved |= !Rc::ptr_eq(text, there);
            *text = Rc::clone(there);
        }
        if let Some(offer) = &mut self.strip {
            let there = new(&offer.text);
            moved |= there != offer.text;
            offer.text = there;
        }
        let some = mine.iter().zip(&self.mine).any(|(old, new)| !Rc::ptr_eq(old, new));
        self.changed |= some && !self.words;
        self.revision += u64::from(moved);
    }

    /// Moves with every change of what stands in the texts, and not with a change of how they look.
    pub fn rewritten(&self) -> u64 {
        self.revision.saturating_sub(self.looks)
    }

    /// Gives a text another size or line spacing. Changes that follow each other in one text are one step until
    /// [`Stack::measured`].
    pub fn measure(&mut self, id: TextId, font_step: u64, size: f32, lead: f32) {
        self.end_drag();
        let (size, lead) = (size.clamp(*SIZES.start(), *SIZES.end()), lead.clamp(*LEADS.start(), *LEADS.end()));
        let Some(now) = self.get(id).filter(|text| (text.size, text.lead) != (size, lead)) else { return };
        let mine = self.mine.iter().any(|text| text.id == now.id);
        if mine && (self.measuring != Some(id) || self.done.last().is_none_or(|step| step.font_step != font_step)) {
            self.step(font_step);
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
        self.end_drag();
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
    /// [`Stack::rest`]. The offered text becomes the person's last one. `false` where the canvas is too full for the change:
    /// then nothing happens.
    pub fn write(&mut self, id: TextId, font_step: u64, change: impl FnOnce(&mut Text)) -> bool {
        self.end_drag();
        let offered = self.strip.as_ref().is_some_and(|offer| offer.text.id == id);
        let Some(old) = self.get(id) else { return false };
        let was = old.items.len();
        let mut new = Text::clone(old);
        change(&mut new);
        // A full canvas takes no more letters; taking some out always works. An offered text counts from then on.
        let more = if offered { new.items.len() } else { new.items.len().saturating_sub(was) };
        if new.items.len() > was && self.letters().saturating_add(more) > MAX_LETTERS {
            return false;
        }
        if self.typing != Some(id) || self.done.last().is_none_or(|step| step.font_step != font_step) {
            self.step(font_step);
        }
        if offered {
            self.adopt();
        }
        if let Some(text) = self.mine.iter_mut().find(|text| text.id == id) {
            new.given = false;
            *text = Rc::new(new);
        }
        self.typing = Some(id);
        self.revision += 1;
        true
    }

    /// The offered text becomes the person's last one, in the step under way.
    fn adopt(&mut self) {
        let Some(offer) = self.strip.take() else { return };
        self.trial = None;
        self.mine.push(Rc::new(offer.text.clone()));
        self.taken.retain(|old| old.text.id != offer.text.id);
        self.taken.push(offer);
        if self.taken.len() > MAX_STEPS {
            self.taken.remove(0);
        }
    }

    /// Typing stopped: what comes next is a step of its own.
    pub fn rest(&mut self) {
        self.typing = None;
    }

    /// Adds a text of the person's at `at` from the top, the last one without it. `None` when the canvas is full.
    pub fn add(&mut self, font_step: u64, mut text: Text, at: Option<usize>) -> Option<TextId> {
        if self.mine.len() >= MAX_TEXTS || self.letters() + text.items.len() > MAX_LETTERS {
            return None;
        }
        self.step(font_step);
        text = Text { id: new_id(), moves: 0, ..self.fitted(text.renamed()) };
        let id = text.id;
        self.mine.insert(at.unwrap_or(usize::MAX).min(self.mine.len()), Rc::new(text));
        Some(id)
    }

    /// The same text once more under the one it is a copy of.
    pub fn twice(&mut self, font_step: u64, id: TextId) -> Option<TextId> {
        self.end_drag();
        let at = self.mine.iter().position(|text| text.id == id)?;
        let text = Text::clone(self.mine.get(at)?);
        self.add(font_step, text, Some(at + 1))
    }

    /// Takes a text out. The last one leaves an empty one in its place: there is always one to write in. Returns the text
    /// that stands where it stood, or over it.
    pub fn remove(&mut self, font_step: u64, id: TextId) -> Option<TextId> {
        self.end_drag();
        let at = self.mine.iter().position(|text| text.id == id)?;
        self.step(font_step);
        let gone = self.mine.remove(at);
        if self.mine.is_empty() && self.strip.is_none() {
            self.mine.push(Rc::new(gone.emptied()));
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
        self.end_drag();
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
    pub fn split(&mut self, font_step: u64, id: TextId) -> Option<TextId> {
        self.end_drag();
        let text = self.get(id)?.clone();
        // An offered text becomes the person's with it.
        let offered = self.strip.as_ref().is_some_and(|offer| offer.text.id == id);
        if self.mine.len() + usize::from(offered) >= MAX_TEXTS {
            return None;
        }
        let (chosen, len) = (text.items.selection(), text.items.len());
        self.step(font_step);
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
        self.end_drag();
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
    pub fn join(&mut self, font_step: u64, id: TextId) -> Option<(TextId, usize)> {
        self.end_drag();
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
        self.step(font_step);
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
    pub fn shift(&mut self, font_step: u64, id: TextId, by: isize) {
        let Some(at) = self.mine.iter().position(|text| text.id == id) else { return };
        let to = at.saturating_add_signed(by).min(self.mine.len().saturating_sub(1));
        if to != at {
            self.step(font_step);
            let text = self.mine.remove(at);
            self.mine.insert(to, text);
        }
    }

    /// Offers a text under the others, in the place of the one offered last. Returns the letter to hold.
    pub fn offer(&mut self, mut offer: Offer) -> Option<Spot> {
        if self.drag.as_ref().is_some_and(|drag| self.strip.as_ref().is_some_and(|old| old.text.id == drag.text)) {
            self.drag = None;
        }
        offer.text = Text { id: new_id(), moves: 0, ..self.fitted(offer.text.renamed()) };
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
    pub fn keep(&mut self, font_step: u64) -> Option<TextId> {
        self.end_drag();
        let more = self.strip.as_ref()?.text.items.len();
        if self.mine.len() >= MAX_TEXTS || self.letters() + more > MAX_LETTERS {
            return None;
        }
        let id = self.strip.as_ref()?.text.id;
        self.step(font_step);
        self.adopt();
        Some(id)
    }

    /// Takes the offered text away. Where it is the only one, an empty one stays in its place.
    pub fn close(&mut self) -> Option<Offer> {
        self.end_drag();
        self.revision += 1;
        self.trial = None;
        let offer = self.strip.take()?;
        if self.mine.is_empty() {
            self.mine.push(Rc::new(offer.text.emptied()));
        }
        Some(offer)
    }

    /// Takes the last step back when it came after the font's last one; `false` when the font's undo is next. `font_step`
    /// is the number of the font's newest one.
    pub fn undo(&mut self, font_step: u64) -> bool {
        self.end_drag();
        if self.done.last().is_none_or(|step| step.font_step < font_step) {
            return false;
        }
        let Some(step) = self.done.pop() else { return false };
        let now = self.put(step.texts, step.measured, true);
        self.undone.push(Step { texts: now, ..step });
        true
    }

    /// Does the step again that was taken back last; `false` when the font's redo is next.
    pub fn redo(&mut self, font_step: u64) -> bool {
        self.end_drag();
        if self.undone.last().is_none_or(|step| step.font_step > font_step) {
            return false;
        }
        let Some(step) = self.undone.pop() else { return false };
        let now = self.put(step.texts, step.measured, false);
        self.done.push(Step { texts: now, ..step });
        true
    }

    /// Whether the next step back, or with `redo` the next one again, is one of a size or a line spacing.
    pub fn measures(&self, redo: bool) -> bool {
        let steps = if redo { &self.undone } else { &self.done };
        steps.last().is_some_and(|step| step.measured.is_some())
    }

    /// Shows the words of `texts`; one that is still there keeps how it looks and where it stands now, but for the size and the line spacing of
    /// `measured`. A step `back` can offer a text again. Returns what showed before.
    fn put(&mut self, texts: Vec<Rc<Text>>, measured: Option<TextId>, back: bool) -> Vec<Rc<Text>> {
        let old = std::mem::take(&mut self.mine);
        let font = self.font.clone();
        let dress = |text: Rc<Text>| match old.iter().find(|now| now.id == text.id) {
            Some(now) if !Rc::ptr_eq(now, &text) => {
                let (size, lead) = if measured == Some(text.id) { (text.size, text.lead) } else { (now.size, now.lead) };
                Rc::new(Text { size, lead, ..text.come_back(now, font.as_deref()) })
            }
            _ => text,
        };
        self.mine = texts.into_iter().map(dress).collect();
        // A text that came of an offer is offered again once a step back takes it away, and no longer once it is there.
        let holds = |texts: &[Rc<Text>], id: TextId| texts.iter().any(|text| text.id == id);
        if self.strip.as_ref().is_some_and(|offer| holds(&self.mine, offer.text.id)) {
            self.strip = None;
        }
        if back && self.strip.is_none() {
            let gone = |offer: &&Offer| holds(&old, offer.text.id) && !holds(&self.mine, offer.text.id);
            let again = self.taken.iter().find(gone).cloned();
            self.strip = again.map(|offer| Offer { text: self.fitted(offer.text.clone()), ..offer });
        }
        (self.typing, self.measuring) = (None, None);
        self.changed = true;
        self.revision += 1;
        old
    }

    fn codes(&self) -> Option<Codes<'_>> {
        self.font.as_deref().map(Codes::of)
    }

    fn text_saved(&self, text: &Text, codes: Option<&Codes<'_>>) -> Value {
        self.at_rest(text).saved(codes)
    }

    /// How the person's texts are written now, when another canvas took one of them out; for [`Stack::respell`].
    pub(super) fn spelled(&self) -> Option<Vec<Value>> {
        let codes = self.codes();
        self.known.iter().any(|known| known.gone).then(|| self.mine.iter().map(|text| self.text_saved(text, codes.as_ref())).collect())
    }

    /// The font changed, and with it how the texts are written, which was `before`: one that another canvas took out is still known
    /// as that, and does not come back as a new one.
    pub(super) fn respell(&mut self, before: &[Value]) {
        let Some(now) = self.spelled() else { return };
        for known in self.known.iter_mut().filter(|known| known.gone) {
            if let Some((_, now)) = before.iter().zip(&now).find(|(before, _)| **before == known.here) {
                known.here = now.clone();
            }
        }
    }

    /// The texts with all that [`Stack::read`] takes. The offered one is among them as words nobody wrote.
    pub fn saved(&self) -> Value {
        let codes = self.codes();
        let codes = codes.as_ref();
        let offered = self.strip.iter().map(|offer| self.text_saved(&Text { given: true, ..self.at_rest(&offer.text).clone() }, codes));
        json!({ "texts": self.mine.iter().map(|text| self.text_saved(text, codes)).chain(offered).collect::<Vec<_>>() })
    }

    /// What [`Stack::saved`] has no room for.
    pub fn past(&self) -> Past {
        Past { texts: self.texts().map(|text| (text.id, text.moves, text.ids.clone())).collect(), left: self.left.clone() }
    }

    /// Takes the past of the stack whose texts were read here.
    pub fn take_past(&mut self, past: &Past) {
        if past.texts.len() != self.mine.len() {
            // Not all of them could be read.
            return;
        }
        let of = |places: &Noted| self.mine.iter().enumerate().filter_map(|(nth, text)| past.of(nth, places, text)).collect();
        let left = past.left.iter().map(|left| Left { masters: Arc::clone(&left.masters), axes: left.axes.clone(), places: of(&left.places) });
        self.left = left.collect();
    }

    /// The person's texts as a font or a window keeps them: words nobody wrote are left out beside a text somebody did, and
    /// an offered text always.
    pub fn kept(&self) -> Value {
        let all = self.is_given();
        let codes = self.codes();
        let texts = self.mine.iter().filter(|text| all || !text.given).map(|text| self.text_saved(text, codes.as_ref()));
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
        self.end_drag();
        let font = self.font.clone();
        let codes = font.as_deref().map(Codes::of);
        if let Some(offer) = self.strip.as_mut().filter(|offer| offer.text.size == from) {
            offer.text.size = to;
        }
        for text in self.mine.iter_mut().filter(|text| text.size == from) {
            let before = text.saved(codes.as_ref());
            Rc::make_mut(text).size = to;
            for known in self.known.iter_mut().filter(|known| known.here == before) {
                known.here = text.saved(codes.as_ref());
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
        *self = Stack {
            revision: self.revision + 1,
            looks: self.looks,
            known: std::mem::take(&mut self.known),
            font: Some(Arc::clone(&doc.font)),
            ..Stack::default()
        };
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
        let codes = Codes::of(&doc.font);
        self.known = there.zip(&self.mine).map(|(there, text)| Known { there: there.clone(), here: text.saved(Some(&codes)), gone: false }).collect();
    }
}
