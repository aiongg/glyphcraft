//! What is ink on a straight page: a threshold that follows the page, the size of the type, and
//! the connected parts without dust and stains.
//!
//! This and the steps after it work on the page at one size of type, [`WORK_X`] pixels, whatever
//! the resolution of the scan, so that their work and their limits don't depend on it.

use std::sync::OnceLock;

use glyphcraft_geom::Point;

use crate::page::Page;
use crate::raster::{Field, two_groups};
use crate::threads::each_band;
use crate::{Error, Kind};

/// The x-height, in pixels, that the page is brought to: larger is slower and finer.
pub const WORK_X: f64 = 32.0;
/// Most pixels of that page; a page with more and smaller type is worked on smaller.
const WORK_PIXELS: f64 = 14e6;
/// Most enlargement of a small scan.
const MOST_ZOOM: f64 = 3.0;
/// Most pixels of the picture in which the x-height is measured first.
const FIRST_PIXELS: f64 = 4e6;
/// A line of text has at least so many parts of the size of the type side by side, no farther apart than this many of
/// their heights, and at least this share of the parts of that size stands in such lines: dust seldom does.
const IN_LINE: usize = 3;
const NEXT_IN_LINE: f64 = 2.0;
const IN_LINES: f64 = 0.3;
/// Parts smaller than this share of the largest are dust where there is no line of text; in the box of a letter, or over or
/// under it, where a dot or an accent may stand, those smaller than the second. As in [`crate::tidy`].
const DUST: f64 = 0.05;
const DUST_BESIDE: f64 = 0.012;
/// A letter that stands alone is at least this share of the height of the page high.
const LEAST_ALONE: f64 = 0.025;
/// Letters lower than this many pixels of the scan can't be told apart.
const LEAST_X: usize = 6;
/// Side, in x-heights, of the square whose ink the threshold follows.
const NEAR: f64 = 1.9;
/// How much the unevenness of that square raises the threshold: larger thins the ink on stains.
const UNEVEN: f64 = 0.49;
/// The threshold stays between these shares of the page's own.
const LOWEST: f64 = 0.62;
const HIGHEST: f64 = 1.25;
/// Blur, in x-heights, before the threshold for handwriting: larger closes more gaps of the pen.
const PEN_BLUR: f64 = 0.03;
/// The smallest dot, in x-heights, when none is set: larger drops more.
const SMALLEST_DOT: f64 = 0.12;
/// Parts taller than this many x-heights are pictures, rules or the edge of the page.
pub(crate) const TALLEST: f64 = 6.5;
/// A part whose dark ink is paler than this share of the usual is a stain: larger drops more.
const PALE_PRINT: f64 = 0.55;
const PALE_HAND: f64 = 0.5;
/// Most parts of a page.
const MOST_PARTS: usize = 200_000;
/// Most parts looked at on a page without a line of text.
const MOST_ALONE: usize = 400;
/// Most parts looked at on the left of one, for the one beside it.
const MOST_BESIDE: usize = 2_000;
/// Widest part, in x-heights, that is still one letter, and the share of the ink in wider parts
/// from which handwriting counts as joined.
const ONE_LETTER: f64 = 2.6;
const JOINED_SHARE: f64 = 0.4;
/// The step and the most of the forward leans, as shift per height, tried for joined writing.
const LEANS: (f64, f64) = (0.05, 1.0);
/// Heights are counted in steps of this ratio.
const HEIGHT_STEP: f64 = 1.05;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Settings {
    /// The darkness, from 0 to 1, from which a pixel is ink; `None` finds it.
    pub threshold: Option<f64>,
    /// Width of the smallest dot that is kept, in pixels of the scan; `None` goes by the type.
    pub smallest_dot: Option<f64>,
}

/// A connected part of the ink, in pixels of the work page.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Part {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
    pub area: usize,
    /// Darkness that a fifth of its pixels exceed.
    pub dark: f32,
    pub label: u32,
}

