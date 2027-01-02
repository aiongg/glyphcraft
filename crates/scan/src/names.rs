//! A name for each letter of a line, and how doubtful it is.
//!
//! Without typed text every candidate is compared with letters of fonts and with the letters
//! learned from typed lines, and the row of candidates that covers the line at the least cost is
//! taken. With typed text the characters are laid over the pieces in their order, so that only
//! the places are open; what lies under a character is learned as a shape of it.
//!
//! A cost is `1 - likeness` plus the difference of the widths; 0 is the same shape.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use glyphcraft_geom::{Affine, BezPath, ParamCurve, Point, Shape as _};
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

use crate::letters::{Bits, Candidate, LOOK, Row, alike, look};

/// Cost of a width that differs by the factor e.
const WIDTH: f64 = 0.15;
/// Pixels per x-height at which letters of fonts are drawn to be looked at.
const DRAWN_X: f64 = 32.0;
/// Fonts, of those given, that the page is compared with: those most like it.
const FONTS: usize = 6;
/// Fonts, those that say most first, that a letter alone is compared with to find its size, and the step, in x-heights, in
/// which heights are told apart for it.
const FONTS_ALONE: u16 = 12;
const REACH_STEP: f64 = 0.05;
/// Of these fonts only letters at least this many x-heights high.
const LEAST_ALONE: f64 = 0.5;
/// No letter is taken to be lower than this many x-heights.
const LEAST_REACH: f64 = 0.05;
/// Names kept for each candidate from the fonts.
const KEPT: usize = 8;
/// Added to the cost with a font once shapes were learned from the page, and more of it the less
/// the page is like the fonts: larger trusts the page more. The second is for a name that was
/// learned itself.
const FONT_BESIDE_PAGE: f64 = 0.01;
const FONT_OF_LEARNED: f64 = 0.05;
const FONT_UNLIKE: f64 = 0.35;
/// Added for capitals, for figures, for accents, and for rare marks and ligatures: larger names
/// fewer of them. Of a number only the first figure is rare, see [`figure`].
const RARE_CASE: f64 = 0.025;
const RARE_FIGURE: f64 = 0.025;
const RARE_ACCENT: f64 = 0.04;
const RARE_MARK: f64 = 0.03;
const RARE_SMALL_CAPITAL: f64 = 0.035;
/// All of these grow by this share for each point of cost that the page is unlike the fonts: larger
/// names fewer rare letters on Fraktur and handwriting.
const RARE_UNLIKE: f64 = 5.0;
/// The share of [`RARE_FIGURE`] for a figure that a wide gap parts from the one before: old figures
/// stand far apart, and the gap may be one inside a number.
const FIGURE_PARTED: f64 = 0.5;
/// A page this unlike the fonts has all figures as rare as the first: on Fraktur and handwriting
/// many letters look like figures, and rows of them would come of it.
const FIGURES_UNLIKE: f64 = 0.15;
/// Added for a capital or a figure after a small letter of the same word.
const CASE_IN_WORD: f64 = 0.06;
/// Cost of a piece that is no letter; a small one costs less.
const STRAY: f64 = 0.45;
const STRAY_SMALL: f64 = 0.3;
/// Cost for each letter, so that fewer and larger ones win.
const EACH: f64 = 0.02;
/// Gaps between letters and gaps between words, in x-heights: two groups lie at least this far
/// apart. Where a page has one group only, a word is this much farther than a letter.
const GROUPS_APART: f64 = 0.3;
const WORD_FARTHER: f64 = 0.55;
/// A line decides by its own gaps if it has at least so many of each group.
const OWN_GAPS: usize = 2;
/// A gap wider than this, and than so many times the usual gap of the page, is left out: a speck
/// beside a line, or a hole in it, would be a group of its own.
const WIDEST_GAP: f64 = 1.8;
const WIDEST_USUAL: f64 = 5.0;
/// Between the usual gap of letters and that of words: larger finds fewer spaces.
const SPACE_FROM: f64 = 0.53;

/// Typed text: cost of a character of unknown shape, and of its width differing by the factor e.
const UNKNOWN: f64 = 0.42;
const UNKNOWN_WIDTH: f64 = 0.25;
/// Typed text: a piece without a character, plus its width in x-heights.
const LEFT_OVER: f64 = 0.25;
/// Typed text: a character without a piece, while shapes are still being learned and after.
const NOT_FOUND_EARLY: f64 = 2.0;
const NOT_FOUND: f64 = 1.2;
/// Typed text: cost of a second and third character in one piece.
const LIGATURE: f64 = 0.22;
const LIGATURE_SHARE: f64 = 0.15;
/// Typed text: letters that touch without being a ligature, added to the cost of as many unknown letters, and their width
/// together differing by the factor e.
const TOUCHING: f64 = 0.25;
const TOUCHING_WIDTH: f64 = 0.5;
/// Such letters are not cut nearer to an end than this, in x-heights.
const LEAST_PART: f64 = 0.12;
/// Typed text: a space where the letters are close, and a wide gap where no space was typed.
const SPACE_TIGHT: f64 = 0.35;
const SPACE_NARROW: f64 = 0.1;
const GAP_IN_WORD: f64 = 0.25;
/// Typed text: added where the person named the piece otherwise.
const NAMED_OTHERWISE: f64 = 0.3;
/// Text of a model: a character may lie this far outside its letter, in x-heights, and costs so much for each x-height
/// beyond, up to a limit.
const SEEN_SLACK: f64 = 0.25;
const SEEN_BESIDE: f64 = 0.6;
const SEEN_MOST: f64 = 1.2;
/// The least share of the cost of a character without ink, for one that the model was not sure of.
const SEEN_MISSING: f64 = 0.4;
/// Most characters of a line.
pub(crate) const MOST_TYPED: usize = 500;

/// Doubt of a suggested name: the chance that it is wrong, fitted to the pages of the trace bench
/// and moved so that three wrong in ten give one half. It falls with the square root of the lead in
/// cost over the next name, and rises with the name's own cost and, for a name known from fonts
/// alone, with how little the page is like them.
const DOUBT: f64 = -1.03;
const DOUBT_LEAD: f64 = 7.75;
const DOUBT_COST: f64 = 15.4;
const DOUBT_UNLIKE: f64 = 3.15;
/// A larger lead makes no name surer.
const FULL_LEAD: f64 = 0.3;
/// Doubt of the place of a typed character: how far another learned name may be the better one,
/// in cost, for a doubt of one half; the cost from which the place is doubtful whatever the others
/// cost; and the steps in which both doubts rise.
const TYPED_BEHIND: f64 = 0.068;
const TYPED_BEHIND_STEP: f64 = 0.010;
const TYPED_COST: f64 = 0.45;
const TYPED_COST_STEP: f64 = 0.03;

/// Characters that are much narrower or wider than the rest, for text whose shapes nobody knows.
const NARROW: &str = "iljtfrI1.,:;!'’‘”“-()[]|ſιίἰἱὶ·וזיןג׳״ії";
const WIDE: &str = "mwMWωφψῶώHNGOQDCAUVXBRKΘΤ—æœÆŒшщжюыфмШЩЖЮЫФМש";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    Small,
    Capital,
    /// A capital of the height of small letters, see [`small_forms`].
    SmallCapital,
    Figure,
    Other,
}

/// Ends the name of a small capital inside this module: outside it is the capital.
const SMALL: char = '\u{0}';

