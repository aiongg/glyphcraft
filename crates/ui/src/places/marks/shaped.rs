//! Letters with their marks, shaped: joined, in clusters, each mark on the glyph that holds it.
//!
//! The engine lays a line out once (`PlaceCx::lines`) and says which glyph holds each mark, by which places. From that a
//! line is laid out again at any weight, and after a place has moved, without shaping: what stands on a letter goes
//! where the two places meet. A line is shaped anew when the glyphs, the names of their places, the features, the kerning
//! or the font's settings change.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use egui::{Color32, Pos2, Rect, Ui};
use glyphcraft_engine::cmd::preview_line::Place;
use glyphcraft_engine::cmd::text_preview_lines::{LineText, LinesAsk, MAX_LINES};
use glyphcraft_model::{Features, Font, FontInfo, Kerning};
use glyphcraft_textlayout::strings::{Shown, StringLine, is_ignorable};

use super::draw;
use super::known::{Known, On, Put, Spots};
use crate::places::PlaceCx;
use crate::places::shared::doc::Doc;
use crate::places::shared::order::Order;
use crate::places::shared::store::View;
use crate::places::shared::weights::Weight;
use crate::shell::line_work::LinesNow;

/// Most lines kept; past it they are shaped again.
const MAX_KEPT: usize = 20_000;
/// Most lines of one call: what they hold together stays far below what the engine takes.
const BATCH: usize = 1_000;
/// Longest line asked for, in characters or glyphs.
const LONGEST: usize = 20;
/// The room of a character the font lacks, in ems.
const MISSING: f64 = 0.5;

/// What a shaper puts under a mark that has no letter to go on.
const CIRCLE: char = '\u{25CC}';

/// Whether a combination can be read as it stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Every mark sits on something, or takes room of its own.
    Sits,
    /// A mark has no place.
    Loose,
    /// The font lacks a character of it.
    Lacks,
    /// The letter does not take the mark: the shaper put a dotted circle between them.
    Unwritten,
}

/// A glyph of a shaped line.
#[derive(Clone, Debug)]
struct Piece {
    shown: Shown,
    /// The first character or glyph of the line it came from.
    item: usize,
    /// A mark the font draws its letter with when it takes the letter apart: it stands where the font puts it.
    within: bool,
    /// Where it stands from the end of the one before it.
    lead: f64,
    y: f64,
    /// What it takes of the line beyond its own width; `None` when it takes nothing.
    extra: Option<f64>,
    on: Option<On>,
}

/// A shaped line, as it can be laid out at any weight.
#[derive(Clone, Debug)]
pub struct Shape {
    pieces: Vec<Piece>,
    pub state: State,
}

/// A mark and what holds it: its own place `by`, and the place `at` of the holder.
#[derive(Clone, Debug, PartialEq)]
pub struct Hold {
    pub mark: Arc<str>,
    pub by: Arc<str>,
    pub holder: Arc<str>,
    pub at: Arc<str>,
}

/// A line laid out at a weight, in font units from its left end.
#[derive(Clone, Debug, Default)]
pub struct Laid {
    pub puts: Vec<Put>,
    /// The characters the font lacks, and where they stand.
    pub missing: Vec<(char, f64)>,
    pub width: f64,
}

/// The advance of a glyph at a weight, read from its drawings.
fn advance(font: &Font, weight: &Weight, name: &str) -> f64 {
    let Some(glyph) = font.glyph(name) else { return 0.0 };
    weight.blend.iter().filter_map(|(master, part)| glyph.layer(master).map(|l| l.width * part)).sum()
}

/// The name of a glyph without its forms: `uni0650` for `uni0650.small`.
pub(super) fn stem(name: &str) -> &str {
    name.split_once('.').map_or(name, |(stem, _)| if stem.is_empty() { name } else { stem })
}

impl Piece {
    fn name(&self) -> Option<&Arc<str>> {
        match &self.shown {
            Shown::Glyph(name) => Some(name),
            Shown::Missing(_) => None,
        }
    }

