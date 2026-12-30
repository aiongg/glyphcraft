//! The blocks of text on a page in the order of reading: columns side by side, and what runs over
//! them, such as a headline or the number of the page.
//!
//! A column begins where a strip without ink runs down the page with text on both sides. What
//! crosses the strip above or below parts the page there first, so that the columns under a
//! headline are read after it and before the next one.

use crate::ink::{Ink, Part};

/// Side of a cell, in x-heights, in which ink is looked for.
const CELL: f64 = 0.25;
/// What parts columns.
struct Limits {
    /// Narrowest strip in cells: wider than the spaces of a line set wide.
    strip: usize,
    /// A wider strip than this, in cells, counts no more.
    full: usize,
    /// Least height, in x-heights, over which text stands on both sides: about four lines.
    high: f64,
}
const PRINT: Limits = Limits { strip: 5, full: 12, high: 7.0 };
/// Written words and lines stand farther apart beside the height of the small letters.
const WRITING: Limits = Limits { strip: 14, full: 28, high: 16.0 };
/// Narrowest column in x-heights: figures at the end of the lines of a table of contents, or notes
/// in the margin, are read with their lines.
const LEAST_WIDE: f64 = 8.0;
/// Type of this many x-heights over the first lines of the columns is a headline over them all, even
/// where it is too short to cross a strip.
const LARGER: f64 = 1.3;
/// Parts smaller than this many x-heights are left out of the search: dust lies between columns, too.
const SPECK: f64 = 0.3;
/// Blocks inside blocks at most.
const DEPTH: usize = 12;

#[derive(Clone, Debug)]
pub(crate) struct Block {
    pub parts: Vec<Part>,
    /// Its place in the order of reading, for text that runs to the right and to the left.
    pub order: [usize; 2],
}

/// A strip without ink, in pixels of the work page.
struct Strip {
    middle: f64,
    top: f64,
    bottom: f64,
}