#[derive(Clone)]
pub struct Ink {
    pub threshold: f64,
    pub smallest_dot: f64,
    /// Handwriting whose letters run into each other.
    pub joined: bool,
    /// The page has no line of text, only letters that stand alone. The size of the type is the height of most of them.
    pub alone: bool,
    /// Pixels of the work page per pixel of the page.
    pub(crate) scale: f64,
    /// In pixels of the work page.
    pub(crate) x_height: f64,
    pub(crate) w: usize,
    pub(crate) h: usize,
    /// Pixels each row is slid to the right per row from the top, so that joined writing stands
    /// upright; 0 for the rest.
    pub(crate) lean: f64,
    /// For each pixel 0, or 1 + the index of its part among all that were found.
    pub(crate) labels: Vec<u32>,
    pub(crate) parts: Vec<Part>,
    spans: OnceLock<Vec<[usize; 4]>>,
}

impl Ink {
    /// For each label less 1 the first and the last column and row of its pixels, in all ink that was found.
    pub(crate) fn spans(&self) -> &[[usize; 4]] {
        self.spans.get_or_init(|| {
            let mut out: Vec<[usize; 4]> = Vec::new();
            for (y, row) in self.labels.chunks(self.w.max(1)).enumerate() {
                for (x, label) in row.iter().enumerate().filter(|(_, l)| **l > 0) {
                    let n = *label as usize;
                    if out.len() < n {
                        out.resize(n, [usize::MAX, 0, usize::MAX, 0]);
                    }
                    if let Some(s) = out.get_mut(n - 1) {
                        *s = [s[0].min(x), s[1].max(x), s[2].min(y), s[3].max(y)];
                    }
                }
            }
            out
        })
    }

    /// The pixel of the page at a pixel of the work page.
    pub(crate) fn to_page(&self, x: f64, y: f64) -> Point {
        Point::new((x - self.slid(y)) / self.scale, y / self.scale)
    }

    pub(crate) fn from_page(&self, p: Point) -> (f64, f64) {
        let y = p.y * self.scale;
        (p.x * self.scale + self.slid(y), y)
    }

    fn slid(&self, y: f64) -> f64 {
        (self.lean * y.floor().max(0.0)).round()
    }

    /// Slides the rows so that leaning strokes stand upright.
    fn stand_up(&mut self) {
        let band = (2.0 * self.x_height).max(8.0) as usize;
        let ink: Vec<(usize, usize)> = self
            .labels
            .iter()
            .enumerate()
            .filter(|(_, l)| **l > 0)
            .map(|(i, _)| (i % self.w, i / self.w))
            .filter(|(x, y)| (x + y) % 2 == 0)
            .collect();
        let (step, most) = LEANS;
        let extra = band + 2;
        let columns = self.w + 2 * extra;
        let score = |lean: f64| {
            let mut counts = vec![0u32; columns * (self.h / band + 1)];
            for &(x, y) in &ink {
                let column = (x + extra) as f64 + lean * ((y % band) as f64 - band as f64 / 2.0);
                if let Some(c) = counts.get_mut(y / band * columns + column as usize) {
                    *c += 1;
                }
            }
            counts.iter().map(|&c| f64::from(c) * f64::from(c)).sum::<f64>()
        };
        let mut best = (0.0, score(0.0));
        for k in 1..=(most / step) as usize {
            let lean = k as f64 * step;
            let s = score(lean);
            if s > best.1 {
                best = (lean, s);
            }
        }
        if best.0 == 0.0 {
            return;
        }
        self.lean = best.0;
        let wide = self.w + self.slid(self.h as f64) as usize + 1;
        let mut labels = vec![0u32; wide * self.h];
        for (y, (row, target)) in self.labels.chunks(self.w).zip(labels.chunks_mut(wide)).enumerate() {
            let at = self.slid(y as f64) as usize;
            for (l, t) in row.iter().zip(target.iter_mut().skip(at)) {
                *t = *l;
            }
        }
        let mut boxes: std::collections::HashMap<u32, (usize, usize)> = std::collections::HashMap::new();
        for (i, &l) in labels.iter().enumerate().filter(|(_, l)| **l > 0) {
            let x = i % wide;
            let b = boxes.entry(l).or_insert((x, x));
            *b = (b.0.min(x), b.1.max(x));
        }
        for p in &mut self.parts {
            if let Some(&(x0, x1)) = boxes.get(&p.label) {
                (p.x, p.w) = (x0, x1 - x0 + 1);
            }
        }
        (self.labels, self.w) = (labels, wide);
    }

