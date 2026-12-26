//! The texts of a canvas laid out: where every line, letter and gap stands.
//!
//! The lines are shaped by the engine ([`PlaceCx::lines`]): joined letters, marks on their letters, both directions, the
//! features of the line and the kerning of its weight. [`lay`] runs when the texts or the font changed, never in a pass without
//! a change (`Canvas::lay`). Lines are in the coordinates of the canvas and
//! what is in them in those of the line (`eye.rs`).

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use craft::behavior::kurbo::{BezPath, Rect as Area, Shape as _};
use glyphcraft_engine::cmd::preview_line::Place;
use glyphcraft_engine::cmd::text_preview_lines::{LineText, LinesAsk, MAX_LINES};
use glyphcraft_model::{MetricId, metric};
use glyphcraft_textlayout::shaping::FeatureSetting;
use glyphcraft_textlayout::strings::{self, Look, Reach, Shown, StringGlyph, StringLine};
use glyphcraft_textlayout::{Item, PreviewShaper};

use super::eye::Eye;
use super::item;
use super::texts::{MAX_LINE, Spot, Stack, Text, TextId, Trial};
use super::zones;
use crate::places::PlaceCx;
use crate::places::proof::lacking;
use crate::places::shared::doc::Doc;
use crate::places::shared::order::Flow;
use crate::places::shared::store::{Drawn, View, WeightKey};
use crate::shell::line_work::LinesNow;

/// The room over the lines of a text for its label, and between two texts, on the canvas. Between them stand the numbers a tool
/// writes under its letters, clear of the next label.
pub const HEAD: f64 = 34.0;
const APART: f64 = 28.0;
/// Where lines read from right to left end: those read from left to right begin at 0. A fixed place, so that no text
/// moves while one types in another.
pub const COLUMN: f64 = 1_000.0;
/// Most letters of all lines together with those put around them, which is what the engine lays out in one go.
const SHOWN: usize = 20_000;
/// The letters that go before and after a letter of a text, by its name; `None` for one that stands alone. A tool puts them
/// there ([`super::Canvas::surround`]): they are laid out and shaped with the line, and are no part of its text.
pub type Around = Rc<dyn Fn(&Doc, &Arc<str>) -> Option<[Arc<str>; 2]>>;
/// The room of a character the font lacks, in ems.
const MISSING: f64 = 0.5;

/// A letter on a line.
#[derive(Clone, Debug)]
pub struct Letter {
    /// The glyph; empty for a character the font lacks.
    pub name: Arc<str>,
    pub missing: Option<char>,
    /// The glyph at the weight of the line.
    pub drawn: Rc<Drawn>,
    /// The items of the text it stands for: several for joined letters. Marks have those of their letter, and a letter that
    /// was put around those of the text has none.
    pub items: Range<usize>,
    /// Its origin on the line.
    pub x: f64,
    pub y: f64,
    /// It is read from right to left.
    pub to_left: bool,
    /// The letter this mark sits on, by its place in the line.
    pub on: Option<usize>,
}

impl Letter {
    /// Whether it takes room on the line: a mark on a letter has no sides and no gaps.
    pub fn stands(&self) -> bool {
        self.on.is_none() && self.drawn.width > 0.0
    }

    /// Whether it was put around the letters of the text ([`Around`]). Nothing holds it or changes it there.
    pub fn is_around(&self) -> bool {
        self.items.is_empty()
    }
}

/// The gap between two letters that stand side by side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gap {
    /// The letters at its left and its right, by their places in the line.
    pub left: usize,
    pub right: usize,
    /// Where the left letter ends without kerning, and where the right one begins.
    pub from: f64,
    pub to: f64,
    /// What the font kerns the two at the weight of the line, whether or not the line has its kerning on.
    pub kern: f64,
}

/// A line of a text.
pub struct Line {
    pub text: TextId,
    /// Its number in the text, and its items there.
    pub row: usize,
    pub items: Range<usize>,
    /// The font at the weight of the line, with the row of weights at the place of the line on the other axes. Read letters and
    /// kerning of this line here, not in [`PlaceCx::view`].
    pub view: View,
    /// Points on the canvas per font unit.
    pub scale: f64,
    /// Its left end and its baseline on the canvas, and its room there: the rooms of lines touch and never overlap.
    pub left: f64,
    pub base: f64,
    pub top: f64,
    pub bottom: f64,
    /// In font units.
    pub width: f64,
    pub to_left: bool,
    /// The height lines of its weight, whether or not the text shows them.
    pub heights: Rc<Vec<f64>>,
    /// The alignment zones of its weight ([`zones::bands`]).
    pub zones: Rc<Vec<(f64, f64)>>,
    /// From left to right, a mark beside its letter.
    pub letters: Vec<Letter>,
    pub gaps: Vec<Gap>,
}

