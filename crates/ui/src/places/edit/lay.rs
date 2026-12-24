//! The texts of a canvas laid out: where every line, letter and gap stands.
//!
//! The lines are shaped by the engine ([`PlaceCx::lines`]): joined letters, marks on their letters, both directions, the
//! features of the line and the kerning of its weight. [`lay`] runs when the texts, the font or the row of weights
//! changed, never in a pass without a change ([`super::Canvas::follow`]). Lines are in the coordinates of the canvas and
//! what is in them in those of the line (`eye.rs`).

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use craft::behavior::kurbo::{BezPath, Rect as Area, Shape as _};
use glyphcraft_engine::cmd::preview_line::Place;
use glyphcraft_engine::cmd::text_preview_lines::{LineText, LinesAsk, MAX_LINES};
use glyphcraft_model::metric;
use glyphcraft_textlayout::shaping::FeatureSetting;
use glyphcraft_textlayout::strings::{self, Look, Reach, Shown, StringGlyph, StringLine};
use glyphcraft_textlayout::{Item, PreviewShaper};

use super::eye::Eye;
use super::texts::{Spot, Stack, Text, TextId};
use crate::places::PlaceCx;
use crate::places::shared::order::Flow;
use crate::places::shared::store::{Drawn, View};
use crate::shell::line_work::LinesNow;

/// The room over the lines of a text for its name, and under them, on the canvas.
pub const HEAD: f64 = 34.0;
const FOOT: f64 = 14.0;
/// Where lines read from right to left end: those read from left to right begin at 0. A fixed place, so that no text
/// moves while one types in another.
pub const COLUMN: f64 = 1_000.0;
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
    /// The items of the text it stands for: several for joined letters. Marks have those of their letter.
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

/// A height line.
#[derive(Clone, Debug, PartialEq)]
pub struct Height {
    /// As the font calls it.
    pub name: String,
    pub y: f64,
}

/// A line of a text.
pub struct Line {
    pub text: TextId,
    /// Its number in the text, and its items there.
    pub row: usize,
    pub items: Range<usize>,
    /// The font at the weight of the line. Read letters and kerning of this line here, not in [`PlaceCx::view`].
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
    pub heights: Rc<Vec<Height>>,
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
        let last = self.letters.iter().filter(|l| l.on.is_none() && l.items.end <= item).max_by_key(|l| l.items.end);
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

/// The canvas laid out, from top to bottom. The person's texts begin at 0 and the strip ends there, so an offer moves none
/// of them.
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

/// A line before it is laid out.
struct Row<'a> {
    text: &'a Text,
    row: usize,
    items: Range<usize>,
    weight: usize,
    features: &'a [String],
}