    /// The darkness of full ink: that of most of the ink of the letters.
    pub fn level(&self) -> f64 {
        let mut all: Vec<(f32, usize)> = self.parts.iter().map(|part| (part.dark, part.area)).collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        let half = all.iter().map(|(_, area)| area).sum::<usize>() / 2;
        let mut below = 0;
        let middle = all.iter().find(|(_, area)| {
            below += area;
            below > half
        });
        middle.map_or(1.0, |(dark, _)| f64::from(*dark))
    }

    /// The x-height in pixels of the page.
    pub fn x_height(&self) -> f64 {
        self.x_height / self.scale
    }
}

fn found(mask: &[bool], dark: &Field) -> Result<(Vec<u32>, Vec<Part>), Error> {
    let w = dark.w.max(1);
    let mut labels = vec![0u32; mask.len()];
    let mut parts: Vec<Part> = Vec::new();
    let mut stack = Vec::new();
    for start in 0..mask.len() {
        if mask.get(start) != Some(&true) || labels.get(start) != Some(&0) {
            continue;
        }
        let label = parts.len() as u32 + 1;
        if parts.len() >= MOST_PARTS {
            return Err(Error::TooDetailed);
        }
        let (mut x0, mut x1, mut y0, mut y1) = (usize::MAX, 0, usize::MAX, 0);
        let mut counts = [0usize; 64];
        let mut area = 0;
        if let Some(l) = labels.get_mut(start) {
            *l = label;
        }
        stack.push(start);
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            (x0, x1, y0, y1) = (x0.min(x), x1.max(x), y0.min(y), y1.max(y));
            area += 1;
            if let Some(c) = counts.get_mut((dark.v.get(i).copied().unwrap_or(0.0) * 63.0) as usize) {
                *c += 1;
            }
            for ny in y.saturating_sub(1)..=y + 1 {
                for nx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    let n = ny * w + nx;
                    if mask.get(n) == Some(&true)
                        && let Some(l) = labels.get_mut(n)
                        && *l == 0
                    {
                        *l = label;
                        stack.push(n);
                    }
                }
            }
        }
        let mut above = 0;
        let level = counts.iter().enumerate().rev().find(|(_, c)| {
            above += **c;
            above * 5 >= area
        });
        parts.push(Part { x: x0, y: y0, w: x1 - x0 + 1, h: y1 - y0 + 1, area, dark: level.map_or(0.0, |(k, _)| k as f32 / 63.0), label });
    }
    Ok((labels, parts))
}

/// The usual height of the wide parts: the x-height in most text, the height of the letters in
/// text without small ones. `least` and `most` are heights in pixels.
pub(crate) fn usual_height<'a>(parts: impl Iterator<Item = &'a Part> + Clone, least: f64, most: f64) -> Option<f64> {
    let counted = parts.filter(|p| p.h as f64 >= least && p.h as f64 <= most && p.w * 5 >= p.h && p.w < p.h * 12);
    let bin = |h: usize| ((h as f64).ln() / HEIGHT_STEP.ln()) as usize;
    let mut counts = vec![0.0f64; 256];
    for p in counted.clone() {
        if let Some(c) = counts.get_mut(bin(p.h)) {
            *c += p.w.min(3 * p.h) as f64 / p.h as f64;
        }
    }
    let at = |i: usize| counts.get(i).copied().unwrap_or(0.0);
    let smooth = |i: usize| 0.25 * at(i.wrapping_sub(2)) + 0.7 * at(i.wrapping_sub(1)) + at(i) + 0.7 * at(i + 1) + 0.25 * at(i + 2);
    let best = (0..counts.len()).max_by(|&a, &b| smooth(a).total_cmp(&smooth(b)))?;
    let (low, high) = (HEIGHT_STEP.powi(best as i32 - 2), HEIGHT_STEP.powi(best as i32 + 3));
    let mut heights: Vec<usize> = counted.map(|p| p.h).filter(|&h| h as f64 >= low && h as f64 <= high).collect();
    heights.sort_unstable();
    heights.get(heights.len() / 2).map(|&h| h as f64)
}