impl Line {
    /// The glyphs an item of the text became: the letter, then the marks on it.
    fn glyphs_of(&self, item: usize) -> impl Iterator<Item = usize> + '_ {
        let some = move |marks: bool| {
            let glyphs = self.letters.iter().enumerate();
            glyphs.filter(move |(_, l)| l.on.is_some() == marks && l.items.contains(&item)).map(|(i, _)| i)
        };
        some(false).chain(some(true))
    }

    /// The letter an item of the text stands in, never a mark on it.
    pub fn find(&self, item: usize) -> Option<usize> {
        self.letters.iter().position(|l| l.on.is_none() && l.items.contains(&item))
    }

    /// The first letter of the text from the left that takes room.
    pub fn first(&self) -> Option<usize> {
        self.letters.iter().position(|l| l.stands() && !l.is_around())
    }

    /// The first letter `name` of the text from the left.
    pub fn named(&self, name: &str) -> Option<usize> {
        self.letters.iter().position(|l| &*l.name == name && !l.is_around())
    }

    pub fn spot(&self, letter: usize) -> Option<Spot> {
        let item = self.letters.get(letter)?.items.start;
        let nth = self.glyphs_of(item).position(|i| i == letter)?;
        Some(Spot { text: self.text, item, nth })
    }

    /// The glyph whose black is at a point of the line, a mark before its letter: what Select opens.
    pub fn ink_at(&self, x: f64, y: f64) -> Option<usize> {
        let on = |l: &Letter| l.drawn.bounds.is_some_and(|b| b.contains((x - l.x, y - l.y))) && l.drawn.outline.contains((x - l.x, y - l.y).into());
        let marks = self.letters.iter().position(|l| l.on.is_some() && on(l));
        marks.or_else(|| self.letters.iter().position(on))
    }

    /// The letter whose advance holds `x`.
    pub fn letter_at(&self, x: f64) -> Option<usize> {
        self.letters.iter().position(|l| l.stands() && x >= l.x && x < l.x + l.drawn.width)
    }

    /// The gap before a letter in the order one reads, else the one after it: what Kern holds while `letter` is held.
    pub fn gap_of(&self, letter: usize) -> Option<usize> {
        let to_left = self.letters.get(letter)?.to_left;
        let at = |g: &Gap, right: bool| if right { g.right == letter } else { g.left == letter };
        self.gaps.iter().position(|g| at(g, !to_left)).or_else(|| self.gaps.iter().position(|g| at(g, to_left)))
    }

    /// Where the caret stands before an item of the line, or at its end. Joined letters are divided evenly.
    pub fn caret_x(&self, item: usize) -> f64 {
        let part = |l: &Letter, done: f64| if l.to_left { l.x + l.drawn.width * (1.0 - done) } else { l.x + l.drawn.width * done };
        if let Some(l) = self.find(item).and_then(|i| self.letters.get(i)) {
            return part(l, (item - l.items.start) as f64 / l.items.len().max(1) as f64);
        }
        let last = self.letters.iter().filter(|l| l.on.is_none() && !l.is_around() && l.items.end <= item).max_by_key(|l| l.items.end);
        last.map_or(0.0, |l| part(l, 1.0))
    }

    /// The caret place nearest to `x`.
    pub fn caret_at(&self, x: f64) -> usize {
        let far = |l: &Letter| (l.x - x).max(x - l.x - l.drawn.width).max(0.0);
        let near = self.letters.iter().filter(|l| l.on.is_none()).min_by(|a, b| far(a).total_cmp(&far(b)));
        let Some(l) = near else { return self.items.start };
        let part = if l.drawn.width > 0.0 { ((x - l.x) / l.drawn.width).clamp(0.0, 1.0) } else { 0.0 };
        let done = if l.to_left { 1.0 - part } else { part };
        l.items.start + (done * l.items.len() as f64).round() as usize
    }

    /// Its letters and their room on the canvas.
    pub fn area(&self) -> Area {
        Area::new(self.left, self.top, self.left + self.width * self.scale, self.bottom)
    }
}

