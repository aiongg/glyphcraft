//! What is ink on a straight page: a threshold that follows the page, the size of the type, and
//! the connected parts without dust and stains.
//!
//! This and the steps after it work on the page at one size of type, [`WORK_X`] pixels, whatever
//! the resolution of the scan, so that their work and their limits don't depend on it.

use glyphcraft_geom::Point;

use crate::page::Page;
use crate::raster::{Field, two_groups};
use crate::{Error, Kind};

/// The x-height, in pixels, that the page is brought to: larger is slower and finer.
pub const WORK_X: f64 = 32.0;
/// Most pixels of that page; a page with more and smaller type is worked on smaller.
const WORK_PIXELS: f64 = 14e6;
/// Most enlargement of a small scan.
const MOST_ZOOM: f64 = 3.0;
/// Most pixels of the picture in which the x-height is measured first.
const FIRST_PIXELS: f64 = 4e6;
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
const TALLEST: f64 = 6.5;
/// A part whose dark ink is paler than this share of the usual is a stain: larger drops more.
const PALE_PRINT: f64 = 0.55;
const PALE_HAND: f64 = 0.5;
/// Most parts of a page.
const MOST_PARTS: usize = 200_000;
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
}

impl Ink {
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

/// The mean and the spread around each pixel in a square of `side` pixels.
fn around(field: &Field, side: usize) -> (Field, Field) {
    let radius = (side / 2) as isize;
    let mean = |from: &Field| {
        let pass = |from: &Field| {
            let mut out = Field::new(from.w, from.h, 0.0);
            for (row, target) in from.v.chunks(from.w.max(1)).zip(out.v.chunks_mut(from.w.max(1))) {
                let at = |x: isize| f64::from(row.get(x.clamp(0, row.len() as isize - 1) as usize).copied().unwrap_or(0.0));
                let mut sum: f64 = (-radius..=radius).map(at).sum();
                for (x, t) in target.iter_mut().enumerate() {
                    *t = (sum / (2 * radius + 1) as f64) as f32;
                    sum += at(x as isize + radius + 1) - at(x as isize - radius);
                }
            }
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
    let usual = usual_height(parts.iter(), LEAST_X as f64, first.h as f64 / 3.0).ok_or(Error::NoText)?;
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
    let smallest_dot = settings.smallest_dot.unwrap_or_else(|| ((SMALLEST_DOT * x_height / scale) * 10.0).round() / 10.0);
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
    let joined = kind == Kind::Handwriting && wide as f64 > JOINED_SHARE * (single + wide) as f64;
    // A long rule or the shadow of a fold is no letter; a joined word can be as long.
    parts.retain(|p| joined || (p.w as f64) < 9.0 * x_height);
    parts.retain(|p| !(p.h as f64 <= 0.08 * x_height && p.w as f64 > 1.5 * x_height));
    if parts.is_empty() {
        return Err(Error::NoText);
    }
    let mut ink = Ink { threshold, smallest_dot, joined, scale, x_height, w: work.w, h: work.h, lean: 0.0, labels, parts };
    if joined {
        ink.stand_up();
    }
    Ok(ink)
}