/// Whether the parts as high as most stand in lines of text.
fn in_lines(parts: &[Part], usual: f64) -> bool {
    let mut own: Vec<&Part> = parts.iter().filter(|p| (0.7 * usual..2.0 * usual).contains(&(p.h as f64))).collect();
    own.sort_by_key(|p| p.x);
    // For each part how many stand in a row with it from the left, and which is the one before it.
    let mut rows: Vec<(usize, Option<usize>)> = Vec::with_capacity(own.len());
    let widest = own.iter().map(|p| p.w).max().unwrap_or(0) as f64;
    for (i, p) in own.iter().enumerate() {
        let beside = |b: &Part| {
            let over = (p.y + p.h).min(b.y + b.h) as f64 - p.y.max(b.y) as f64;
            let gap = p.x as f64 - (b.x + b.w) as f64;
            over > 0.5 * p.h.min(b.h) as f64 && gap < NEXT_IN_LINE * usual && b.x + b.w / 2 < p.x + p.w / 2
        };
        let near = |b: &&Part| (p.x - b.x) as f64 <= widest + NEXT_IN_LINE * usual;
        let before = own.iter().enumerate().take(i).rev().take(MOST_BESIDE).take_while(|(_, b)| near(b)).find(|(_, b)| beside(b)).map(|(k, _)| k);
        rows.push((before.and_then(|k| rows.get(k)).map_or(1, |r| r.0 + 1), before));
    }
    let mut stands = vec![false; own.len()];
    for i in (0..own.len()).rev() {
        let Some(&(count, before)) = rows.get(i) else { continue };
        let own = stands.get(i) == Some(&true) || count >= IN_LINE;
        if let Some(s) = stands.get_mut(i) {
            *s = own;
        }
        if let Some(b) = before.filter(|_| own).and_then(|k| stands.get_mut(k)) {
            *b = true;
        }
    }
    let count = stands.iter().filter(|s| **s).count();
    count > 0 && count as f64 >= IN_LINES * own.len() as f64
}

/// The largest part that can be a letter: what runs over the edge of the picture is the shadow of a book, unless there is
/// nothing else.
fn largest<'a>(parts: &'a [Part], (w, h): (usize, usize)) -> Option<&'a Part> {
    let inside = |p: &&Part| p.x > 0 && p.y > 0 && p.x + p.w < w && p.y + p.h < h;
    let high = |p: &&Part| p.h.max(p.w) as f64 >= LEAST_ALONE * h as f64 && p.h >= LEAST_X;
    let of = |all: &mut dyn Iterator<Item = &'a Part>| all.max_by_key(|p| p.area);
    of(&mut parts.iter().filter(high).filter(inside)).or_else(|| of(&mut parts.iter().filter(high)))
}