/// All names of a reading, by number.
#[derive(Clone, Default)]
pub(crate) struct Names {
    list: Vec<(String, Class, f64)>,
    numbers: HashMap<String, u32>,
}

impl Names {
    pub fn number(&mut self, name: &str) -> u32 {
        if let Some(&n) = self.numbers.get(name) {
            return n;
        }
        let n = self.list.len() as u32;
        self.list.push((name.to_string(), class(name), rarity(name)));
        self.numbers.insert(name.to_string(), n);
        n
    }

    /// The number of a name as the person typed it; `None` without a character.
    pub fn given(&mut self, name: &str) -> Option<u32> {
        let name: String = plain(name.trim()).chars().take(16).collect();
        (!name.is_empty()).then(|| self.number(&name))
    }

    pub fn text(&self, n: u32) -> &str {
        self.list.get(n as usize).map_or("", |e| e.0.trim_end_matches(SMALL))
    }

    /// The name without the mark of a small capital.
    fn plain(&mut self, n: u32) -> u32 {
        match self.list.get(n as usize) {
            Some(e) if e.0.ends_with(SMALL) => {
                let text = self.text(n).to_string();
                self.number(&text)
            }
            _ => n,
        }
    }

    fn class(&self, n: u32) -> Class {
        self.list.get(n as usize).map_or(Class::Other, |e| e.1)
    }

    fn rarity(&self, n: u32) -> f64 {
        self.list.get(n as usize).map_or(0.0, |e| e.2)
    }
}

fn class(name: &str) -> Class {
    if name.ends_with(SMALL) {
        return Class::SmallCapital;
    }
    match name.chars().next() {
        Some(c) if c.is_lowercase() => Class::Small,
        Some(c) if c.is_uppercase() => Class::Capital,
        Some(c) if c.is_numeric() => Class::Figure,
        _ => Class::Other,
    }
}

fn rarity(name: &str) -> f64 {
    let first = name.chars().next().unwrap_or(' ');
    let case = if name.ends_with(SMALL) {
        RARE_SMALL_CAPITAL
    } else if first.is_uppercase() {
        RARE_CASE
    } else {
        0.0
    };
    let accent = if name.nfd().nth(1).is_some_and(is_combining_mark) { RARE_ACCENT } else { 0.0 };
    let mark = if (!first.is_alphanumeric() && !".,;:-’".contains(first)) || matches!(name, "ſ" | "æ" | "œ" | "Æ") { RARE_MARK } else { 0.0 };
    case + accent + mark
}

/// Text in one form: composed characters, and the usual apostrophe.
pub(crate) fn plain(text: &str) -> String {
    text.nfc().map(|c| if c == '\'' { '’' } else { c }).collect()
}

/// A letter of a font as it is compared.
#[derive(Clone)]
pub(crate) struct Shape {
    pub name: u32,
    pub font: u16,
    pub look: Box<[f32]>,
    pub width: f64,
    /// Its top and its foot over the baseline, in x-heights.
    pub reach: (f64, f64),
    /// Made by [`small_forms`]: says nothing about how like the font is to the page.
    pub made: bool,
}

/// The name inside this module of the small capital that `a` is the small letter of.
pub(crate) fn small_capital(name: &str) -> String {
    format!("{}{SMALL}", name.to_uppercase())
}

/// Forms that few fonts have as characters of their own, made from those they have: capitals and
/// figures of the height of small letters, which is also how a line in capitals alone is measured,
/// and old-style figures that hang below the line. In old type the old-style 1 and 0
/// are a small capital I and O.
pub(crate) fn small_forms(name: &str, paths: &[BezPath], x_height: f64) -> Vec<(String, Vec<BezPath>)> {
    let mut all = name.chars();
    let (Some(c), None) = (all.next(), all.next()) else { return Vec::new() };
    let Some(top) = paths.iter().map(|p| p.bounding_box().y1).reduce(f64::max).filter(|t| *t > 1.1 * x_height) else { return Vec::new() };
    let moved = |a: Affine| paths.iter().map(|p| a * p.clone()).collect::<Vec<_>>();
    let small = || moved(Affine::scale(x_height / top));
    if c.is_uppercase() {
        let figure = match c {
            'I' => Some("1"),
            'O' => Some("0"),
            _ => None,
        };
        return std::iter::once(format!("{c}{SMALL}")).chain(figure.map(str::to_string)).map(|name| (name, small())).collect();
    }
    if !c.is_ascii_digit() {
        return Vec::new();
    }
    let mut out = vec![(name.to_string(), small())];
    if "34579".contains(c) {
        out.push((name.to_string(), moved(Affine::translate((0.0, x_height - top)))));
    }
    out
}

/// Top and foot of an outline over the baseline, in x-heights.
pub(crate) fn reach(paths: &[BezPath], x_height: f64) -> (f64, f64) {
    let bounds = paths.iter().map(|p| p.bounding_box()).reduce(|a, b| a.union(b)).unwrap_or_default();
    (bounds.y1 / x_height, bounds.y0 / x_height)
}

/// How large a letter that belongs to no line is: as large as the same letter in the font it is for, whose capitals are
/// `capitals` x-heights high.
pub(crate) struct Alone<'a> {
    pub shapes: &'a [Shape],
    pub names: &'a Names,
    pub capitals: f64,
}

impl Alone<'_> {
    fn known(&self) -> impl Iterator<Item = &Shape> {
        self.shapes.iter().filter(|s| !s.made && self.names.class(s.name) != Class::SmallCapital)
    }

    /// Top and foot of a letter, in x-heights: as in most fonts, with what is higher than the x-height brought to the
    /// capitals of this one.
    fn reach(&self, name: u32) -> (f64, f64) {
        let (mut tops, mut feet) = (Vec::new(), Vec::new());
        for s in self.known().filter(|s| s.name == name) {
            let capitals = self.known().filter(|c| c.font == s.font && self.names.class(c.name) == Class::Capital && c.reach.0 < 2.0);
            let own = median(capitals.map(|c| c.reach.0).collect());
            let (top, foot) = s.reach;
            let to = if own > 1.1 && top > 1.1 { 1.0 + (top - 1.0) * (self.capitals - 1.0) / (own - 1.0) } else { top };
            tops.push(to);
            feet.push(foot);
        }
        if !tops.is_empty() {
            return (median(tops), median(feet));
        }
        match self.names.class(name) {
            Class::Capital | Class::Figure => (self.capitals, 0.0),
            _ => (1.0, 0.0),
        }
    }

    /// The letter the ink is most like at any size.
    fn guess(&self, bits: &Bits) -> Option<u32> {
        let step = |v: f64| (v / REACH_STEP).round() as i32;
        let mut looks: HashMap<(i32, i32), (Box<[f32]>, f64)> = HashMap::new();
        let mut best: Option<(f64, u32)> = None;
        // At the size of a dot all ink is a dot.
        let large = |s: &Shape| s.reach.0 - s.reach.1 >= LEAST_ALONE;
        for s in self.known().filter(|s| s.font < FONTS_ALONE && large(s)) {
            let key = (step(s.reach.0), step(s.reach.1));
            let (own, width) = looks.entry(key).or_insert_with(|| {
                let (px, base) = placed(bits, s.reach);
                (look(bits.pixels(), bits.x as f64 + bits.w as f64 / 2.0, base, px), bits.w as f64 / px)
            });
            let cost = 1.0 - alike(own, &s.look) + WIDTH * (width.max(0.02) / s.width.max(0.02)).ln().abs() + self.names.rarity(s.name);
            if best.is_none_or(|b| cost < b.0) {
                best = Some((cost, s.name));
            }
        }
        best.map(|b| b.1)
    }

    /// The x-height in pixels and the baseline of the ink of one letter, whose name is known or not.
    pub fn size(&self, bits: &Bits, name: Option<u32>) -> (f64, f64) {
        let reach = name.or_else(|| self.guess(bits)).map_or((1.0, 0.0), |name| self.reach(name));
        placed(bits, reach)
    }
}