    /// A mark that needs a place on a letter and has none, or sits by one that is not for its kind.
    fn is_loose(&self, known: &Known) -> bool {
        let loose = |n: &Arc<str>| known.stands_on(n) && (self.on.is_none() || known.is_otherwise(n));
        !self.within && self.name().is_some_and(loose)
    }
}

impl Shape {
    /// `circle` is the font's dotted circle, for a line that does not have one of its own; `within` are the marks its
    /// letters are drawn with ([`Known::marks_within`]).
    pub(super) fn of(line: &StringLine, known: &Known, weight: &Weight, circle: Option<&Arc<str>>, within: Vec<Arc<str>>) -> Shape {
        let mut pen = 0.0;
        let mut pieces = Vec::with_capacity(line.glyphs.len());
        for g in &line.glyphs {
            let own = match &g.shown {
                Shown::Glyph(name) => advance(&known.font, weight, name),
                Shown::Missing(_) => known.em() * MISSING,
            };
            let on = g.on.as_ref().map(|h| On { glyph: h.glyph, at: h.anchor.as_str().into(), by: h.mark.as_str().into() });
            let extra = (g.advance != 0.0).then_some(g.advance - own);
            pieces.push(Piece { shown: g.shown.clone(), item: g.item, within: false, lead: g.x - pen, y: g.y, extra, on });
            pen += g.advance;
        }
        let mut shape = Shape::told(pieces, known, within);
        if shape.state != State::Lacks && circle.is_some_and(|c| shape.names().any(|n| n == c)) {
            shape.state = State::Unwritten;
        }
        shape
    }

    /// `text` put together by the places alone: for a font whose features cannot be read.
    fn plain(text: &LineText, known: &Known, doc: &Doc, weight: &Weight) -> Shape {
        let (items, signs): (Vec<usize>, Vec<Shown>) = match text {
            LineText::Text(text) => {
                let typed = text.chars().enumerate().filter(|(_, c)| !is_ignorable(*c));
                typed.map(|(i, c)| (i, doc.letter(c).map_or(Shown::Missing(c), |n| Shown::Glyph(Arc::clone(n))))).unzip()
            }
            LineText::Glyphs(names) => names.iter().enumerate().map(|(i, n)| (i, Shown::Glyph(n.as_str().into()))).unzip(),
        };
        let names: Option<Vec<Arc<str>>> = signs
            .iter()
            .map(|s| match s {
                Shown::Glyph(name) => Some(Arc::clone(name)),
                Shown::Missing(_) => None,
            })
            .collect();
        let puts = names.and_then(|names| known.compose(weight, &names));
        let piece = |(i, shown): (usize, Shown)| {
            let mark = matches!(&shown, Shown::Glyph(name) if known.stands_on(name));
            let on = puts.as_ref().and_then(|p| p.get(i)).and_then(|p| p.on.clone());
            let item = items.get(i).copied().unwrap_or(i);
            Piece { shown, item, within: false, lead: 0.0, y: 0.0, extra: (!mark).then_some(0.0), on }
        };
        Shape::told(signs.into_iter().enumerate().map(piece).collect(), known, Vec::new())
    }

    fn told(mut pieces: Vec<Piece>, known: &Known, mut within: Vec<Arc<str>>) -> Shape {
        let lacks = pieces.iter().any(|p| matches!(p.shown, Shown::Missing(_)));
        for p in pieces.iter_mut().filter(|p| p.on.is_none()) {
            if let Shown::Glyph(name) = &p.shown
                && let Some(at) = within.iter().position(|w| stem(w) == stem(name))
            {
                within.swap_remove(at);
                p.within = true;
            }
        }
        let loose = |p: &Piece| p.is_loose(known);
        let state = if lacks {
            State::Lacks
        } else if pieces.len() > 1 && pieces.iter().any(loose) {
            State::Loose
        } else {
            State::Sits
        };
        Shape { pieces, state }
    }

    pub fn names(&self) -> impl Iterator<Item = &Arc<str>> {
        self.pieces.iter().filter_map(Piece::name)
    }