/// The size of the type, and whether the page has only letters that stand alone. Where the parts of the usual size stand in
/// no line, they may be dust, which can be in the majority: what is tiny beside the largest part doesn't count then.
fn size_of_type(parts: &[Part], (w, h): (usize, usize)) -> Option<(f64, bool)> {
    let usual = usual_height(parts.iter(), LEAST_X as f64, h as f64 / 3.0);
    if let Some(usual) = usual.filter(|usual| in_lines(parts, *usual)) {
        return Some((usual, false));
    }
    let largest = largest(parts, (w, h))?;
    let large: Vec<Part> = parts.iter().filter(|p| p.area as f64 >= DUST * largest.area as f64).copied().collect();
    let size = usual_height(large.iter(), LEAST_X as f64, h as f64).unwrap_or(largest.h as f64);
    // Wider than a letter is: a word whose letters are joined, which is read as a line.
    let words = large.iter().any(|p| p.w as f64 > ONE_LETTER * size && p.h as f64 > 0.5 * size);
    Some((size, !words && !in_lines(&large, size)))
}

/// The letters of a page without a line of text, each with its dots and accents, from the largest on.
pub(crate) fn alone(ink: &Ink) -> Vec<Vec<Part>> {
    let mut parts = ink.parts.clone();
    parts.sort_by_key(|p| std::cmp::Reverse(p.area));
    let most = largest(&parts, (ink.w, ink.h)).map_or(0.0, |p| p.area as f64);
    let mut out: Vec<Vec<Part>> = Vec::new();
    for p in parts.into_iter().take(MOST_ALONE) {
        let of_letter = |all: &&mut Vec<Part>| {
            let Some(b) = all.first() else { return false };
            let over = (p.x + p.w).min(b.x + b.w) as f64 - p.x.max(b.x) as f64;
            let apart = p.y.max(b.y) as f64 - (p.y + p.h).min(b.y + b.h) as f64;
            // Two parts of about one size over each other are rather two letters.
            let near = if p.area as f64 > 0.35 * b.area as f64 { 0.15 } else { 0.45 };
            over >= 0.5 * p.w.min(b.w) as f64 && apart <= near * b.h.max(b.w) as f64
        };
        match out.iter_mut().find(of_letter) {
            Some(letter) if p.area as f64 >= DUST_BESIDE * most => letter.push(p),
            None if p.area as f64 >= DUST * most => out.push(vec![p]),
            _ => {}
        }
    }
    out
}

/// The mean and the spread around each pixel in a square of `side` pixels.
fn around(field: &Field, side: usize) -> (Field, Field) {
    let radius = (side / 2) as isize;
    let mean = |from: &Field| {
        let pass = |from: &Field| {
            let (mut out, w) = (Field::new(from.w, from.h, 0.0), from.w.max(1));
            each_band(&mut out.v, w, 4, |y, target| {
                let Some(row) = from.v.chunks(w).nth(y) else { return };
                let at = |x: isize| f64::from(row.get(x.clamp(0, row.len() as isize - 1) as usize).copied().unwrap_or(0.0));
                let mut sum: f64 = (-radius..=radius).map(at).sum();
                for (x, t) in target.iter_mut().enumerate() {
                    *t = (sum / (2 * radius + 1) as f64) as f32;
                    sum += at(x as isize + radius + 1) - at(x as isize - radius);
                }
            });
            out
        };
        pass(&pass(from).turned()).turned()
    };
    let average = mean(field);
    let mut squares = mean(&Field { w: field.w, h: field.h, v: field.v.iter().map(|v| v * v).collect() });
    for (s, m) in squares.v.iter_mut().zip(&average.v) {
        *s = (*s - m * m).max(0.0).sqrt();
    }
    (average, squares)
}