/// The x-height in pixels and the baseline of ink that reaches from the first number down to the second.
fn placed(bits: &Bits, (top, foot): (f64, f64)) -> (f64, f64) {
    let x_height = bits.h as f64 / (top - foot).max(LEAST_REACH);
    (x_height, (bits.y + bits.h) as f64 + foot * x_height)
}

/// How an outline looks, and its width in x-heights; `None` if it is empty or far too large.
pub(crate) fn drawn(paths: &[BezPath], x_height: f64) -> Option<(Box<[f32]>, f64)> {
    let bounds = paths.iter().map(|p| p.bounding_box()).reduce(|a, b| a.union(b))?;
    if !(x_height.is_finite() && x_height > 0.0 && bounds.width().is_finite() && bounds.width() > 0.0 && bounds.height() > 0.0) {
        return None;
    }
    if !(bounds.width() < 8.0 * x_height && bounds.height() < 8.0 * x_height && bounds.y0.abs() < 8.0 * x_height && bounds.x0.is_finite()) {
        return None;
    }
    if paths.iter().map(|p| p.elements().len()).sum::<usize>() > 4000 {
        return None;
    }
    let px = DRAWN_X / x_height;
    let (w, h) = ((bounds.width() * px).ceil() as usize + 1, (bounds.height() * px).ceil() as usize + 1);
    let place = |p: Point| Point::new((p.x - bounds.x0) * px, (bounds.y1 - p.y) * px);
    let mut crossings: Vec<Vec<(f64, i32)>> = vec![Vec::new(); h];
    for path in paths {
        for segment in path.segments() {
            let steps = if matches!(segment, glyphcraft_geom::PathSeg::Line(_)) { 1 } else { 8 };
            for k in 0..steps {
                let (a, b) = (place(segment.eval(f64::from(k) / f64::from(steps))), place(segment.eval(f64::from(k + 1) / f64::from(steps))));
                let (top, bottom, turn) = if a.y < b.y { (a, b, 1) } else { (b, a, -1) };
                for row in (top.y - 0.5).ceil().max(0.0) as usize..((bottom.y - 0.5).ceil().max(0.0) as usize).min(h) {
                    let t = (row as f64 + 0.5 - top.y) / (bottom.y - top.y);
                    if let Some(c) = crossings.get_mut(row) {
                        c.push((top.x + t * (bottom.x - top.x), turn));
                    }
                }
            }
        }
    }
    let mut pixels = Vec::new();
    for (y, row) in crossings.iter_mut().enumerate() {
        row.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut turns = 0;
        for (a, b) in row.iter().zip(row.iter().skip(1)) {
            turns += a.1;
            if turns != 0 {
                pixels.extend(((a.0 - 0.5).ceil().max(0.0) as usize..((b.0 - 0.5).ceil().max(0.0) as usize).min(w)).map(|x| (x, y)));
            }
        }
    }
    if pixels.is_empty() {
        return None;
    }
    let width = bounds.width() * px;
    Some((look(pixels.into_iter(), width / 2.0, bounds.y1 * px, DRAWN_X), bounds.width() / x_height))
}

fn cost(c: &Candidate, look: &[f32], width: f64) -> f64 {
    1.0 - alike(&c.look, look) + WIDTH * (c.width.max(0.02) / width.max(0.02)).ln().abs()
}

/// The fonts most like the page, by some of its letters, and the usual cost of a letter with the
/// best of them.
pub(crate) fn nearest_fonts(rows: &[&Row], shapes: &[Shape]) -> (Vec<u16>, f64) {
    let fonts = shapes.iter().map(|s| s.font as usize + 1).max().unwrap_or(0);
    let clear: Vec<&Candidate> =
        rows.iter().flat_map(|r| r.candidates.iter().filter(|c| c.first == c.last && c.cost == 0.0 && (0.4..1.8).contains(&c.width))).collect();
    let mut sums = vec![(0.0f64, 0u32); fonts];
    for c in clear.iter().step_by(clear.len().div_ceil(80).max(1)) {
        let mut best = vec![f64::MAX; fonts];
        for s in shapes.iter().filter(|s| !s.made) {
            if let Some(b) = best.get_mut(s.font as usize) {
                *b = b.min(cost(c, &s.look, s.width));
            }
        }
        for (s, b) in sums.iter_mut().zip(best).filter(|(_, b)| *b < f64::MAX) {
            *s = (s.0 + b, s.1 + 1);
        }
    }
    let mut order: Vec<(f64, u16)> = sums.iter().enumerate().filter(|(_, s)| s.1 > 0).map(|(k, s)| (s.0 / f64::from(s.1), k as u16)).collect();
    order.sort_by(|a, b| a.0.total_cmp(&b.0));
    let unlike = order.first().map_or(1.0, |o| o.0);
    (order.into_iter().take(FONTS).map(|o| o.1).collect(), unlike)
}

/// For each candidate the names whose letters in the fonts are most like it, best first.
pub(crate) fn by_fonts(row: &Row, shapes: &[&Shape], names: &Names, unlike: f64) -> Vec<Vec<(u32, f64)>> {
    let rare = 1.0 + RARE_UNLIKE * unlike;
    row.candidates
        .iter()
        .map(|c| {
            let mut best: BTreeMap<u32, f64> = BTreeMap::new();
            for s in shapes {
                // Far too wide or narrow: the width alone costs more than any likeness gains.
                if !(0.25..4.0).contains(&(c.width.max(0.02) / s.width.max(0.02))) {
                    continue;
                }
                let v = cost(c, &s.look, s.width) + rare * names.rarity(s.name);
                best.entry(s.name).and_modify(|b| *b = b.min(v)).or_insert(v);
            }
            let mut list: Vec<(u32, f64)> = best.into_iter().collect();
            list.sort_by(|a, b| a.1.total_cmp(&b.1));
            list.truncate(KEPT);
            list
        })
        .collect()
}

/// A letter whose name the person gave, by typing its line.
#[derive(Clone)]
pub(crate) struct Sample {
    pub name: u32,
    pub look: Box<[f32]>,
    pub width: f64,
    /// Several characters in pieces that no cut parts.
    pub one_piece: bool,
}

/// What a name looks like on these pages.
#[derive(Clone)]
pub(crate) struct Model {
    looks: Vec<Box<[f32]>>,
    width: f64,
}

/// Other looks kept beside the average, for letters that are not all alike.
const OTHER_LOOKS: usize = 5;
/// Added to the cost with one of them: a letter in the wrong place would be one of them too.
const OTHER_LOOK: f64 = 0.03;
/// A sample less like the average than the usual one by more than this is left out of it.
const ODD: f64 = 0.02;