/// A text on the canvas: its lines in [`Laid::lines`], and its room with the head.
#[derive(Clone, Debug)]
pub struct Block {
    pub text: TextId,
    pub lines: Range<usize>,
    pub top: f64,
    pub bottom: f64,
}

/// The canvas laid out, from top to bottom. The person's texts begin at 0 and an offered one stands under them, so an offer
/// moves none of them.
#[derive(Default)]
pub struct Laid {
    pub blocks: Vec<Block>,
    pub lines: Vec<Line>,
}

impl Laid {
    /// The line and the letter in it that a spot stands for.
    pub fn find(&self, spot: Spot) -> Option<(usize, usize)> {
        let at = self.lines.iter().position(|l| l.text == spot.text && l.items.contains(&spot.item))?;
        let line = self.lines.get(at)?;
        Some((at, line.glyphs_of(spot.item).nth(spot.nth).or_else(|| line.find(spot.item))?))
    }

    /// The lines that show on the paper.
    pub fn seen(&self, eye: &Eye) -> Range<usize> {
        let (top, bottom) = (eye.at.y, eye.to_canvas(eye.paper.max).y);
        // A letter may reach out of its line by as much as the line is high.
        let from = self.lines.partition_point(|l| l.bottom + (l.bottom - l.top) < top);
        from..self.lines.partition_point(|l| l.top - (l.bottom - l.top) < bottom).max(from)
    }

    /// The text whose room holds a height on the canvas.
    pub fn block_at(&self, y: f64) -> Option<&Block> {
        self.blocks.iter().find(|b| y >= b.top && y < b.bottom)
    }
}

/// A letter or a character of a line before it is laid out.
struct Put {
    item: Item,
    /// Its place among the items of the text; `None` for one that was put around those.
    from: Option<usize>,
}

impl Put {
    fn glyph<'a>(&'a self, text: &'a Text) -> Option<&'a str> {
        let own = if let Item::Glyph { name, .. } = &self.item { Some(&**name) } else { None };
        self.from.and_then(|at| text.items.item_glyph(at)).or(own)
    }
}

/// A line before it is laid out.
struct Row<'a> {
    text: &'a Text,
    row: usize,
    items: Range<usize>,
    puts: Vec<Put>,
    /// The font at its weight, and what that weight stands for: lines with the same key are at the same one.
    view: View,
    key: WeightKey,
    features: &'a [String],
}