/// The strip that parts the most text, if there is one.
fn strip(parts: &[Part], xh: f64, limits: &Limits) -> Option<Strip> {
    let least_strip = limits.strip;
    let cell = CELL * xh;
    let counted = || parts.iter().filter(|p| p.w.max(p.h) as f64 >= SPECK * xh);
    let x0 = counted().map(|p| p.x).min()? as f64;
    let y0 = counted().map(|p| p.y).min()? as f64;
    let x1 = counted().map(|p| p.x + p.w).max()? as f64;
    let y1 = counted().map(|p| p.y + p.h).max()? as f64;
    let (w, h) = (((x1 - x0) / cell) as usize + 1, ((y1 - y0) / cell) as usize + 1);
    let least_high = (limits.high / CELL) as usize;
    let least_wide = (LEAST_WIDE / CELL) as usize;
    if w < 2 * least_wide + least_strip || h < least_high {
        return None;
    }
    let mut inked = vec![false; w * h];
    for p in counted() {
        let at = |v: usize, from: f64| ((v as f64 - from) / cell) as usize;
        for row in inked.chunks_mut(w).take(at(p.y + p.h - 1, y0) + 1).skip(at(p.y, y0)) {
            row.iter_mut().take(at(p.x + p.w - 1, x0) + 1).skip(at(p.x, x0)).for_each(|c| *c = true);
        }
    }
    // For each row the first and the last cell with ink, and for each cell how many are free from it on.
    let ends: Vec<Option<(usize, usize)>> = inked.chunks(w).map(|row| Some((row.iter().position(|c| *c)?, row.iter().rposition(|c| *c)?))).collect();
    let mut free = vec![0usize; w * h];
    for (row, out) in inked.chunks(w).zip(free.chunks_mut(w)) {
        let mut n = 0;
        for (c, o) in row.iter().zip(out.iter_mut()).rev() {
            n = if *c { 0 } else { n + 1 };
            *o = n;
        }
    }
    // Score and place of the strip, its rows, and the first row with text on both sides.
    let mut best: Option<(usize, usize, std::ops::Range<usize>, usize)> = None;
    for wide in least_strip..=limits.full {
        for x in least_wide..(w + 1).saturating_sub(wide + least_wide) {
            let mut from = 0;
            for y in 0..=h {
                if y < h && free.get(y * w + x).is_some_and(|&n| n >= wide) {
                    continue;
                }
                let run = from..y;
                let top = std::mem::replace(&mut from, y + 1);
                if run.len() < least_high {
                    continue;
                }
                let rows = || run.clone().filter_map(|y| ends.get(y).copied().flatten().map(|(a, b)| (y, a, b)));
                let left = || rows().filter(|r| r.1 < x);
                let right = || rows().filter(|r| r.2 >= x + wide);
                let (Some(l0), Some(l1), Some(r0), Some(r1)) = (left().next(), left().last(), right().next(), right().last()) else { continue };
                let both = l1.0.min(r1.0).saturating_sub(l0.0.max(r0.0));
                let left_wide = x - left().map(|r| r.1).min().unwrap_or(x);
                let right_wide = right().map(|r| r.2).max().unwrap_or(0).saturating_sub(x + wide);
                let score = both * wide;
                if both >= least_high && left_wide >= least_wide && right_wide >= least_wide && best.as_ref().is_none_or(|b| score > b.0) {
                    best = Some((score, x, run.clone(), l0.0.max(r0.0)));
                }
            }
        }
    }
    let (_, x, run, both) = best?;
    // What only reaches into the strip from one side, such as the longest line of a column, doesn't
    // end it: it goes on as far as a narrower one inside it.
    let is_free = |x: usize, y: usize| free.get(y * w + x).is_some_and(|&n| n >= least_strip);
    let grown = |x: usize| {
        let top = (0..run.start).rev().take_while(|&y| is_free(x, y)).last().unwrap_or(run.start);
        let bottom = (run.end..h).take_while(|&y| is_free(x, y)).last().map_or(run.end, |y| y + 1);
        (x, top, bottom)
    };
    let beside = |x: &usize| run.clone().all(|y| is_free(*x, y));
    let places = (x..w).take_while(beside).chain((0..x).rev().take_while(beside));
    let (x, top, bottom) = places.map(grown).max_by_key(|g| g.2 - g.1)?;
    let edge = |y: usize| y0 + y as f64 * cell;
    let mut top = if top == 0 { f64::MIN } else { edge(top) };
    let mut over: Vec<usize> = counted().filter(|p| (top..edge(both)).contains(&(p.y as f64 + p.h as f64 / 2.0))).map(|p| p.h).collect();
    over.sort_unstable();
    if over.get(over.len() / 2).is_some_and(|&h| h as f64 >= LARGER * xh) {
        top = edge(both);
    }
    Some(Strip { middle: x0 + (x as f64 + least_strip as f64 / 2.0) * cell, top, bottom: if bottom >= h { f64::MAX } else { edge(bottom) } })
}

fn parted(parts: Vec<Part>, xh: f64, limits: &Limits, depth: usize) -> Vec<Block> {
    if parts.is_empty() {
        return Vec::new();
    }
    let Some(strip) = (depth > 0).then(|| strip(&parts, xh, limits)).flatten() else { return vec![Block { parts, order: [0, 0] }] };
    let (mut above, mut left, mut right, mut below) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for p in parts {
        let (x, y) = (p.x as f64 + p.w as f64 / 2.0, p.y as f64 + p.h as f64 / 2.0);
        let side = if y < strip.top {
            &mut above
        } else if y > strip.bottom {
            &mut below
        } else if x < strip.middle {
            &mut left
        } else {
            &mut right
        };
        side.push(p);
    }
    let [above, left, right, below] = [above, left, right, below].map(|p| parted(p, xh, limits, depth - 1));
    let (a, l, r) = (above.len(), left.len(), right.len());
    let mut out = Vec::new();
    for (blocks, before) in [(above, [0, 0]), (left, [a, a + r]), (right, [a + l, a]), (below, [a + l + r, a + l + r])] {
        let [ltr, rtl] = before;
        out.extend(blocks.into_iter().map(|b| Block { order: [b.order[0] + ltr, b.order[1] + rtl], ..b }));
    }
    out
}

pub(crate) fn blocks(ink: &Ink, hand: bool) -> Vec<Block> {
    parted(ink.parts.clone(), ink.x_height, if hand { &WRITING } else { &PRINT }, DEPTH)
}