fn average<'a>(looks: impl Iterator<Item = &'a [f32]>) -> Box<[f32]> {
    let mut sum = vec![0.0f32; LOOK];
    for l in looks {
        sum.iter_mut().zip(l).for_each(|(s, v)| *s += v);
    }
    let length = sum.iter().map(|v| v * v).sum::<f32>().sqrt() + 1e-9;
    sum.iter_mut().for_each(|v| *v /= length);
    sum.into_boxed_slice()
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(0.0)
}

impl Model {
    pub fn of(samples: &[&Sample]) -> Option<Model> {
        let mut used: Vec<&Sample> = samples.to_vec();
        let mut middle = average(used.iter().map(|s| &*s.look));
        if used.len() >= 3 {
            let like: Vec<f64> = used.iter().map(|s| alike(&s.look, &middle)).collect();
            let least = median(like.clone()) - ODD;
            used = used.into_iter().zip(like).filter(|(_, l)| *l >= least).map(|(s, _)| s).collect();
            middle = average(used.iter().map(|s| &*s.look));
        }
        let width = median(used.iter().map(|s| s.width).collect());
        let mut looks = vec![middle];
        for _ in 0..OTHER_LOOKS {
            let near = |s: &Sample| looks.iter().map(|l| alike(l, &s.look)).fold(f64::MIN, f64::max);
            let Some(odd) = samples.iter().min_by(|a, b| near(a).total_cmp(&near(b))).filter(|s| near(s) < 0.93) else { break };
            looks.push(odd.look.clone());
        }
        (!samples.is_empty()).then_some(Model { looks, width })
    }

    fn cost(&self, c: &Candidate) -> f64 {
        let like = self.looks.iter().enumerate().map(|(i, l)| alike(l, &c.look) - if i > 0 { OTHER_LOOK } else { 0.0 }).fold(f64::MIN, f64::max);
        1.0 - like + WIDTH * (c.width.max(0.02) / self.width.max(0.02)).ln().abs()
    }

    pub fn costs(&self, row: &Row) -> Vec<f64> {
        row.candidates.iter().map(|c| self.cost(c)).collect()
    }
}

/// The usual gap between letters and the usual gap between words; `None` if the gaps are all alike.
fn gap_groups(gaps: &[f64], widest: f64, least: usize) -> Option<(f64, f64)> {
    let level = crate::raster::two_groups(gaps.iter().map(|g| (g / widest) as f32));
    // The level is counted in steps of 1/255 and belongs to the lower group with all of its step.
    let (words, letters): (Vec<f64>, Vec<f64>) = gaps.iter().partition(|g| (*g / widest) as f32 * 255.0 >= (level * 255.0).round() as f32 + 1.0);
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len().max(1) as f64;
    let (a, b) = (mean(&letters), mean(&words));
    (letters.len() >= least && words.len() >= least && b - a >= GROUPS_APART).then_some((a, b))
}

/// For each line the gap, in x-heights, from which on it has a space: by its own two groups of
/// gaps, or by those of the page where it is too short to have them.
pub(crate) fn word_gaps(rows: &[&Row]) -> Vec<f64> {
    // The first piece of a line has no gap on its left.
    let gaps = |r: &Row| r.gaps.iter().skip(1).map(|g| g.max(0.0)).collect::<Vec<_>>();
    let usual = median(rows.iter().flat_map(|r| gaps(r)).collect());
    let widest = WIDEST_GAP.max(WIDEST_USUAL * usual);
    let own = |r: &Row| gaps(r).into_iter().filter(|g| *g < widest).collect::<Vec<_>>();
    let all: Vec<f64> = rows.iter().flat_map(|r| own(r)).collect();
    let page = gap_groups(&all, widest, 1).unwrap_or((usual, usual + WORD_FARTHER));
    rows.iter()
        .map(|r| {
            let (a, b) = gap_groups(&own(r), widest, OWN_GAPS).unwrap_or(page);
            a + SPACE_FROM * (b - a)
        })
        .collect()
}

/// Whether most letters of a page are of a script that runs to the left, by the fonts.
pub(crate) fn runs_leftward<'a>(rows: impl Iterator<Item = (&'a Row, &'a [Vec<(u32, f64)>])>, names: &Names) -> bool {
    let mut votes = (0, 0);
    for (row, fonts) in rows {
        for (_, list) in row.candidates.iter().zip(fonts).filter(|(c, _)| c.first == c.last && c.cost == 0.0) {
            let Some(c) = list.first().and_then(|n| names.text(n.0).chars().next()).filter(|c| c.is_alphabetic()) else { continue };
            if is_right_to_left(c) {
                votes.0 += 1;
            } else {
                votes.1 += 1;
            }
        }
    }
    votes.0 > votes.1
}

/// One letter of a line, by its pieces.
#[derive(Clone, Debug)]
pub(crate) struct Named {
    pub candidate: usize,
    pub name: u32,
    pub doubt: f64,
    /// Whether a space was typed on its left; `None` where nothing is typed.
    pub space: Option<bool>,
    /// Which characters of the typed line it is, as [`typed`] gives them: the first, and how many.
    pub chars: Option<(usize, usize)>,
}

fn step(from: Option<Class>, to: Class) -> f64 {
    match (from, to) {
        (Some(Class::Small), Class::Capital | Class::SmallCapital | Class::Figure)
        | (Some(Class::SmallCapital), Class::Small | Class::Capital | Class::Figure)
        | (Some(Class::Figure), Class::Small | Class::Capital | Class::SmallCapital) => CASE_IN_WORD,
        _ => 0.0,
    }
}

/// What a figure costs for being one, by the letter before it. It is not part of the cost of its
/// shape: letters that look like old-style figures would win each place of a number by it.
fn figure(from: Option<Class>, new_word: bool, unlike: f64) -> f64 {
    let less = match from {
        Some(Class::Figure) if new_word => 1.0 - FIGURE_PARTED,
        Some(Class::Figure) => 1.0,
        _ => 0.0,
    };
    (1.0 + RARE_UNLIKE * unlike) * RARE_FIGURE * (1.0 - less * (1.0 - unlike / FIGURES_UNLIKE).max(0.0))
}

fn level(v: f64) -> f64 {
    1.0 / (1.0 + (-v).exp())
}

fn doubt(own: f64, next: f64, unlike: f64) -> f64 {
    level(DOUBT - DOUBT_LEAD * (next - own).clamp(0.0, FULL_LEAD).sqrt() + DOUBT_COST * own + DOUBT_UNLIKE * unlike)
}

fn typed_doubt(own: f64, next: f64) -> f64 {
    level((own - next - TYPED_BEHIND) / TYPED_BEHIND_STEP).max(level((own - TYPED_COST) / TYPED_COST_STEP))
}

/// The names each candidate could have, best first, from fonts and from what was learned.
fn choices(i: usize, fonts: &[Vec<(u32, f64)>], learned: &BTreeMap<u32, Vec<f64>>, unlike: f64) -> Vec<(u32, f64)> {
    let more = FONT_UNLIKE * unlike;
    let mut all: Vec<(u32, f64)> = learned.iter().filter_map(|(&n, costs)| costs.get(i).map(|&c| (n, c))).collect();
    for &(n, c) in fonts.get(i).map(Vec::as_slice).unwrap_or_default() {
        if let Some(own) = all.iter_mut().find(|a| a.0 == n) {
            own.1 = own.1.min(c + FONT_OF_LEARNED + more);
        } else {
            all.push((n, c + if learned.is_empty() { 0.0 } else { FONT_BESIDE_PAGE + more }));
        }
    }
    all.sort_by(|a, b| a.1.total_cmp(&b.1));
    all
}