    /// The glyph the letter shows as: the first that is no mark, which may be a form of it or the letter without its dots.
    pub fn letter(&self, known: &Known) -> Option<&Arc<str>> {
        self.names().find(|n| !known.is_mark(n)).or_else(|| self.names().find(|n| !known.stands_on(n)))
    }

    /// Whether the next marks from the piece `from` on have a mark above among them.
    fn above_from(&self, known: &Known, from: usize) -> bool {
        let next = self.pieces.iter().skip(from).filter_map(Piece::name);
        next.take_while(|n| known.is_mark(n) || known.is_above(n)).any(|n| known.is_above(n))
    }

    /// The letters whose dot goes under a mark above and that such a mark follows, as a glyph of its own.
    pub fn under_marks<'s>(&'s self, known: &'s Known) -> impl Iterator<Item = &'s Arc<str>> {
        let names = self.pieces.iter().enumerate().filter_map(|(i, p)| Some((i, p.name()?)));
        names.filter(move |(i, name)| known.is_dotted(name) && self.above_from(known, i + 1)).map(|(_, name)| name)
    }

    /// The first mark without a place, and the glyph it was meant for.
    pub fn loose(&self, known: &Known) -> Option<(Arc<str>, Arc<str>)> {
        let mark = self.pieces.iter().filter(|p| p.is_loose(known)).find_map(Piece::name)?;
        Some((Arc::clone(self.letter(known)?), Arc::clone(mark)))
    }

    /// Of every glyph, in the order of [`Laid::puts`], whether it is a mark without a place.
    pub fn astray<'s>(&'s self, known: &'s Known) -> impl Iterator<Item = bool> + 's {
        self.pieces.iter().filter(|p| p.name().is_some()).map(move |p| p.is_loose(known))
    }

    /// Which glyph of the line wears the mark `mark`, or the form of it that stands there: `Some(None)` when none does.
    /// `None` when no mark stands there, as where letter and mark became one drawing.
    pub fn wearer(&self, known: &Known, mark: &str) -> Option<Option<&Arc<str>>> {
        let marks = || self.pieces.iter().filter(|p| !p.within && p.name().is_some_and(|n| known.is_mark(n)));
        let one = marks().find(|p| p.name().is_some_and(|n| **n == *mark));
        let one = one.or_else(|| marks().find(|p| p.name().is_some_and(|n| stem(n) == stem(mark)))).or_else(|| marks().next())?;
        Some(one.on.as_ref().and_then(|on| self.pieces.get(on.glyph)).and_then(Piece::name))
    }

    /// Whether the character `item` of the line shows as the glyph `name`, by itself or with others.
    pub fn shows(&self, item: usize, name: &str) -> bool {
        self.pieces.iter().any(|p| p.item == item && p.name().is_some_and(|n| **n == *name))
    }

    /// The line at a weight, with the places as `known` has them.
    pub fn lay(&self, known: &Known, weight: &Weight) -> Laid {
        self.lay_by(known, weight, &|glyph| known.spots(weight, glyph))
    }

    /// The line at a weight, with the places `spots` gives, which may be those of a change under way.
    pub fn lay_by(&self, known: &Known, weight: &Weight, spots: Spots<'_>) -> Laid {
        let spot = |glyph: &str, name: &str| spots(glyph).into_iter().find(|s| *s.name == *name);
        let mut out = Laid::default();
        let mut at: Vec<Option<(f64, f64)>> = Vec::with_capacity(self.pieces.len());
        for p in &self.pieces {
            at.push(p.on.is_none().then_some((out.width + p.lead, p.y)));
            if let Some(extra) = p.extra {
                out.width += extra
                    + match &p.shown {
                        Shown::Glyph(name) => advance(&known.font, weight, name),
                        Shown::Missing(_) => known.em() * MISSING,
                    };
            }
        }
        // A mark on a mark waits for the one below it.
        for _ in 0..self.pieces.len() {
            let mut waits = false;
            for (i, p) in self.pieces.iter().enumerate() {
                let (Some(on), Some(None)) = (&p.on, at.get(i)) else { continue };
                let Some((x, y)) = at.get(on.glyph).copied().flatten() else {
                    waits = true;
                    continue;
                };
                let holder = self.pieces.get(on.glyph).map(|h| &h.shown);
                let there = match (holder, &p.shown) {
                    (Some(Shown::Glyph(holder)), Shown::Glyph(mark)) => spot(holder, &on.at).zip(spot(mark, &on.by)),
                    _ => None,
                };
                let (dx, dy) = there.map_or((0.0, 0.0), |(a, b)| (a.x - b.x, a.y - b.y));
                if let Some(slot) = at.get_mut(i) {
                    *slot = Some((x + dx, y + dy));
                }
            }
            if !waits {
                break;
            }
        }
        for (p, at) in self.pieces.iter().zip(&at) {
            let (x, y) = at.unwrap_or_default();
            match &p.shown {
                Shown::Glyph(name) => out.puts.push(Put { on: p.on.clone(), ..Put::new(name, x, y) }),
                Shown::Missing(c) => out.missing.push((*c, x)),
            }
        }
        out
    }
}