/// Lays `stack` out, each line at its own place on the axes, whose rows of weights `stands` keeps. `around` puts letters
/// between those of the person's texts. An offered text stays as it was offered. `trial`: the line that shows a rule before it is kept.
/// `false` beside it says that it has to be done again in the next pass: a font for shaping is being
/// built, or letters between two drawings are being made.
pub fn lay(stack: &Stack, trial: Option<&Trial>, around: Option<&Around>, cx: &mut PlaceCx<'_>) -> (Laid, bool) {
    let doc = Rc::clone(&cx.view.doc);
    let puts = |text: &'_ Text, items: &Range<usize>| -> Vec<Put> {
        let own = text.items.items().get(items.clone()).unwrap_or_default();
        // A text keeps a character the font lacked when it was typed. The font may have the letter by now. A letter stays the
        // glyph it is when its character goes to another one or to none; one that is gone is what its character says.
        let now = |item: &Item| match item {
            Item::Missing(c) => doc.letter(*c).map(|name| Item::Glyph { name: Arc::clone(name), typed: Some(*c) }),
            Item::Glyph { name, typed: Some(c) } => {
                (doc.letter(*c) != Some(name) && doc.font.glyph(name).is_some()).then(|| Item::Glyph { name: Arc::clone(name), typed: None })
            }
            _ => None,
        };
        own.iter().zip(items.clone()).map(|(item, at)| Put { item: now(item).unwrap_or_else(|| item.clone()), from: Some(at) }).collect()
    };
    let all = stack.texts().flat_map(|text| text.rows().into_iter().enumerate().map(move |(row, items)| (text, row, items)));
    let mut rows: Vec<Row<'_>> = Vec::new();
    for (text, row, items) in all.take(MAX_LINES) {
        let view = cx.view_at(text.at_of(row));
        let key = view.key();
        rows.push(Row { text, row, puts: puts(text, &items), items, view, key, features: text.features_of(row) });
    }
    let (mut shaped, mut whole) = shape(&rows, cx);
    if let Some(around) = around {
        let offered = stack.strip().map(|offer| offer.text.id);
        let mut free = SHOWN.saturating_sub(rows.iter().map(|row| row.puts.len()).sum());
        for (row, shaped) in rows.iter_mut().zip(&shaped).filter(|(row, _)| Some(row.text.id) != offered) {
            let alone = if shaped.is_none() { Some(plain(row, &row.view)) } else { None };
            let Some(line) = shaped.as_ref().or(alone.as_ref()) else { continue };
            let puts = surrounded(row, line, around, &doc);
            let more = puts.len().saturating_sub(row.puts.len());
            if puts.len() <= MAX_LINE && more <= free {
                free -= more;
                row.puts = puts;
            }
        }
        let (again, ready) = shape(&rows, cx);
        (shaped, whole) = (again, whole && ready);
    }
    if let Some(trial) = trial
        && let Some(at) = rows.iter().position(|row| (row.text.id, row.row) == (trial.text, trial.row))
        && let (Some(row), Some(slot)) = (rows.get(at), shaped.get_mut(at))
    {
        *slot = Some(tried(row, &trial.shaper, &row.view)).filter(|line| line.error.is_none());
    }
    #[allow(clippy::type_complexity)]
    let mut heights: Vec<(&WeightKey, Rc<Vec<f64>>, Rc<Vec<(f64, f64)>>)> = Vec::new();
    let mut out = Laid::default();
    let mut y = 0.0;
    for (row, shaped) in rows.iter().zip(shaped) {
        let view = row.view.clone();
        if out.blocks.last().is_none_or(|b| b.text != row.text.id) {
            out.blocks.push(Block { text: row.text.id, lines: out.lines.len()..out.lines.len(), top: y, bottom: y });
            y += HEAD;
        }
        let (high, low) = (view.level(metric::ASCENDER, 0.74), view.level(metric::DESCENDER, -0.26));
        let scale = f64::from(row.text.size) / view.em();
        let em = (high - low).max(1.0) * scale;
        let room = em * f64::from(row.text.lead);
        let (lines, zones) = match heights.iter().find(|(key, ..)| **key == row.key) {
            Some((_, lines, zones)) => (Rc::clone(lines), Rc::clone(zones)),
            None => {
                let (lines, zones) = (Rc::new(heights_of(&view)), Rc::new(zones_of(&view)));
                heights.push((&row.key, Rc::clone(&lines), Rc::clone(&zones)));
                (lines, zones)
            }
        };
        let base = y + (room - em) / 2.0 + high * scale;
        let mut line = stand(row, view, shaped);
        (line.scale, line.base, line.top, line.bottom, line.heights) = (scale, base, y, y + room, lines);
        line.zones = zones;
        // An empty line goes the way of the one it was made under.
        if line.letters.is_empty()
            && row.text.rtl.is_none()
            && let Some(before) = out.lines.last()
        {
            line.to_left = before.to_left;
        }
        line.left = if line.to_left { COLUMN - line.width * scale } else { 0.0 };
        y += room;
        out.lines.push(line);
        if let Some(block) = out.blocks.last_mut() {
            block.lines.end = out.lines.len();
            block.bottom = y;
        }
        if rows.get(out.lines.len()).is_none_or(|next| next.text.id != row.text.id) {
            y += APART;
        }
    }
    (out, whole)
}

/// What `row` holds with the letters `around` gives before and after each of its letters. `line` is the row as it is shaped:
/// letters that became one glyph, and marks and what else belongs to a letter, stay together. Between two letters that ask
/// for the same one it stands once.
fn surrounded(row: &Row<'_>, line: &StringLine, around: &Around, doc: &Doc) -> Vec<Put> {
    let mut starts: Vec<usize> = line.glyphs.iter().filter(|g| g.on.is_none()).map(|g| g.item).collect();
    starts.sort_unstable();
    starts.dedup();
    let mut starts = starts.into_iter().peekable();
    let mut out: Vec<Put> = Vec::with_capacity(row.puts.len() * 3);
    let mut after: Option<Arc<str>> = None;
    for (i, put) in row.puts.iter().enumerate() {
        if starts.next_if_eq(&i).is_some() {
            let two = put.glyph(row.text).filter(|name| !is_space(doc, put, name)).and_then(|name| around(doc, &Arc::from(name)));
            let (before, next) = two.map_or((None, None), |[before, next]| (Some(before), Some(next)));
            let last = after.take();
            out.extend(
                last.iter()
                    .chain(before.iter().filter(|before| last.as_ref() != Some(*before)))
                    .map(|name| Put { item: item(doc, name), from: None }),
            );
            after = next;
        }
        out.push(Put { item: put.item.clone(), from: put.from });
    }
    out.extend(after.map(|name| Put { item: item(doc, &name), from: None }));
    out
}