/// Names without typed text: the cheapest way through the line.
pub(crate) fn suggest(
    row: &Row,
    names: &mut Names,
    fonts: &[Vec<(u32, f64)>],
    learned: &BTreeMap<u32, Vec<f64>>,
    word_gap: f64,
    unlike: f64,
) -> Vec<Named> {
    const CLASSES: [Class; 5] = [Class::Small, Class::Capital, Class::SmallCapital, Class::Figure, Class::Other];
    /// The way to a place whose last letter has a class.
    #[derive(Clone, Copy)]
    struct Way {
        cost: f64,
        class: Option<Class>,
        /// Candidate and name of the last letter, and the way before it.
        last: Option<(usize, u32, f64)>,
        before: Option<(usize, usize)>,
    }
    let n = row.atoms.len();
    let new_word = |at: usize| row.gaps.get(at).is_some_and(|g| *g > word_gap);
    // A name after a letter of the class `from`, at the piece `at`. What was learned here is not rare.
    let after = |names: &Names, from: Option<Class>, at: usize, name: u32| {
        let (to, new_word) = (names.class(name), new_word(at));
        let rare = if to == Class::Figure && !learned.contains_key(&name) { figure(from, new_word, unlike) } else { 0.0 };
        rare + step(if new_word { None } else { from }, to)
    };
    let all: Vec<Vec<(u32, f64)>> = (0..row.candidates.len()).map(|i| choices(i, fonts, learned, unlike)).collect();
    let mut ways: Vec<Vec<Way>> = vec![Vec::new(); n + 1];
    if let Some(w) = ways.first_mut() {
        w.push(Way { cost: 0.0, class: None, last: None, before: None });
    }
    let add = |ways: &mut Vec<Vec<Way>>, at: usize, way: Way| {
        let Some(list) = ways.get_mut(at) else { return };
        match list.iter_mut().find(|w| w.class == way.class) {
            Some(w) if w.cost <= way.cost => {}
            Some(w) => *w = way,
            None => list.push(way),
        }
    };
    let mut next = 0;
    for at in 0..n {
        let here = ways.get(at).cloned().unwrap_or_default();
        let Some(atom) = row.atoms.get(at) else { break };
        let small = (atom.bits.w.max(atom.bits.h) as f64) < 0.3 * row.x_height;
        for (k, way) in here.iter().enumerate() {
            if !atom.whole {
                let cost = way.cost + if small { STRAY_SMALL } else { STRAY };
                add(&mut ways, at + 1, Way { cost, class: way.class, last: None, before: Some((at, k)) });
            }
        }
        while let Some(c) = row.candidates.get(next).filter(|c| c.first == at) {
            let options = all.get(next).map(Vec::as_slice).unwrap_or_default();
            for (k, way) in here.iter().enumerate() {
                if let Some(name) = atom.name {
                    let way = Way { cost: way.cost, class: Some(names.class(name)), last: Some((next, name, 0.0)), before: Some((at, k)) };
                    add(&mut ways, c.last + 1, way);
                    continue;
                }
                for class in CLASSES {
                    let of_class = options.iter().find(|o| names.class(o.0) == class);
                    // A piece the person made stays a letter even where no name is known.
                    let Some(&(name, cost)) = of_class.or(options.first()).or((atom.whole && class == Class::Other).then_some(&(u32::MAX, STRAY)))
                    else {
                        continue;
                    };
                    let total = way.cost + cost + after(names, way.class, at, name) + c.cost + EACH;
                    let way = Way { cost: total, class: Some(names.class(name)), last: Some((next, name, cost)), before: Some((at, k)) };
                    add(&mut ways, c.last + 1, way);
                }
            }
            next += 1;
        }
    }
    let mut out = Vec::new();
    let end = ways.last().and_then(|w| w.iter().enumerate().min_by(|a, b| a.1.cost.total_cmp(&b.1.cost))).map(|(k, _)| (n, k));
    let mut at = end;
    while let Some(way) = at.and_then(|(i, k)| ways.get(i)?.get(k)) {
        if let Some((candidate, name, own)) = way.last {
            let pinned = row.candidates.get(candidate).and_then(|c| row.atoms.get(c.first)).is_some_and(|a| a.name.is_some());
            let from = way.before.and_then(|(i, k)| ways.get(i)?.get(k)).and_then(|w| w.class);
            let first = row.candidates.get(candidate).map_or(0, |c| c.first);
            let own_total = own + after(names, from, first, name);
            let next = all
                .get(candidate)
                .map(Vec::as_slice)
                .unwrap_or_default()
                .iter()
                .filter(|o| names.text(o.0) != names.text(name))
                .map(|o| o.1 + after(names, from, first, o.0))
                .fold(f64::MAX, f64::min);
            let doubt = if pinned {
                0.0
            } else if name == u32::MAX {
                1.0
            } else {
                doubt(own_total, next, if learned.contains_key(&name) { 0.0 } else { unlike })
            };
            out.push(Named { candidate, name, doubt, space: None, chars: None });
        }
        at = way.before;
    }
    out.reverse();
    for n in &mut out {
        n.name = names.plain(n.name);
    }
    out
}

/// One typed character with its marks, in the order from left to right.
#[derive(Clone, Debug)]
pub(crate) struct Typed {
    pub text: String,
    /// Its place in the order of reading.
    place: usize,
    /// A space on its left.
    space: bool,
    /// Where along the line a model saw it, in pixels of the work page, and how sure it was, from 0 to 1.
    seen: Option<(f64, f64)>,
}

impl Typed {
    pub fn space(&self) -> bool {
        self.space
    }
}

/// The same with what a model says of each character that is no space, in the order of the text.
pub(crate) fn typed_seen(text: &str, seen: &[(f64, f64)]) -> Vec<Typed> {
    let mut out = typed(text);
    for t in &mut out {
        t.seen = seen.get(t.place).copied();
    }
    out
}

/// Right-to-left scripts.
fn is_right_to_left(c: char) -> bool {
    matches!(u32::from(c), 0x590..=0x8ff | 0xfb1d..=0xfdff | 0xfe70..=0xfeff | 0x10800..=0x10fff | 0x1e800..=0x1efff)
}

pub(crate) fn reads_leftward(text: &str) -> bool {
    text.chars().find(|c| c.is_alphabetic()).is_some_and(is_right_to_left)
}

/// The characters from left to right: in a right-to-left line the words of other scripts and the
/// figures keep their own order.
pub(crate) fn typed(text: &str) -> Vec<Typed> {
    let mut out: Vec<Typed> = Vec::new();
    let mut space = false;
    for c in plain(text).chars() {
        if c.is_whitespace() || c.is_control() {
            space = true;
        } else if let Some(last) = out.last_mut().filter(|_| is_combining_mark(c) && !space) {
            last.text.push(c);
        } else if out.len() < MOST_TYPED {
            out.push(Typed { text: c.to_string(), place: out.len(), space, seen: None });
            space = false;
        }
    }
    let leftward = reads_leftward(text);
    let turned = |t: &Typed| t.text.chars().next().is_some_and(is_right_to_left);
    let steady = |t: &Typed| t.text.chars().next().is_some_and(char::is_alphanumeric) && !turned(t);
    if !leftward {
        // Runs of right-to-left letters inside a left-to-right line.
        return turn_runs(out, turned);
    }
    // The whole line turned, then the steady runs in it turned back.
    let line = turn(out);
    turn_runs(line, steady)
}