impl Laid {
    /// The box of everything drawn, in font units with y up: left, bottom, right, top.
    pub fn bounds(&self, view: &View) -> Option<(f64, f64, f64, f64)> {
        let mut all: Option<(f64, f64, f64, f64)> = None;
        for put in &self.puts {
            let Some(b) = view.get(&put.name).bounds else { continue };
            let one = (b.x0 + put.dx, b.y0 + put.dy, b.x1 + put.dx, b.y1 + put.dy);
            all = Some(all.map_or(one, |a| (a.0.min(one.0), a.1.min(one.1), a.2.max(one.2), a.3.max(one.3))));
        }
        all
    }

    /// Draws the line with its start on the baseline at `at`. A character the font lacks shows in the window's own type.
    pub fn draw(&self, ui: &Ui, cx: &PlaceCx<'_>, at: Pos2, scale: f32, colour: Color32, lacks: Color32) {
        draw(ui, cx, &self.puts, at, scale, colour);
        let em = cx.view.em() as f32 * scale;
        for (c, x) in &self.missing {
            let middle = egui::pos2(at.x + *x as f32 * scale + em * MISSING as f32 / 2.0, at.y);
            let face = crate::places::tokens::font((em * 0.8).clamp(8.0, 200.0));
            crate::places::kit::say(ui, middle, egui::Align2::CENTER_BOTTOM, &c.to_string(), face, lacks);
        }
    }

    /// Draws the line in the middle of `rect`, as large as fits and at most `most` points per unit.
    pub fn draw_in(&self, ui: &Ui, cx: &PlaceCx<'_>, rect: Rect, most: f32, colour: Color32, lacks: Color32) {
        let em = cx.view.em();
        let (x0, y0, x1, y1) = self.bounds(&cx.view).unwrap_or((0.0, 0.0, self.width.max(em * MISSING), em * 0.7));
        let fits = (rect.width() / (x1 - x0).max(1.0) as f32).min(rect.height() / (y1 - y0).max(1.0) as f32);
        let scale = most.min(fits);
        let at = rect.center() + egui::vec2(-((x0 + x1) / 2.0) as f32 * scale, ((y0 + y1) / 2.0) as f32 * scale);
        self.draw(ui, cx, at, scale, colour, lacks);
    }
}

/// The marks the letters of `text` are drawn with.
fn within(text: &LineText, known: &Known, doc: &Doc) -> Vec<Arc<str>> {
    match text {
        LineText::Text(text) => text.chars().filter_map(|c| doc.letter(c)).flat_map(|n| known.marks_within(n)).collect(),
        LineText::Glyphs(names) => names.iter().flat_map(|n| known.marks_within(n)).collect(),
    }
}

/// What the kept lines were shaped with.
struct With {
    doc: u64,
    order: Rc<Order>,
    features: Arc<Features>,
    kerning: Arc<Kerning>,
    info: Arc<FontInfo>,
    named: u64,
}