/// Whether nothing is drawn there because it is a space between words.
fn is_space(doc: &Doc, put: &Put, name: &str) -> bool {
    let typed = match &put.item {
        Item::Glyph { typed, .. } => *typed,
        _ => None,
    };
    let code = || doc.order.entry(name).and_then(|e| e.code).and_then(char::from_u32);
    typed.or_else(code).is_some_and(|c| c.is_whitespace() || c.is_control())
}

/// Every height the font has for all letters. One it keeps for some letters only is left out, and so is one that only
/// some masters of the blend have.
fn heights_of(view: &View) -> Vec<f64> {
    let font = &view.doc.font;
    let blend = view.weight().map(|w| w.blend.as_slice()).unwrap_or_default();
    let of = |d: MetricId| blend.iter().filter_map(|(id, part)| Some(font.master(id).ok()?.metric_values.on(d)?.pos * part)).sum::<f64>();
    let plain = font.metrics.iter().filter(|d| d.filter.is_none() && d.kind != metric::ITALIC_ANGLE);
    let plain = plain.filter(|d| !zones::lacked(font, blend, d.id));
    plain.map(|d| of(d.id)).filter(|y| y.is_finite()).collect()
}

fn zones_of(view: &View) -> Vec<(f64, f64)> {
    zones::bands(&view.doc.font, view.weight().map(|w| w.blend.as_slice()).unwrap_or_default())
}

fn feature(text: &str) -> Option<FeatureSetting> {
    let (name, value) = match (text.strip_prefix('-'), text.split_once('=')) {
        (Some(name), _) => (name, 0),
        (None, Some((name, value))) => (name, value.parse().ok()?),
        (None, None) => (text, 1),
    };
    Some(FeatureSetting { tag: glyphcraft_textlayout::tag(name)?, value, range: None })
}

/// The lines as the engine shapes them, one ask for each weight and set of features; `None` for one that is not shaped.
/// The second value is `false` while something is still being made: until then a line stands as the last font shaped it.
fn shape(rows: &[Row<'_>], cx: &mut PlaceCx<'_>) -> (Vec<Option<StringLine>>, bool) {
    let mut out: Vec<Option<StringLine>> = rows.iter().map(|_| None).collect();
    let mut whole = true;
    let mut left: Vec<usize> = (0..rows.len()).filter(|i| rows.get(*i).is_some_and(|row| !row.text.plain)).collect();
    while let Some(first) = left.first().and_then(|i| rows.get(*i)) {
        let alike = |r: &Row<'_>| {
            r.key == first.key && r.features == first.features && r.text.rtl == first.text.rtl && r.text.language == first.text.language
        };
        let (same, rest): (Vec<usize>, Vec<usize>) = left.iter().copied().partition(|i| rows.get(*i).is_some_and(alike));
        left = rest;
        let Some(weight) = first.view.weight() else { continue };
        let place = weight.drawn.clone().map_or_else(|| Place::Location(weight.location.clone()), Place::Master);
        let mut ask = LinesAsk::new(same.iter().filter_map(|i| rows.get(*i)).map(typed).collect(), place);
        ask.features = first.features.iter().filter_map(|f| feature(f)).collect();
        ask.rtl = first.text.rtl;
        ask.locale = first.text.locale().map(str::to_string);
        ask.finished = cx.drawing.is_some();
        match cx.lines(&ask) {
            Ok(LinesNow::Ready(lines)) if lines.shaped => {
                whole &= !lines.passing;
                for (i, line) in same.iter().zip(lines.lines) {
                    if let Some(slot) = out.get_mut(*i) {
                        *slot = Some(line).filter(|l| l.error.is_none());
                    }
                }
            }
            Ok(LinesNow::Building) => {
                whole = false;
                for (i, line) in same.iter().zip(cx.lines_before(&ask)) {
                    if let Some(slot) = out.get_mut(*i) {
                        *slot = line;
                    }
                }
            }
            Ok(LinesNow::Ready(_)) | Err(_) => {}
        }
    }
    (out, whole)
}