/// The order turned round; a space on the left of one becomes a space on its right.
fn turn(run: Vec<Typed>) -> Vec<Typed> {
    let spaces: Vec<bool> = run.iter().map(|t| t.space).collect();
    let n = run.len();
    // The gap before run[i] lies, turned, before the one that was run[i - 1].
    run.into_iter().enumerate().map(|(i, t)| Typed { space: i + 1 < n && spaces.get(i + 1).copied().unwrap_or(false), ..t }).rev().collect()
}

fn turn_runs(line: Vec<Typed>, inside: impl Fn(&Typed) -> bool) -> Vec<Typed> {
    let mut out: Vec<Typed> = Vec::with_capacity(line.len());
    let mut run: Vec<Typed> = Vec::new();
    let flush = |run: &mut Vec<Typed>, out: &mut Vec<Typed>| {
        let before = run.first().is_some_and(|t| t.space);
        let mut turned = turn(std::mem::take(run));
        if let Some(first) = turned.first_mut() {
            first.space = before;
        }
        out.extend(turned);
    };
    for t in line {
        if inside(&t) {
            run.push(t);
        } else {
            flush(&mut run, &mut out);
            out.push(t);
        }
    }
    flush(&mut run, &mut out);
    out
}

/// A rough width in x-heights.
fn rough_width(text: &str) -> f64 {
    let one = |c: char| {
        if is_combining_mark(c) {
            0.0
        } else if NARROW.contains(c) {
            0.5
        } else if WIDE.contains(c) {
            1.5
        } else {
            0.95
        }
    };
    text.chars().map(one).sum::<f64>().max(0.3)
}

/// Which characters of a line, as [`typed`] gives them, are one letter: known from before, so that it is not judged anew.
#[derive(Clone, Debug, Default)]
pub(crate) struct Runs {
    /// The first character, and how many. They have no character in common.
    runs: BTreeMap<usize, usize>,
    /// Characters that are judged anew, since somebody changed their letters.
    open: BTreeSet<usize>,
}

impl Runs {
    pub fn new(runs: &[(usize, usize)]) -> Self {
        let mut sorted = runs.to_vec();
        sorted.sort_unstable();
        let (mut out, mut end) = (Runs::default(), 0);
        for (at, count) in sorted {
            if count > 1 && at >= end && at.saturating_add(count) <= MOST_TYPED {
                out.runs.insert(at, count);
                end = at + count;
            }
        }
        out
    }

    pub fn open(&mut self, chars: impl IntoIterator<Item = usize>) {
        for i in chars {
            if let Some((at, count)) = self.around(i) {
                self.runs.remove(&at);
                self.open.extend(at..at + count);
            }
            self.open.insert(i);
        }
    }

    fn around(&self, i: usize) -> Option<(usize, usize)> {
        self.runs.range(..=i).next_back().map(|(at, count)| (*at, *count)).filter(|(at, count)| i < at + count)
    }

    /// How many characters the letter has that begins at `i` in a text of `m`: 0 inside of a letter, `None` where it is judged.
    fn length(&self, i: usize, m: usize) -> Option<usize> {
        if self.open.contains(&i) {
            return None;
        }
        Some(match self.around(i) {
            Some((at, count)) if at == i && at + count <= m => count,
            Some((at, count)) if at + count <= m => 0,
            _ => 1,
        })
    }
}

/// Which neighbours in one piece of ink count as one letter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Joins {
    /// Any two or three.
    #[default]
    Any,
    /// Ligatures.
    Ligatures,
    /// Ligatures; other letters in one piece are cut apart.
    Cut,
}

/// What typed text can be compared with.
pub(crate) struct Known<'a> {
    pub fonts: &'a [&'a Shape],
    pub learned: &'a BTreeMap<u32, Model>,
}

impl Known<'_> {
    /// The usual width of a letter in x-heights.
    fn width(&self, names: &mut Names, t: &Typed) -> f64 {
        self.learned.get(&names.number(&t.text)).map_or_else(|| rough_width(&t.text), |m| m.width)
    }

    /// The column at which a piece is cut that holds all letters of `run`, between the first and the others: where the ink is
    /// thin and both sides are most like their letters. With it, how unlike each side is to what was learned of its letter; `None`
    /// for a letter that nothing was learned of, and for several.
    pub fn parting(&self, row: &Row, atom: usize, run: &[Typed], names: &mut Names) -> Option<(usize, [Option<f64>; 2])> {
        let bits = &row.atoms.get(atom)?.bits;
        let (first, rest) = run.split_first().filter(|(_, rest)| !rest.is_empty())?;
        let wide = [self.width(names, first), rest.iter().map(|t| self.width(names, t)).sum::<f64>()];
        let models = [Some(first), rest.first().filter(|_| rest.len() == 1)].map(|t| self.learned.get(&names.number(&t?.text)));
        let own = |side: usize, bits: &Bits| {
            let c = row.seen(bits);
            let wide = wide.get(side).copied().unwrap_or(1.0);
            models
                .get(side)
                .copied()
                .flatten()
                .map_or_else(|| UNKNOWN + TOUCHING_WIDTH * (c.width.max(0.02) / wide.max(0.02)).ln().abs(), |m| m.cost(&c))
        };
        let least = (LEAST_PART * row.x_height).ceil() as usize;
        let columns = bits.columns();
        let places = columns.iter().enumerate().take(bits.w.saturating_sub(least)).skip(least.max(1));
        let cost = |(k, ink): (usize, &f64)| {
            let x = bits.x + k;
            let (left, right) = bits.parted(|at, _| at < x);
            Some((ink / row.x_height + own(0, &left?) + own(1, &right?), x))
        };
        let (_, x) = places.filter_map(cost).min_by(|a, b| a.0.total_cmp(&b.0))?;
        let (left, right) = bits.parted(|at, _| at < x);
        let unlike = |side: usize, bits: Option<Bits>| Some(models.get(side).copied().flatten()?.cost(&row.seen(&bits?)));
        Some((x, [unlike(0, left), unlike(1, right)]))
    }

    /// The cost of a name for every candidate of the row.
    fn costs(&self, row: &Row, name: u32, text: &str) -> Vec<f64> {
        if let Some(model) = self.learned.get(&name) {
            return model.costs(row);
        }
        let shapes: Vec<&&Shape> = self.fonts.iter().filter(|s| s.name == name).collect();
        let width = rough_width(text);
        row.candidates
            .iter()
            .map(|c| {
                let rough = UNKNOWN + UNKNOWN_WIDTH * (c.width.max(0.02) / width).ln().abs();
                shapes.iter().map(|s| cost(c, &s.look, s.width)).fold(rough, f64::min)
            })
            .collect()
    }
}

/// The result of laying typed text over a line.
#[derive(Clone, Debug, Default)]
pub(crate) struct Laid {
    pub letters: Vec<Named>,
    /// Typed characters without ink, in the order of reading.
    pub missing: Vec<String>,
    /// Pieces that hold several letters without being a ligature: the piece, the first of the characters and how many.
    pub touching: Vec<(usize, usize, usize)>,
}

