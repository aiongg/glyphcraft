//! The lines of text on a page: where the rows of ink stand out, which parts belong to each, and
//! the baseline under them.

use crate::columns::{Block, blocks};
use crate::ink::{Ink, Part, usual_height};

/// Blur of the row counts in x-heights: larger melts close lines together.
const ROW_BLUR: f64 = 0.33;
/// Least distance of two lines in x-heights.
const LEAST_LEADING: f64 = 1.25;
/// The same for a faint line beside strong ones, as a share of their usual distance.
const FAINT_LEADING: f64 = 0.62;
/// A row with at least this share of the ink of a full line is a strong one.
const STRONG: f64 = 0.35;
/// Ink of a line in x-heights: less is dust.
const LEAST_INK: f64 = 0.2;
/// Half the height, in x-heights, of the band around the middle of the small letters.
const BAND: f64 = 0.55;
/// From this many letters on a baseline may bend.
const BEND_FROM: usize = 20;
/// Most lines of a page.
pub(crate) const MOST_LINES: usize = 500;

/// A polynomial in x, in pixels of the work page.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Baseline {
    middle: f64,
    c: [f64; 3],
}

impl Baseline {
    pub fn level(y: f64) -> Self {
        Baseline { middle: 0.0, c: [y, 0.0, 0.0] }
    }

    pub fn at(&self, x: f64) -> f64 {
        let [a, b, c] = self.c;
        let x = (x - self.middle) / 1000.0;
        a + x * (b + x * c)
    }