/// A line shaped with a font that has a rule the open one lacks, at the widths and in the drawings of the open one.
fn tried(row: &Row<'_>, shaper: &PreviewShaper, view: &View) -> StringLine {
    let items: Vec<Reach> = match typed(row) {
        LineText::Text(text) => {
            let known = shaper.nominal(text.chars());
            text.chars().zip(known).map(|(c, glyph)| if glyph.is_some() { Reach::Glyph(c) } else { Reach::Missing(c) }).collect()
        }
        LineText::Glyphs(names) => {
            names.iter().map(|n| shaper.char_of(&view.doc.font, n, None).map_or(Reach::Missing('\u{FFFD}'), Reach::Glyph)).collect()
        }
    };
    let features: Vec<FeatureSetting> = row.features.iter().filter_map(|f| feature(f)).collect();
    let drawn = view.weight().is_some_and(|w| w.drawn.is_some());
    let advance = |glyph: u16| shaper.glyph_name(glyph).filter(|_| drawn).map(|name| view.get(name).width.round() as i32);
    let look = Look { shaper, language: row.text.locale(), features: &features, advance: &advance, units_per_em: view.em() };
    strings::shape_string(&items, row.text.rtl, &look)
}

/// A line as the engine takes it: by its characters, or by names when one of its letters was given by name.
fn typed(row: &Row<'_>) -> LineText {
    let char_of = |put: &Put| match &put.item {
        Item::Glyph { typed, .. } => *typed,
        Item::Missing(c) => Some(*c),
        Item::Placeholder | Item::LineBreak => None,
    };
    if let Some(text) = row.puts.iter().map(char_of).collect::<Option<String>>() {
        return LineText::Text(text);
    }
    let name = |put: &Put| match &put.item {
        Item::Missing(c) => c.to_string(),
        _ => put.glyph(row.text).unwrap_or_default().to_string(),
    };
    LineText::Glyphs(row.puts.iter().map(name).collect())
}

/// The letters of a line side by side with their kerning, where it could not be shaped or its text is [`Text::plain`].
fn plain(row: &Row<'_>, view: &View) -> StringLine {
    let flow = |name: &str| view.doc.order.flow(name);
    let items = row.puts.iter().map(|put| put.glyph(row.text).filter(|n| view.doc.font.glyph(n).is_some())).enumerate();
    let mut items: Vec<(usize, Option<&str>)> = items.collect();
    let rtl = row.text.rtl.unwrap_or_else(|| items.iter().filter_map(|(_, n)| *n).map(flow).find(|f| *f != Flow::Either) == Some(Flow::ToLeft));
    if rtl {
        items.reverse();
    }
    let mut line = StringLine { rtl, ..StringLine::default() };
    let mut before: Option<&str> = None;
    for (i, name) in items {
        let missing = match row.puts.get(i).map(|put| &put.item) {
            Some(Item::Missing(c)) => *c,
            _ => '\u{FFFD}',
        };
        let (shown, advance) = name.map_or((Shown::Missing(missing), view.em() * MISSING), |name| (Shown::Glyph(Arc::from(name)), room(view, name)));
        let x = line.length + before.zip(name).map_or(0.0, |(a, b)| view.kern(a, b));
        line.glyphs.push(StringGlyph { shown, item: i, x, y: 0.0, advance, on: None });
        line.length = x + advance;
        before = name;
    }
    line
}

/// How wide a letter is on a line that is not shaped. One without a picture at the weight of the line, for which nothing
/// says how wide it is, has the room of its drawings in the parts the weight has of them, and at least that of its sign.
fn room(view: &View, name: &str) -> f64 {
    let drawn = view.get(name);
    if drawn.lacks.is_none() || drawn.width > 0.0 {
        return drawn.width;
    }
    let blend = view.weight().map(|weight| weight.blend.as_slice()).unwrap_or_default();
    let width: f64 = blend.iter().filter_map(|(id, part)| Some(view.doc.font.glyph(name)?.layer(id)?.width * part)).sum();
    f64::from(lacking::width(if width.is_finite() { width as f32 } else { 0.0 }, view.em() as f32))
}