/// Lays the typed characters over the line. `writing`: its letters are joined, and none of them is a ligature. `early`: shapes
/// are still being learned.
#[allow(clippy::too_many_arguments)]
pub(crate) fn lay(
    row: &Row,
    text: &[Typed],
    runs: Option<&Runs>,
    names: &mut Names,
    known: &Known,
    joins: Joins,
    writing: bool,
    early: bool,
) -> Laid {
    let (m, n) = (text.len(), row.atoms.len());
    let most = if writing && joins != Joins::Cut { 1 } else { 3 };
    // Names of one, two and three characters from each place on, with their lengths and costs; only one where its length is known.
    let mut costs: BTreeMap<u32, Vec<f64>> = BTreeMap::new();
    let mut named: Vec<(bool, Vec<(usize, u32)>)> = Vec::with_capacity(m);
    // Letters that can touch: how many, their names and their width together.
    let mut touching: Vec<Vec<(usize, u32, f64)>> = Vec::with_capacity(m);
    for i in 0..m {
        let (mut list, mut touch) = (Vec::new(), Vec::new());
        let set = runs.and_then(|runs| runs.length(i, m));
        for length in set.map_or(1..=most, |n| n..=n).filter(|n| *n > 0) {
            let Some(run) = text.get(i..i + length) else { break };
            let letters = |t: &Typed| t.text.chars().next().is_some_and(char::is_alphabetic);
            let judged = |k: usize| runs.is_none_or(|runs| runs.length(k, m).is_none());
            let can_join = || run.iter().all(letters) && run.iter().skip(1).all(|t| !t.space) && (i..i + length).all(judged);
            if length > 1 && set.is_none() && !can_join() {
                break;
            }
            let mut order: Vec<&Typed> = run.iter().collect();
            order.sort_by_key(|t| t.place);
            let name: String = order.iter().map(|t| t.text.as_str()).collect();
            let number = names.number(&name);
            let one = length == 1 || set.is_some() || (!writing && (joins == Joins::Any || crate::scripts::is_ligature(&name)));
            if one {
                costs.entry(number).or_insert_with(|| known.costs(row, number, &name));
                list.push((length, number));
            } else if joins == Joins::Cut {
                touch.push((length, number, run.iter().map(|t| known.width(names, t)).sum()));
            }
        }
        named.push((set.is_some(), list));
        touching.push(touch);
    }
    let beside = |i: usize, length: usize, c: &Candidate| -> f64 {
        let one = |t: &Typed| {
            let Some((x, _)) = t.seen else { return 0.0 };
            let away = (c.x0 - x).max(x - c.x1).max(0.0) / row.x_height;
            (SEEN_BESIDE * (away - SEEN_SLACK).max(0.0)).min(SEEN_MOST)
        };
        text.get(i..i + length).unwrap_or_default().iter().map(one).sum()
    };
    let edge = |i: usize| row.atoms.get(i).map_or((0.0, 0.0), |a| (a.bits.x as f64, (a.bits.x + a.bits.w) as f64));
    let starts: Vec<usize> = (0..=n).map(|j| row.candidates.partition_point(|c| c.first < j)).collect();
    let not_found = if early { NOT_FOUND_EARLY } else { NOT_FOUND };
    #[derive(Clone, Copy)]
    enum Move {
        Start,
        Skip,
        Missing,
        Letter { length: usize, candidate: usize, name: u32, own: f64 },
        Touching { length: usize, candidate: usize, name: u32 },
    }
    let width = n + 1;
    let mut best = vec![(f64::MAX, Move::Start); (m + 1) * width];
    if let Some(b) = best.first_mut() {
        b.0 = 0.0;
    }
    let improve = |best: &mut Vec<(f64, Move)>, i: usize, j: usize, cost: f64, by: Move| {
        if let Some(b) = best.get_mut(i * width + j).filter(|b| cost < b.0) {
            *b = (cost, by);
        }
    };
    for i in 0..=m {
        for j in 0..=n {
            let Some(&(here, _)) = best.get(i * width + j).filter(|b| b.0 < f64::MAX) else { continue };
            if j < n {
                let (l, r) = edge(j);
                let small = LEFT_OVER + LEFT_OVER * ((r - l) / row.x_height).min(1.2);
                improve(&mut best, i, j + 1, here + small, Move::Skip);
            }
            let (Some(t), Some((set, list))) = (text.get(i), named.get(i)) else { continue };
            let sure = t.seen.map_or(1.0, |s| s.1.max(SEEN_MISSING));
            improve(&mut best, i + 1, j, here + not_found * sure, Move::Missing);
            let gap = if i > 0 && j > 0 && j < n {
                let gap = (edge(j).0 - edge(j - 1).1) / row.x_height;
                match (t.space, gap) {
                    (true, g) if g < 0.12 => SPACE_TIGHT,
                    (true, g) if g < 0.25 => SPACE_NARROW,
                    (true, _) => 0.0,
                    (false, g) => (GAP_IN_WORD * (g - 0.45).max(0.0)).min(0.3),
                }
            } else {
                0.0
            };
            let from = starts.get(j).copied().unwrap_or(0);
            for (k, c) in row.candidates.iter().enumerate().skip(from).take_while(|(_, c)| c.first == j) {
                for &(length, name) in list {
                    // Pieces that stand apart are no ligature.
                    if length > 1 && !set && (c.first + 1..=c.last).any(|z| !row.is_cut(z)) {
                        break;
                    }
                    let own = costs.get(&name).and_then(|v| v.get(k)).copied().unwrap_or(1.0);
                    let own = match row.atoms.get(j).and_then(|a| a.name) {
                        Some(given) if given == name => 0.0,
                        Some(_) => own + NAMED_OTHERWISE,
                        None => own,
                    };
                    let extra = (length - 1) as f64;
                    let cost = here + (own + c.cost + LIGATURE * extra) * (1.0 + LIGATURE_SHARE * extra) + gap + beside(i, length, c);
                    let by = Move::Letter { length, candidate: k, name, own };
                    improve(&mut best, i + length, c.last + 1, cost, by);
                }
                if c.first == c.last && row.atoms.get(j).is_some_and(|a| !a.whole && a.name.is_none()) {
                    for &(length, name, wide) in touching.get(i).into_iter().flatten() {
                        let off = (c.width.max(0.02) / wide.max(0.02)).ln().abs();
                        let cost = here + c.cost + gap + UNKNOWN * length as f64 + TOUCHING + TOUCHING_WIDTH * off + beside(i, length, c);
                        improve(&mut best, i + length, c.last + 1, cost, Move::Touching { length, candidate: k, name });
                    }
                }
            }
        }
    }
    let mut out = Laid::default();
    let (mut i, mut j) = (m, n);
    let mut missing: Vec<usize> = Vec::new();
    let mut places: Vec<usize> = Vec::new();
    while let Some(&(_, by)) = best.get(i * width + j) {
        match by {
            Move::Start => break,
            Move::Skip => j -= 1,
            Move::Missing => {
                i -= 1;
                missing.push(i);
            }
            Move::Letter { length, candidate, name, own } => {
                let next = known.learned.iter().filter(|(n, _)| **n != name).filter_map(|(_, m)| row.candidates.get(candidate).map(|c| m.cost(c)));
                let next = next.fold(f64::MAX, f64::min);
                let doubt = typed_doubt(own, next);
                i -= length;
                out.letters.push(Named { candidate, name, doubt, space: None, chars: Some((i, length)) });
                places.push(i);
                j = row.candidates.get(candidate).map_or(0, |c| c.first);
            }
            Move::Touching { length, candidate, name } => {
                i -= length;
                out.letters.push(Named { candidate, name, doubt: 1.0, space: None, chars: Some((i, length)) });
                places.push(i);
                j = row.candidates.get(candidate).map_or(0, |c| c.first);
                out.touching.push((j, i, length));
            }
        }
    }
    out.letters.reverse();
    // A space before a character without ink stands before the next one that has some.
    let mut from = 0;
    for (letter, &at) in out.letters.iter_mut().zip(places.iter().rev()) {
        letter.space = Some(text.get(from..=at).is_some_and(|run| run.iter().any(Typed::space)));
        from = at + 1;
    }
    // A letter whose place the person marked stays, whatever the text says.
    for (k, c) in row.candidates.iter().enumerate().filter(|(_, c)| c.first == c.last) {
        let Some(atom) = row.atoms.get(c.first).filter(|a| a.marked) else { continue };
        if !out.letters.iter().any(|l| row.candidates.get(l.candidate).is_some_and(|o| (o.first..=o.last).contains(&c.first))) {
            let (name, doubt) = atom.name.map_or((u32::MAX, 1.0), |n| (n, 0.0));
            out.letters.push(Named { candidate: k, name, doubt, space: None, chars: None });
        }
    }
    out.letters.sort_by_key(|l| row.candidates.get(l.candidate).map(|c| c.first));
    let mut gone: Vec<&Typed> = missing.iter().filter_map(|&i| text.get(i)).collect();
    gone.sort_by_key(|t| t.place);
    out.missing = gone.into_iter().map(|t| t.text.clone()).collect();
    out
}