impl With {
    fn of(known: &Known, doc: &Doc) -> With {
        let font = &known.font;
        let (features, kerning, info) = (Arc::clone(&font.features), Arc::clone(&font.kerning), Arc::clone(&font.info));
        With { doc: doc.id, order: Rc::clone(&known.order), features, kerning, info, named: known.named }
    }

    fn same(&self, other: &With) -> bool {
        self.doc == other.doc
            && self.named == other.named
            && Rc::ptr_eq(&self.order, &other.order)
            && Arc::ptr_eq(&self.features, &other.features)
            && Arc::ptr_eq(&self.kerning, &other.kerning)
            && Arc::ptr_eq(&self.info, &other.info)
    }
}

/// The lines shaped so far.
#[derive(Default)]
pub struct Shapes {
    with: Option<With>,
    kept: HashMap<LineText, Rc<Shape>>,
    /// The kept lines put together plainly while a font is being built for them.
    waiting: HashSet<LineText>,
    /// What keeps the lines from standing as the font means them.
    pub message: Option<String>,
    /// They are put together without the font's features.
    pub plain: bool,
}

impl Shapes {
    /// Forgets what another state of the font gave.
    fn refresh(&mut self, known: &Known, doc: &Doc) {
        let now = With::of(known, doc);
        if !self.with.as_ref().is_some_and(|with| with.same(&now)) || self.kept.len() > MAX_KEPT {
            self.kept.clear();
            self.waiting.clear();
            self.message = None;
            self.plain = false;
            self.with = Some(now);
        }
    }

    /// Shapes those of `texts` that are not kept yet, all at once.
    pub fn ask(&mut self, texts: impl IntoIterator<Item = LineText>, known: &Known, cx: &mut PlaceCx<'_>) {
        let doc = Rc::clone(&cx.view.doc);
        self.refresh(known, &doc);
        let mut new: Vec<LineText> = Vec::new();
        for text in texts {
            let long = match &text {
                LineText::Text(text) => text.chars().count(),
                LineText::Glyphs(names) => names.len(),
            };
            if (1..=LONGEST).contains(&long) && (!self.kept.contains_key(&text) || self.waiting.contains(&text)) && !new.contains(&text) {
                new.push(text);
            }
        }
        let Some(weight) = doc.weights.get(doc.start) else { return };
        let Some(master) = weight.nearest() else { return };
        let circle = doc.letter(CIRCLE);
        for some in new.chunks(BATCH.min(MAX_LINES)) {
            let reply = cx.lines(&LinesAsk::new(some.to_vec(), Place::Master(master.to_string())));
            if !matches!(reply, Ok(LinesNow::Building)) {
                for text in self.waiting.drain() {
                    self.kept.remove(&text);
                }
            }
            let shaped = match reply {
                Ok(LinesNow::Ready(lines)) if lines.shaped => {
                    if let Some(why) = lines.message {
                        self.message = Some(why);
                    }
                    Some(lines.lines)
                }
                Ok(LinesNow::Building) => {
                    self.waiting.extend(some.iter().cloned());
                    None
                }
                Ok(LinesNow::Ready(lines)) => {
                    self.message = Some(lines.message.unwrap_or_default());
                    self.plain = true;
                    None
                }
                Err(why) => {
                    self.message = Some(why);
                    self.plain = true;
                    None
                }
            };
            for (i, text) in some.iter().enumerate() {
                let line = shaped.as_ref().and_then(|l| l.get(i)).filter(|l| l.error.is_none());
                let shape = line.map_or_else(
                    || Shape::plain(text, known, &doc, weight),
                    |line| {
                        let typed = matches!(text, LineText::Text(t) if t.contains(CIRCLE));
                        Shape::of(line, known, weight, circle.filter(|_| !typed), within(text, known, &doc))
                    },
                );
                self.kept.insert(text.clone(), Rc::new(shape));
            }
        }
    }

    /// The kept lines that stand in for shaped ones.
    pub fn waiting(&self) -> &HashSet<LineText> {
        &self.waiting
    }

    /// The shape of `text`, if it was asked for.
    pub fn get(&self, text: &LineText) -> Option<Rc<Shape>> {
        self.kept.get(text).cloned()
    }
}