pub fn ink(page: &Page, kind: Kind, settings: &Settings, cancel: &dyn Fn() -> bool) -> Result<Ink, Error> {
    if settings.threshold.is_some_and(|t| !(0.01..=0.99).contains(&t)) {
        return Err(Error::BadSetting("the threshold must be from 1 to 99 %"));
    }
    if settings.smallest_dot.is_some_and(|d| !(0.0..=1000.0).contains(&d)) {
        return Err(Error::BadSetting("the smallest dot must be from 0 to 1000 pixels"));
    }
    let full = Field::of(&page.ink);
    let pixels = (full.w * full.h) as f64;
    let first_scale = (FIRST_PIXELS / pixels).sqrt().min(1.0);
    let first = full.scaled(first_scale);
    let level = settings.threshold.unwrap_or_else(|| two_groups(first.v.iter().copied()));
    let mask: Vec<bool> = first.v.iter().map(|&v| f64::from(v) > level.max(0.05)).collect();
    let (_, parts) = found(&mask, &first)?;
    if cancel() {
        return Err(Error::Cancelled);
    }
    let (usual, alone) = size_of_type(&parts, (first.w, first.h)).ok_or(Error::NoText)?;
    let scale = (WORK_X * first_scale / usual).min(MOST_ZOOM).min((WORK_PIXELS / pixels).sqrt());
    let mut work = full.scaled(scale);
    drop(full);
    let x_height = usual / first_scale * scale;
    if kind == Kind::Handwriting {
        work = work.blurred(PEN_BLUR * x_height);
    }
    let threshold = settings.threshold.unwrap_or_else(|| two_groups(work.v.iter().copied())).max(0.02);
    let (mean, spread) = around(&work, (NEAR * x_height) as usize | 1);
    if cancel() {
        return Err(Error::Cancelled);
    }
    let mask: Vec<bool> = work
        .v
        .iter()
        .zip(mean.v.iter().zip(&spread.v))
        .map(|(&v, (&m, &s))| f64::from(v) > (f64::from(m) + UNEVEN * f64::from(s)).clamp(LOWEST * threshold, HIGHEST * threshold))
        .collect();
    drop((mean, spread));
    let (labels, mut parts) = found(&mask, &work)?;
    let x_height = usual_height(parts.iter(), 0.6 * x_height, 1.6 * x_height).unwrap_or(x_height);
    let smallest_dot = settings.smallest_dot.unwrap_or_else(|| {
        let most = largest(&parts, (work.w, work.h)).filter(|_| alone).map(|p| p.area as f64);
        let dot = most.map_or(SMALLEST_DOT * x_height, |most| (DUST_BESIDE * most / std::f64::consts::FRAC_PI_4).sqrt());
        (dot / scale * 10.0).round() / 10.0
    });
    let least = (smallest_dot * scale).powi(2) * std::f64::consts::FRAC_PI_4;
    parts.retain(|p| p.area as f64 >= least && (p.h as f64) < TALLEST * x_height);
    let mut darks: Vec<f32> = parts.iter().filter(|p| (0.7 * x_height..2.0 * x_height).contains(&(p.h as f64))).map(|p| p.dark).collect();
    darks.sort_by(f32::total_cmp);
    let usual_dark = darks.get(darks.len() / 2).copied().unwrap_or(0.0);
    let pale = if kind == Kind::Handwriting { PALE_HAND } else { PALE_PRINT };
    parts.retain(|p| f64::from(p.dark) >= pale * f64::from(usual_dark));
    let area = |wide: bool| -> usize {
        parts.iter().filter(|p| p.h as f64 > 0.6 * x_height && (p.w as f64 > ONE_LETTER * x_height) == wide).map(|p| p.area).sum()
    };
    let (single, wide) = (area(false), area(true));
    let joined = !alone && kind == Kind::Handwriting && wide as f64 > JOINED_SHARE * (single + wide) as f64;
    // A long rule or the shadow of a fold is no letter; a joined word can be as long.
    parts.retain(|p| joined || (p.w as f64) < 9.0 * x_height);
    parts.retain(|p| !(p.h as f64 <= 0.08 * x_height && p.w as f64 > 1.5 * x_height));
    if parts.is_empty() {
        return Err(Error::NoText);
    }
    let mut ink =
        Ink { threshold, smallest_dot, joined, alone, scale, x_height, w: work.w, h: work.h, lean: 0.0, labels, parts, spans: OnceLock::new() };
    if joined {
        ink.stand_up();
    }
    Ok(ink)
}