/// Lays `stack` out. `false` beside it says that it has to be done again in the next pass: a font for shaping is being
/// built, or letters between two drawings are being made.
pub fn lay(stack: &Stack, cx: &mut PlaceCx<'_>) -> (Laid, bool) {
    let doc = Rc::clone(&cx.view.doc);
    let of = |text: &'_ Text, row: usize| text.at_of(row).find(&doc.weights).unwrap_or(doc.start);
    let rows: Vec<Row<'_>> = stack
        .texts()
        .flat_map(|text| {
            let rows = text.rows().into_iter().enumerate();
            rows.map(move |(row, items)| Row { text, row, items, weight: of(text, row), features: text.features_of(row) })
        })
        .take(MAX_LINES)
        .collect();
    let (mut shaped, whole) = shape(&rows, cx);
    if let Some(trial) = stack.trial()
        && let Some(at) = rows.iter().position(|row| (row.text.id, row.row) == (trial.text, trial.row))
        && let (Some(row), Some(slot)) = (rows.get(at), shaped.get_mut(at))
    {
        *slot = Some(tried(row, &trial.shaper, &cx.view.at(row.weight))).filter(|line| line.error.is_none());
    }
    let mut heights: Vec<(usize, Rc<Vec<Height>>)> = Vec::new();
    let mut out = Laid::default();
    let mut y = 0.0;
    let mut below = None;
    for (row, shaped) in rows.iter().zip(shaped) {
        let view = cx.view.at(row.weight);
        if out.blocks.last().is_none_or(|b| b.text != row.text.id) {
            // The strip ends where the person's texts begin.
            if below.is_none() && stack.strip().is_none_or(|offer| offer.text.id != row.text.id) {
                below = Some(y);
            }
            out.blocks.push(Block { text: row.text.id, lines: out.lines.len()..out.lines.len(), top: y, bottom: y });
            y += HEAD;
        }
        let (high, low) = (level(&view, metric::ASCENDER, 0.74), level(&view, metric::DESCENDER, -0.26));
        let scale = f64::from(row.text.size) / view.em();
        let em = (high - low).max(1.0) * scale;
        let room = em * f64::from(row.text.lead);
        let lines = match heights.iter().find(|(weight, _)| *weight == row.weight) {
            Some((_, lines)) => Rc::clone(lines),
            None => {
                let lines = Rc::new(heights_of(&view));
                heights.push((row.weight, Rc::clone(&lines)));
                lines
            }
        };
        let base = y + (room - em) / 2.0 + high * scale;
        let mut line = stand(row, view, shaped);
        (line.scale, line.base, line.top, line.bottom, line.heights) = (scale, base, y, y + room, lines);
        // An empty line goes the way of the one it was made under.
        if line.letters.is_empty()
            && row.text.rtl.is_none()
            && let Some(before) = out.lines.last().filter(|before| before.text == row.text.id)
        {
            line.to_left = before.to_left;
        }
        line.left = if line.to_left { COLUMN - line.width * scale } else { 0.0 };
        y += room;
        out.lines.push(line);
        if let Some(block) = out.blocks.last_mut() {
            block.lines.end = out.lines.len();
            block.bottom = y + FOOT;
        }
        if rows.get(out.lines.len()).is_none_or(|next| next.text.id != row.text.id) {
            y += FOOT;
        }
    }
    let up = below.unwrap_or(y);
    for block in &mut out.blocks {
        (block.top, block.bottom) = (block.top - up, block.bottom - up);
    }
    for line in &mut out.lines {
        (line.top, line.bottom, line.base) = (line.top - up, line.bottom - up, line.base - up);
    }
    (out, whole)
}

/// A height of the font at the weight of `view`; without it `or` parts of the em.
fn level(view: &View, kind: &str, or: f64) -> f64 {
    let font = &view.doc.font;
    let Some(weight) = view.weight() else { return or * view.em() };
    let of = |(id, part): &(String, f64)| font.master(id).ok().map(|m| font.metric_pos(m, kind, or * view.em()) * part);
    let sum: f64 = weight.blend.iter().filter_map(of).sum();
    if sum.is_finite() { sum } else { or * view.em() }
}