    /// Least squares of degree 0 to 2.
    fn fit(points: &[(f64, f64)], degree: usize) -> Option<Self> {
        let n = points.len() as f64;
        if points.is_empty() {
            return None;
        }
        let middle = points.iter().map(|p| p.0).sum::<f64>() / n;
        let x = |p: &(f64, f64)| (p.0 - middle) / 1000.0;
        let s = |k: i32| points.iter().map(|p| x(p).powi(k)).sum::<f64>();
        let t = |k: i32| points.iter().map(|p| p.1 * x(p).powi(k)).sum::<f64>();
        let (s1, s2, s3, s4) = (s(1), s(2), s(3), s(4));
        let (t0, t1, t2) = (t(0), t(1), t(2));
        let det3 = |m: [[f64; 3]; 3]| {
            let [[a, b, c], [d, e, f], [g, h, i]] = m;
            a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g)
        };
        if degree >= 2 {
            let d = det3([[n, s1, s2], [s1, s2, s3], [s2, s3, s4]]);
            if d.abs() > 1e-9 {
                let c = [
                    det3([[t0, s1, s2], [t1, s2, s3], [t2, s3, s4]]) / d,
                    det3([[n, t0, s2], [s1, t1, s3], [s2, t2, s4]]) / d,
                    det3([[n, s1, t0], [s1, s2, t1], [s2, s3, t2]]) / d,
                ];
                return Some(Baseline { middle, c });
            }
        }
        // `middle` is the mean, so the slope and the height don't depend on each other.
        let slope = if degree >= 1 && s2 > 1e-9 { t1 / s2 } else { 0.0 };
        Some(Baseline { middle, c: [t0 / n, slope, 0.0] })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Line {
    pub base: Baseline,
    /// The x-height of this line's type in pixels of the work page.
    pub x_height: f64,
    /// Parts of the ink; of a part that touched two lines, the rows of it that belong here.
    pub pieces: Vec<Part>,
    /// The place of its block of text in the order of reading, see [`Block::order`].
    pub block: [usize; 2],
}

/// Peaks of the row counts, from the top.
fn peaks(ink: &Ink, parts: &[Part]) -> Vec<f64> {
    let xh = ink.x_height;
    let kept = kept(parts, |p| p.h as f64 <= 3.4 * xh && (p.h as f64 > 0.3 * xh));
    let mut rows = vec![0.0f64; ink.h];
    for (row, count) in ink.labels.chunks(ink.w.max(1)).zip(&mut rows) {
        *count = row.iter().filter(|l| kept.get(**l as usize) == Some(&true)).count() as f64;
    }
    let sigma = ROW_BLUR * xh;
    let reach = (3.0 * sigma) as isize;
    let kernel: Vec<f64> = (-reach..=reach).map(|i| (-((i * i) as f64) / (2.0 * sigma * sigma)).exp()).collect();
    let whole: f64 = kernel.iter().sum();
    let smooth: Vec<f64> = (0..rows.len() as isize)
        .map(|y| {
            kernel.iter().zip(-reach..).map(|(k, d)| k * usize::try_from(y + d).ok().and_then(|i| rows.get(i)).unwrap_or(&0.0)).sum::<f64>() / whole
        })
        .collect();
    let at = |i: usize| smooth.get(i).copied().unwrap_or(0.0);
    let mut tops: Vec<usize> = (0..smooth.len()).filter(|&i| at(i) > LEAST_INK * xh && at(i) >= at(i + 1) && (i == 0 || at(i) > at(i - 1))).collect();
    tops.sort_by(|&a, &b| at(b).total_cmp(&at(a)));
    // A full line: what the upper third of the peaks reaches.
    let full = tops.iter().take(3).map(|&i| at(i)).fold(f64::MAX, f64::min).min(tops.first().map_or(0.0, |&i| at(i)));
    let mut taken: Vec<usize> = Vec::new();
    let near = |taken: &[usize], i: usize, distance: f64| taken.iter().any(|&t| (t.abs_diff(i) as f64) < distance);
    for &i in tops.iter().filter(|&&i| at(i) >= STRONG * full) {
        if !near(&taken, i, LEAST_LEADING * xh) {
            taken.push(i);
        }
    }
    let mut order = taken.clone();
    order.sort_unstable();
    let mut gaps: Vec<usize> = order.iter().zip(order.iter().skip(1)).map(|(a, b)| b - a).collect();
    gaps.sort_unstable();
    let usual = gaps.get(gaps.len() / 2).map_or(0.0, |&g| g as f64);
    for &i in tops.iter().filter(|&&i| at(i) < STRONG * full) {
        if !near(&taken, i, (FAINT_LEADING * usual).max(LEAST_LEADING * xh)) {
            taken.push(i);
        }
    }
    taken.sort_unstable();
    taken.into_iter().map(|i| i as f64).take(MOST_LINES).collect()
}

/// For each label whether its part is wanted.
fn kept(parts: &[Part], wanted: impl Fn(&Part) -> bool) -> Vec<bool> {
    let most = parts.iter().map(|p| p.label).max().unwrap_or(0) as usize;
    let mut kept = vec![false; most + 1];
    for p in parts.iter().filter(|p| wanted(p)) {
        if let Some(k) = kept.get_mut(p.label as usize) {
            *k = true;
        }
    }
    kept
}

/// Inked pixels of a part in row `y`.
fn ink_in_row(ink: &Ink, p: &Part, y: usize) -> usize {
    let start = y * ink.w + p.x;
    ink.labels.get(start..start + p.w).map_or(0, |row| row.iter().filter(|&&l| l == p.label).count())
}

/// The rows `y0..y1` of a part as a part of its own.
fn cut_out(ink: &Ink, p: &Part, y0: usize, y1: usize) -> Option<Part> {
    let (mut x0, mut x1, mut top, mut bottom, mut area) = (usize::MAX, 0, usize::MAX, 0, 0);
    for y in y0..y1 {
        let start = y * ink.w + p.x;
        for (x, _) in ink.labels.get(start..start + p.w)?.iter().enumerate().filter(|(_, l)| **l == p.label) {
            (x0, x1, top, bottom, area) = (x0.min(x), x1.max(x), top.min(y), bottom.max(y), area + 1);
        }
    }
    (area > 0).then(|| Part { x: p.x + x0, y: top, w: x1 - x0 + 1, h: bottom - top + 1, area, ..*p })
}

/// Every part to the line whose band of small letters it covers most, or that is nearest.
fn assign(ink: &Ink, parts: &[Part], middles: &[(Baseline, f64)]) -> Vec<Vec<Part>> {
    let mut out: Vec<Vec<Part>> = vec![Vec::new(); middles.len()];
    for p in parts {
        let (x, top, bottom) = (p.x as f64 + p.w as f64 / 2.0, p.y as f64, (p.y + p.h) as f64);
        let middle = |k: usize| middles.get(k).map_or(0.0, |(b, xh)| b.at(x) - 0.5 * xh);
        let size = |k: usize| middles.get(k).map_or(1.0, |m| m.1);
        let cover = |k: usize| (bottom.min(middle(k) + BAND * size(k)) - top.max(middle(k) - BAND * size(k))) / size(k);
        let full: Vec<usize> = (0..middles.len()).filter(|&k| cover(k) > 0.75).collect();
        let mut give = |k: usize, part: Part| {
            if let Some(line) = out.get_mut(k) {
                line.push(part);
            }
        };
        match full.as_slice() {
            [] => {
                let centre = (top + bottom) / 2.0;
                let away = |k: usize| {
                    let d = centre - middle(k);
                    // Marks stand above their letters more often than below.
                    if d > 0.0 { d } else { -0.8 * d }
                };
                let touching = (0..middles.len()).filter(|&k| cover(k) > 0.0).max_by(|&a, &b| cover(a).total_cmp(&cover(b)));
                let near = touching.or_else(|| (0..middles.len()).min_by(|&a, &b| away(a).total_cmp(&away(b))));
                if let Some(k) = near.filter(|&k| (centre - middle(k)).abs() < 2.2 * size(k)) {
                    give(k, *p);
                }
            }
            [k] => give(*k, *p),
            [first, ..] => {
                // Letters of two lines that touch have a thin place between the lines; a large
                // initial has none.
                let mut from = p.y;
                let mut left = *first;
                for (&a, &b) in full.iter().zip(full.iter().skip(1)) {
                    let (y0, y1) = (middle(a) + 0.5 * size(a), middle(b) - 0.55 * size(b));
                    let thin = (y0.max(0.0) as usize..=y1.max(y0).max(0.0) as usize)
                        .filter(|y| (p.y..p.y + p.h).contains(y))
                        .map(|y| (ink_in_row(ink, p, y), y))
                        .min_by_key(|&(n, y)| (n, ((y0 + y1) / 2.0 - y as f64).abs() as usize));
                    let Some((n, y)) = thin else { continue };
                    if (n as f64) < 0.34 * size(a) {
                        if let Some(part) = cut_out(ink, p, from, y) {
                            give(left, part);
                        }
                        (from, left) = (y, b);
                    }
                }
                if from == p.y {
                    give(*first, *p);
                } else if let Some(part) = cut_out(ink, p, from, p.y + p.h) {
                    give(left, part);
                }
            }
        }
    }
    out
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied()
}

/// The baseline under the pieces of the line around `row`, and the x-height of its type.
fn baseline(ink: &Ink, pieces: &[Part], before: &Baseline, page_x: f64) -> (Baseline, f64) {
    let parts = || pieces.iter();
    let mut xh = page_x;
    // Another size of type than the page's: headings, notes, the far end of a photo.
    if let Some(own) = usual_height(parts(), 0.4 * page_x, 3.0 * page_x)
        && !(0.94..1.06).contains(&(own / page_x))
        && parts().filter(|p| (p.h as f64 / own - 1.0).abs() < 0.08).count() >= if (0.8..1.25).contains(&(own / page_x)) { 12 } else { 5 }
    {
        xh = own;
    }
    let foot = |p: &Part| (p.x as f64 + p.w as f64 / 2.0, (p.y + p.h) as f64);
    let near = |p: &Part| (foot(p).1 - p.h as f64 / 2.0 - before.at(foot(p).0) + 0.5 * page_x).abs() < 0.6 * xh.max(page_x);
    let small: Vec<(f64, f64)> = parts().filter(|p| (0.7 * xh..1.35 * xh).contains(&(p.h as f64)) && near(p)).map(foot).collect();
    let mut points = if small.len() >= 3 { small } else { parts().filter(|p| p.h as f64 > 0.7 * xh).map(foot).collect() };
    if ink.joined {
        // Joined words have few feet of their own: every column's lowest ink within the band.
        points = columns(ink, pieces, before, xh);
    }
    if points.is_empty() {
        return (*before, xh);
    }
    let span = points.iter().map(|p| p.0).fold(f64::MIN, f64::max) - points.iter().map(|p| p.0).fold(f64::MAX, f64::min);
    let degree = if points.len() > BEND_FROM && span > 25.0 * xh {
        2
    } else if points.len() > 6 && span > 6.0 * xh {
        1
    } else {
        0
    };
    let mut used = points.clone();
    let mut fit = Baseline::fit(&used, degree).unwrap_or(*before);
    for _ in 0..5 {
        let off = |p: &(f64, f64)| p.1 - fit.at(p.0);
        let Some(middle) = median(used.iter().map(off).collect()) else { break };
        let spread = median(used.iter().map(|p| (off(p) - middle).abs()).collect()).unwrap_or(0.0);
        let next: Vec<(f64, f64)> = points.iter().filter(|p| (off(p) - middle).abs() < (0.12 * xh).max(1.5 * spread)).copied().collect();
        if next.len() <= degree + 3 {
            break;
        }
        used = next;
        fit = Baseline::fit(&used, degree).unwrap_or(fit);
    }
    (fit, xh)
}

fn columns(ink: &Ink, pieces: &[Part], before: &Baseline, xh: f64) -> Vec<(f64, f64)> {
    let mut lowest: std::collections::BTreeMap<usize, usize> = std::collections::BTreeMap::new();
    let step = (0.25 * xh).max(1.0) as usize;
    for p in pieces.iter().filter(|p| p.h as f64 > 0.5 * xh) {
        for x in (p.x..p.x + p.w).step_by(step) {
            let floor = before.at(x as f64) + 0.45 * xh;
            let foot = (p.y..(p.y + p.h).min(floor.max(0.0) as usize)).rev().find(|y| ink.labels.get(y * ink.w + x) == Some(&p.label));
            if let Some(y) = foot
                && y as f64 > before.at(x as f64) - 0.6 * xh
            {
                let low = lowest.entry(x / step).or_insert(0);
                *low = (*low).max(y + 1);
            }
        }
    }
    // The feet of the letters: columns lower than both neighbours.
    let all: Vec<(usize, usize)> = lowest.into_iter().collect();
    all.windows(3)
        .filter_map(|w| match w {
            [a, b, c] if b.1 >= a.1 && b.1 >= c.1 => Some(((b.0 * step) as f64, b.1 as f64)),
            _ => None,
        })
        .collect()
}

/// The lines of the page in the order of reading, for text that runs to the right.
pub(crate) fn lines(ink: &Ink, hand: bool) -> Vec<Line> {
    let mut out: Vec<Line> = blocks(ink, hand).iter().flat_map(|b| of_block(ink, b)).collect();
    out.truncate(MOST_LINES);
    out
}

fn of_block(ink: &Ink, block: &Block) -> Vec<Line> {
    let xh = ink.x_height;
    let parts = &block.parts;
    let mut middles: Vec<(Baseline, f64)> = peaks(ink, parts).into_iter().map(|y| (Baseline::level(y + 0.5 * xh), xh)).collect();
    let mut given = assign(ink, parts, &middles);
    for _ in 0..2 {
        for (m, pieces) in middles.iter_mut().zip(&given) {
            *m = baseline(ink, pieces, &m.0, xh);
        }
        given = assign(ink, parts, &middles);
    }
    middles
        .into_iter()
        .zip(given)
        .filter(|((_, xh), pieces)| pieces.iter().any(|p| p.h as f64 > 0.55 * xh))
        .map(|((base, x_height), pieces)| Line { base, x_height, pieces, block: block.order })
        .collect()
}