/// A letter without a picture at the weight of its line has no width of its own: it takes the room the line gives it, so
/// that one can point at it and hold it.
fn with_room(drawn: Rc<Drawn>, advance: f64) -> Rc<Drawn> {
    if drawn.lacks.is_none() || drawn.width > 0.0 {
        return drawn;
    }
    Rc::new(Drawn { lacks: drawn.lacks.clone(), ..Drawn::new(BezPath::new(), advance) })
}

/// Puts the glyphs of the font that a shaped line lacks into their places. The font lines are shaped with is built as the
/// exported one: glyphs that are not exported (corner parts among them) are not in it, and no character reaches `.notdef`.
fn put_in(line: &mut StringLine, row: &Row<'_>, view: &View) {
    let mut shift = 0.0;
    for glyph in &mut line.glyphs {
        glyph.x += shift;
        let name = row.puts.get(glyph.item).and_then(|put| put.glyph(row.text));
        if let Some(name) = name.filter(|name| matches!(glyph.shown, Shown::Missing(_)) && view.doc.font.glyph(name).is_some()) {
            let advance = room(view, name);
            shift += advance - glyph.advance;
            (glyph.shown, glyph.advance) = (Shown::Glyph(Arc::from(name)), advance);
        }
    }
    line.length += shift;
}

/// The letters and gaps of a line. Its place on the canvas is still to be said.
fn stand(row: &Row<'_>, view: View, shaped: Option<StringLine>) -> Line {
    let mut line = shaped.unwrap_or_else(|| plain(row, &view));
    put_in(&mut line, row, &view);
    let mut starts: Vec<usize> = line.glyphs.iter().map(|g| g.item).collect();
    starts.sort_unstable();
    starts.dedup();
    let items = |from: usize| {
        let next = starts.get(starts.partition_point(|s| *s <= from)).copied().unwrap_or(row.puts.len());
        let own = |put: &Put| put.from;
        let mut covered = row.puts.iter().take(next.max(from + 1)).skip(from).filter_map(own);
        if let Some(first) = covered.next() {
            return first..covered.next_back().unwrap_or(first) + 1;
        }
        // A letter that was put there has the place of the one after it, and none of the items.
        let at = row.puts.iter().skip(from).find_map(own).unwrap_or(row.items.end);
        at..at
    };
    let letter = |g: &StringGlyph| {
        let (name, missing, drawn) = match &g.shown {
            Shown::Glyph(name) => (Arc::clone(name), None, with_room(view.get(name), g.advance)),
            Shown::Missing(c) => {
                // A line that was shaped by names does not say which character it lacks.
                let own = row.puts.get(g.item).and_then(|put| if let Item::Missing(own) = &put.item { Some(*own) } else { None });
                (Arc::from(""), own.or(Some(*c)), Rc::new(Drawn::new(BezPath::new(), g.advance)))
            }
        };
        let to_left = match view.doc.order.flow(&name) {
            Flow::ToLeft => true,
            Flow::ToRight => false,
            Flow::Either => line.rtl,
        };
        Letter { name, missing, drawn, items: items(g.item), x: g.x, y: g.y, to_left, on: g.on.as_ref().map(|on| on.glyph) }
    };
    let letters: Vec<Letter> = line.glyphs.iter().map(letter).collect();
    let mut gaps = Vec::new();
    let mut before: Option<(usize, &Letter)> = None;
    for (right, b) in letters.iter().enumerate().filter(|(_, l)| l.stands()) {
        if let Some((left, a)) = before.filter(|(_, a)| a.missing.is_none() && b.missing.is_none()) {
            gaps.push(Gap { left, right, from: a.x + a.drawn.width, to: b.x, kern: view.kern(&a.name, &b.name) });
        }
        before = Some((right, b));
    }
    Line {
        text: row.text.id,
        row: row.row,
        items: row.items.clone(),
        scale: 1.0,
        left: 0.0,
        base: 0.0,
        top: 0.0,
        bottom: 0.0,
        width: line.length,
        to_left: line.rtl,
        heights: Rc::default(),
        zones: Rc::default(),
        letters,
        gaps,
        view,
    }
}