/// Every height the font has for all letters. One it keeps for some letters only is left out.
fn heights_of(view: &View) -> Vec<Height> {
    let font = &view.doc.font;
    let blend = view.weight().map(|w| w.blend.as_slice()).unwrap_or_default();
    let of = |i: usize| blend.iter().filter_map(|(id, part)| Some(font.master(id).ok()?.metric_values.get(i)?.pos * part)).sum::<f64>();
    let plain = font.metrics.iter().enumerate().filter(|(_, d)| d.filter.is_none() && d.kind != metric::ITALIC_ANGLE);
    let named = plain.map(|(i, d)| Height { name: d.name.clone().unwrap_or_else(|| d.kind.clone()), y: of(i) });
    named.filter(|h| h.y.is_finite()).collect()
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
/// The second value is `false` while something is still being made.
fn shape(rows: &[Row<'_>], cx: &mut PlaceCx<'_>) -> (Vec<Option<StringLine>>, bool) {
    let mut out: Vec<Option<StringLine>> = rows.iter().map(|_| None).collect();
    let weights = Rc::clone(&cx.view.doc.weights);
    let mut whole = true;
    let mut left: Vec<usize> = (0..rows.len()).filter(|i| rows.get(*i).is_some_and(|row| !row.text.plain)).collect();
    while let Some(first) = left.first().and_then(|i| rows.get(*i)) {
        let alike = |r: &Row<'_>| {
            r.weight == first.weight && r.features == first.features && r.text.rtl == first.text.rtl && r.text.language == first.text.language
        };
        let (same, rest): (Vec<usize>, Vec<usize>) = left.iter().copied().partition(|i| rows.get(*i).is_some_and(alike));
        left = rest;
        let Some(weight) = weights.get(first.weight) else { continue };
        let place = weight.drawn.clone().map_or_else(|| Place::Location(weight.location.clone()), Place::Master);
        let mut ask = LinesAsk::new(same.iter().filter_map(|i| rows.get(*i)).map(typed).collect(), place);
        ask.features = first.features.iter().filter_map(|f| feature(f)).collect();
        ask.rtl = first.text.rtl;
        ask.locale = first.text.locale().map(str::to_string);
        match cx.lines(&ask) {
            Ok(LinesNow::Ready(lines)) if lines.shaped => {
                for (i, line) in same.iter().zip(lines.lines) {
                    if let Some(slot) = out.get_mut(*i) {
                        *slot = Some(line).filter(|l| l.error.is_none());
                    }
                }
            }
            Ok(LinesNow::Building) => whole = false,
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
    let items = row.text.items.items().get(row.items.clone()).unwrap_or_default();
    let char_of = |item: &Item| match item {
        Item::Glyph { typed, .. } => *typed,
        Item::Missing(c) => Some(*c),
        Item::Placeholder | Item::LineBreak => None,
    };
    if let Some(text) = items.iter().map(char_of).collect::<Option<String>>() {
        return LineText::Text(text);
    }
    let name = |(i, item): (usize, &Item)| match item {
        Item::Missing(c) => c.to_string(),
        _ => row.text.items.item_glyph(row.items.start + i).unwrap_or_default().to_string(),
    };
    LineText::Glyphs(items.iter().enumerate().map(name).collect())
}

/// The letters of a line side by side with their kerning, where it could not be shaped or its text is [`Text::plain`].
fn plain(row: &Row<'_>, view: &View) -> StringLine {
    let flow = |name: &str| view.doc.order.flow(name);
    let items = row.items.clone().map(|i| (i, row.text.items.item_glyph(i).filter(|n| view.doc.font.glyph(n).is_some())));
    let mut items: Vec<(usize, Option<&str>)> = items.collect();
    let rtl = row.text.rtl.unwrap_or_else(|| items.iter().filter_map(|(_, n)| *n).map(flow).find(|f| *f != Flow::Either) == Some(Flow::ToLeft));
    if rtl {
        items.reverse();
    }
    let mut line = StringLine { rtl, ..StringLine::default() };
    let mut before: Option<&str> = None;
    for (i, name) in items {
        let missing = match row.text.items.items().get(i) {
            Some(Item::Missing(c)) => *c,
            _ => '\u{FFFD}',
        };
        let (shown, advance) =
            name.map_or((Shown::Missing(missing), view.em() * MISSING), |name| (Shown::Glyph(Arc::from(name)), view.get(name).width));
        let x = line.length + before.zip(name).map_or(0.0, |(a, b)| view.kern(a, b));
        line.glyphs.push(StringGlyph { shown, item: i - row.items.start, x, y: 0.0, advance, on: None });
        line.length = x + advance;
        before = name;
    }
    line
}

/// The letters and gaps of a line. Its place on the canvas is still to be said.
fn stand(row: &Row<'_>, view: View, shaped: Option<StringLine>) -> Line {
    let line = shaped.unwrap_or_else(|| plain(row, &view));
    let mut starts: Vec<usize> = line.glyphs.iter().map(|g| g.item).collect();
    starts.sort_unstable();
    starts.dedup();
    let items = |from: usize| {
        let next = starts.get(starts.partition_point(|s| *s <= from)).copied().unwrap_or(row.items.len());
        row.items.start + from..row.items.start + next.max(from + 1)
    };
    let letter = |g: &StringGlyph| {
        let (name, missing, drawn) = match &g.shown {
            Shown::Glyph(name) => (Arc::clone(name), None, view.get(name)),
            Shown::Missing(c) => (Arc::from(""), Some(*c), Rc::new(Drawn::new(BezPath::new(), g.advance))),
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
        letters,
        gaps,
        view,
    }
}