/// Cost of a line of the page, or of the text, that has no partner.
const NO_PARTNER: f64 = 0.4;
/// Cost of a line whose letters, as they were surely read, are all others than those of its text.
const OTHER_LETTERS: f64 = 1.5;
/// Width of a space in x-heights.
const SPACE_WIDTH: f64 = 0.6;
/// Running text: a line may be so many times wider or narrower than its share of the text.
const WIDTH_LIMIT: f64 = 1.7;

/// The rough width of a line of text in x-heights.
fn line_width(text: &str) -> f64 {
    text.split_whitespace().map(|w| rough_width(&plain(w)) + SPACE_WIDTH).sum::<f64>().max(0.3)
}

/// How often each letter stands in a text, without regard to their order. Letters share places,
/// which does no harm: other texts still differ in most.
type Count = [f32; 64];

fn count(text: &str) -> Count {
    let mut out = [0.0; 64];
    for c in plain(text).chars().filter(|c| !c.is_whitespace()) {
        if let Some(n) = out.get_mut(c as usize % 64) {
            *n += 1.0;
        }
    }
    out
}

/// A line of the page for [`share_out`].
pub(crate) struct Slot {
    /// In x-heights.
    pub width: f64,
    /// What was read without typed text, and which share of it is sure, from 0 to 1.
    pub text: String,
    pub sure: f64,
}

/// Pasted text to the lines of a page. A text with the page's line breaks keeps them, and lines
/// that only one of the two has are passed over; running text is broken where it fits best. What
/// fits is judged by the width and by the letters that were read.
pub(crate) fn share_out(text: &str, slots: &[Slot]) -> Vec<Option<String>> {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if lines.len() == slots.len() {
        return lines.into_iter().map(|l| Some(l.to_string())).collect();
    }
    let mean = |v: f64, n: usize| v / n.max(1) as f64;
    let own = mean(lines.iter().map(|l| line_width(l)).sum(), lines.len());
    let page = mean(slots.iter().map(|s| s.width).sum(), slots.len());
    let broken = lines.len() > 1 && own < 1.6 * page;
    let units: Vec<&str> = if broken { lines } else { text.split_whitespace().collect() };
    let sizes: Vec<f64> = units.iter().map(|u| line_width(u)).collect();
    // How wide the page's type is beside the rough widths.
    let ratio = if broken {
        median(slots.iter().map(|s| s.width).collect()).max(0.1) / median(sizes.clone()).max(0.1)
    } else {
        // By the letters: the text may be longer or shorter than the page.
        let read: f64 = slots.iter().map(|s| line_width(&s.text)).sum();
        slots.iter().map(|s| s.width).sum::<f64>() / read.max(0.1)
    };
    let read: Vec<Count> = slots.iter().map(|s| count(&s.text)).collect();
    let counts: Vec<Count> = units.iter().map(|u| count(u)).collect();
    let (rows, n) = (slots.len(), units.len());
    let wide = n + 1;
    // best[row * wide + unit]: cost, the unit where the row began, and whether it got text.
    let mut best = vec![(f64::MAX, 0usize, false); (rows + 1) * wide];
    if let Some(b) = best.first_mut() {
        b.0 = 0.0;
    }
    // A word of running text that is on no line costs its share of a line.
    let passed = |u: usize| if broken { NO_PARTNER } else { NO_PARTNER * (sizes.get(u).copied().unwrap_or(0.0) * ratio / page.max(0.1)).min(1.0) };
    for r in 0..=rows {
        for u in 0..n {
            let here = best.get(r * wide + u).map_or(f64::MAX, |b| b.0);
            if here < f64::MAX
                && let Some(b) = best.get_mut(r * wide + u + 1).filter(|b| here + passed(u) < b.0)
            {
                *b = (here + passed(u), u, false);
            }
        }
        let (Some(slot), Some(seen)) = (slots.get(r), read.get(r)) else { break };
        for u in 0..=n {
            let here = best.get(r * wide + u).map_or(f64::MAX, |b| b.0);
            if here == f64::MAX {
                continue;
            }
            if let Some(b) = best.get_mut((r + 1) * wide + u).filter(|b| here + NO_PARTNER < b.0) {
                *b = (here + NO_PARTNER, u, false);
            }
            let mut size = 0.0;
            let mut letters: Count = [0.0; 64];
            for (end, (own, add)) in sizes.iter().zip(&counts).enumerate().skip(u).take(if broken { 1 } else { n }) {
                size += own * ratio;
                letters.iter_mut().zip(add).for_each(|(a, b)| *a += b);
                let off = size.max(0.1) / slot.width.max(0.1);
                if off > WIDTH_LIMIT && !broken {
                    break;
                }
                if off < 1.0 / WIDTH_LIMIT && !broken {
                    continue;
                }
                let differ: f32 = letters.iter().zip(seen).map(|(a, b)| (a - b).abs()).sum();
                let all: f32 = letters.iter().chain(seen).sum();
                let cost = here + off.ln().abs() + OTHER_LETTERS * slot.sure * f64::from(differ / all.max(1.0));
                if let Some(b) = best.get_mut((r + 1) * wide + end + 1).filter(|b| cost < b.0) {
                    *b = (cost, u, true);
                }
            }
        }
    }
    let mut out = vec![None; rows];
    let (mut r, mut u) = (rows, n);
    while r > 0 || u > 0 {
        let Some(&(cost, from, used)) = best.get(r * wide + u) else { break };
        if cost == f64::MAX {
            break;
        }
        if used {
            r -= 1;
            if let Some(o) = out.get_mut(r) {
                *o = units.get(from..u).map(|w| w.join(" "));
            }
        } else if from == u {
            // The line of the page has no text.
            if r == 0 {
                break;
            }
            r -= 1;
        }
        u = from;
    }
    out
}
