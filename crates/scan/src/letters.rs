//! A line's ink as pieces from left to right, where a piece may be cut and which neighbours may
//! belong together, and how every such candidate looks.
//!
//! A candidate is looked at on a small canvas with the x-height always the same: the directions
//! of its edges and its ink, each in coarse cells, as one list of numbers of length 1.

use crate::ink::{Ink, Part};
use crate::lines::{Baseline, Line};
use crate::raster::product;

/// Canvas in cells of a twelfth of an x-height: width, height, row of the baseline.
const CANVAS: (usize, usize) = (28, 40);
const CANVAS_BASE: f64 = 28.0;
const CANVAS_X: f64 = 12.0;
/// Blur on the canvas: larger forgives more difference of shape and weight.
const CANVAS_BLUR: f64 = 0.9;
const DIRECTIONS: usize = 8;
/// Sides of the coarse cells, for the edges and for the ink.
const EDGE_CELL: usize = 4;
const INK_CELL: usize = 2;
/// Share of the edges beside that of the ink; squares add up to 1.
const EDGES: f32 = 0.8;
const INKED: f32 = 0.6;
/// Numbers in one look.
pub(crate) const LOOK: usize = DIRECTIONS * (CANVAS.0 / EDGE_CELL) * (CANVAS.1 / EDGE_CELL) + (CANVAS.0 / INK_CELL) * (CANVAS.1 / INK_CELL);

/// Most pieces joined to one letter, in print and in joined writing.
const JOIN_PRINT: usize = 5;
const JOIN_WRITING: usize = 7;
/// Widest candidate in x-heights.
const WIDEST: f64 = 3.4;
/// Cost of joining two pieces that stand apart, and two that stand above each other.
const JOIN_APART: f64 = 0.12;
const JOIN_ABOVE: f64 = 0.03;
/// Cost of each side of a candidate that lies on a cut: larger cuts less.
const CUT_PRINT: f64 = 0.09;
const CUT_WRITING: f64 = 0.03;
/// Pieces wider than this many x-heights may be cut, in print and in joined writing.
const CUT_FROM_PRINT: f64 = 1.15;
const CUT_FROM_WRITING: f64 = 0.55;
/// Thickest place, in strokes, where a cut may be.
const CUT_THICK_PRINT: f64 = 1.9;
const CUT_THICK_WRITING: f64 = 2.3;
/// Least distance of two cuts in x-heights.
const CUT_APART_PRINT: f64 = 0.3;
const CUT_APART_WRITING: f64 = 0.22;
/// A mark ends at least this many x-heights above the baseline.
const MARK_FOOT: f64 = 0.72;
/// How deep the open side of a letter counts for the gap beside it, in x-heights: larger takes a
/// period and an r to stand farther from what follows them.
const OPEN_SIDE: f64 = 0.2;
/// A letter made by the person that is taller than this many x-heights is an initial: it is looked
/// at as a capital, whose height in x-heights is the second number.
const INITIAL: f64 = 2.6;
const CAPITAL: f64 = 1.45;
/// Most pieces of a line; the smallest beyond it are left out.
const MOST_PIECES: usize = 600;

/// Ink pixels within a rectangle of the work page.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Bits {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
    pub v: Vec<bool>,
}

impl Bits {
    fn of(ink: &Ink, p: &Part) -> Bits {
        let mut v = Vec::with_capacity(p.w * p.h);
        for y in p.y..p.y + p.h {
            let start = y * ink.w + p.x;
            let row = ink.labels.get(start..start + p.w).unwrap_or_default();
            v.extend(row.iter().map(|&l| l == p.label));
        }
        v.resize(p.w * p.h, false);
        Bits { x: p.x, y: p.y, w: p.w, h: p.h, v }
    }

    pub fn pixels(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.v.iter().enumerate().filter(|(_, b)| **b).map(|(i, _)| (self.x + i % self.w.max(1), self.y + i / self.w.max(1)))
    }

    pub fn from_pixels(pixels: &[(usize, usize)]) -> Option<Bits> {
        let x = pixels.iter().map(|p| p.0).min()?;
        let y = pixels.iter().map(|p| p.1).min()?;
        let w = pixels.iter().map(|p| p.0).max()? - x + 1;
        let h = pixels.iter().map(|p| p.1).max()? - y + 1;
        let mut v = vec![false; w * h];
        for p in pixels {
            if let Some(b) = v.get_mut((p.1 - y) * w + p.0 - x) {
                *b = true;
            }
        }
        Some(Bits { x, y, w, h, v })
    }

    /// The ink of several parts.
    pub fn of_all(ink: &Ink, parts: &[Part]) -> Option<Bits> {
        Bits::joined(parts.iter().map(|p| Bits::of(ink, p)).collect::<Vec<_>>().iter())
    }

    pub fn joined<'a>(all: impl Iterator<Item = &'a Bits>) -> Option<Bits> {
        Bits::from_pixels(&all.flat_map(Bits::pixels).collect::<Vec<_>>())
    }

    /// The part for which `keep` holds, and the rest.
    pub fn parted(&self, keep: impl Fn(usize, usize) -> bool) -> (Option<Bits>, Option<Bits>) {
        let (kept, rest): (Vec<_>, Vec<_>) = self.pixels().partition(|&(x, y)| keep(x, y));
        (Bits::from_pixels(&kept), Bits::from_pixels(&rest))
    }

    /// Ink per column.
    pub fn columns(&self) -> Vec<f64> {
        let mut out = vec![0.0; self.w];
        for (x, _) in self.pixels() {
            if let Some(c) = out.get_mut(x - self.x) {
                *c += 1.0;
            }
        }
        out
    }

    pub fn right(&self) -> f64 {
        (self.x + self.w) as f64
    }

    /// The first and the last inked pixel of row `y` of the page.
    fn ends(&self, y: usize) -> Option<(usize, usize)> {
        let from = y.checked_sub(self.y)? * self.w;
        let row = self.v.get(from..from + self.w)?;
        Some((self.x + row.iter().position(|b| *b)?, self.x + row.iter().rposition(|b| *b)?))
    }
}

/// The smallest piece that names are given to, alone or joined with its neighbours.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Atom {
    pub bits: Bits,
    /// The middle of the stroke that was cut to part this piece from the one on its left.
    pub cut: Option<(f64, f64)>,
    /// Made by the person: never joined with others.
    pub whole: bool,
    /// Named by the person.
    pub name: Option<u32>,
    /// Its place in the ink was marked by the person: shown even where the typed text has no
    /// character for it.
    pub marked: bool,
    /// Where it stands, if not on the baseline of its line: an initial over several lines.
    pub foot: Option<f64>,
}

impl Atom {
    fn found(bits: Bits, cut: Option<(f64, f64)>) -> Atom {
        Atom { bits, cut, whole: false, name: None, marked: false, foot: None }
    }

    /// Cut at the column `x`, as if the cut had been found with the line.
    pub fn parted(&self, x: usize) -> Option<[Atom; 2]> {
        let (left, right) = self.bits.parted(|at, _| at < x);
        Some([Atom::found(left?, self.cut), Atom::found(right?, Some(stroke_middle(&self.bits, x)))])
    }

    /// Cut at the column `x`, where both parts are what the piece was: a letter that the person made stays two such.
    pub fn cut_at(&self, x: usize) -> Option<[Atom; 2]> {
        let halves = self.parted(x)?;
        Some(if self.whole { halves.map(|half| Atom { bits: half.bits, cut: half.cut, ..self.clone() }) } else { halves })
    }

    /// A letter made by the person.
    pub fn made(bits: Bits, cut: Option<(f64, f64)>, name: Option<u32>) -> Atom {
        Atom { bits, cut, whole: true, name, marked: false, foot: None }
    }
}

/// Pieces `first..=last` as one letter.
#[derive(Clone, Debug)]
pub(crate) struct Candidate {
    pub first: usize,
    pub last: usize,
    pub look: Box<[f32]>,
    /// In x-heights.
    pub width: f64,
    pub x0: f64,
    pub x1: f64,
    pub cost: f64,
}

#[derive(Clone, Debug)]
pub(crate) struct Row {
    pub base: Baseline,
    pub x_height: f64,
    pub atoms: Vec<Atom>,
    /// By `first`, then `last`.
    pub candidates: Vec<Candidate>,
    /// For each piece the gap on its left, see [`Row::gap`].
    pub gaps: Vec<f64>,
    joined: bool,
}

/// How ink looks. `pixels` with the pixel size `1 / px` of an x-height.
pub(crate) fn look(pixels: impl Iterator<Item = (usize, usize)>, middle: f64, base: f64, px: f64) -> Box<[f32]> {
    let scale = CANVAS_X / px.max(1.0);
    let (cw, ch) = CANVAS;
    let mut canvas = vec![0.0f32; cw * ch];
    let splat = |canvas: &mut [f32], w: usize, u: f64, v: f64, weight: f32| {
        let (x, y) = (u.floor(), v.floor());
        let (fx, fy) = ((u - x) as f32, (v - y) as f32);
        for (dx, dy, part) in [(0.0, 0.0, (1.0 - fx) * (1.0 - fy)), (1.0, 0.0, fx * (1.0 - fy)), (0.0, 1.0, (1.0 - fx) * fy), (1.0, 1.0, fx * fy)] {
            let (x, y) = (x + dx, y + dy);
            if x >= 0.0
                && y >= 0.0
                && (x as usize) < w
                && let Some(c) = canvas.get_mut(y as usize * w + x as usize)
            {
                *c += weight * part;
            }
        }
    };
    let weight = (scale * scale) as f32;
    for (x, y) in pixels {
        let u = (x as f64 + 0.5 - middle) * scale + cw as f64 / 2.0 - 0.5;
        let v = (y as f64 + 0.5 - base) * scale + CANVAS_BASE - 0.5;
        splat(&mut canvas, cw, u, v, weight);
    }
    let soft = crate::raster::Field { w: cw, h: ch, v: canvas }.blurred(CANVAS_BLUR);
    let (ew, eh) = (cw / EDGE_CELL, ch / EDGE_CELL);
    let (iw, ih) = (cw / INK_CELL, ch / INK_CELL);
    let mut edges = vec![0.0f32; DIRECTIONS * ew * eh];
    let mut inked = vec![0.0f32; iw * ih];
    for y in 0..ch {
        for x in 0..cw {
            let (i, j) = (x as isize, y as isize);
            let ink = soft.get(i, j);
            if ink > 0.0 {
                let cell = |v: usize| (v as f64 + 0.5) / INK_CELL as f64 - 0.5;
                splat(&mut inked, iw, cell(x), cell(y), ink);
            }
            let (gx, gy) = (soft.get(i + 1, j) - soft.get(i - 1, j), soft.get(i, j + 1) - soft.get(i, j - 1));
            let strength = gx.hypot(gy);
            if strength > 1e-4 {
                let turn = f64::from(gy.atan2(gx)).rem_euclid(std::f64::consts::TAU) / std::f64::consts::TAU * DIRECTIONS as f64;
                let part = (turn - turn.floor()) as f32;
                let cell = |v: usize| (v as f64 + 0.5) / EDGE_CELL as f64 - 0.5;
                for (d, share) in [(turn as usize % DIRECTIONS, 1.0 - part), ((turn as usize + 1) % DIRECTIONS, part)] {
                    if let Some(plane) = edges.get_mut(d * ew * eh..(d + 1) * ew * eh) {
                        splat(plane, ew, cell(x), cell(y), strength * share);
                    }
                }
            }
        }
    }
    let mut out = Vec::with_capacity(LOOK);
    for (list, share) in [(edges, EDGES), (inked, INKED)] {
        let length = list.iter().map(|v| v * v).sum::<f32>().sqrt() + 1e-6;
        out.extend(list.iter().map(|v| v * share / length));
    }
    out.into_boxed_slice()
}

/// The product of two looks: 1 for the same shape.
pub(crate) fn alike(a: &[f32], b: &[f32]) -> f64 {
    product(a, b)
}

/// The usual thickness of the strokes of a page, in pixels of the work page.
pub(crate) fn stroke(ink: &Ink) -> f64 {
    let mut all: Vec<f64> = ink.parts.iter().filter(|p| p.h as f64 > 0.5 * ink.x_height).map(|p| p.area as f64 / p.h.max(p.w) as f64).collect();
    all.sort_by(f64::total_cmp);
    all.get(all.len() / 2).copied().unwrap_or(0.2 * ink.x_height)
}

/// Columns where a wide piece may be cut.
fn cuts(ink: &Ink, bits: &Bits, xh: f64, stroke: f64) -> Vec<usize> {
    let (from, thick, apart) =
        if ink.joined { (CUT_FROM_WRITING, CUT_THICK_WRITING, CUT_APART_WRITING) } else { (CUT_FROM_PRINT, CUT_THICK_PRINT, CUT_APART_PRINT) };
    if bits.w as f64 <= from * xh {
        return Vec::new();
    }
    let sigma = (0.04 * xh).max(1.0);
    let columns = crate::raster::Field { w: bits.w, h: 1, v: bits.columns().iter().map(|&c| c as f32).collect() }.blurred(sigma);
    // `blurred` also blurs down the single row; that scales every column alike.
    let tall = crate::raster::Field { w: 1, h: 1, v: vec![1.0] }.blurred(sigma).get(0, 0).max(1e-3);
    let at = |x: usize| f64::from(columns.get(x as isize, 0) / tall);
    let mut low: Vec<usize> = (1..bits.w.saturating_sub(1))
        .filter(|&x| at(x) <= at(x - 1) && at(x) < at(x + 1) && at(x) < thick * stroke)
        .filter(|&x| x as f64 > 0.2 * xh && (x as f64) < bits.w as f64 - 0.2 * xh)
        .collect();
    low.sort_by(|&a, &b| at(a).total_cmp(&at(b)));
    let mut out: Vec<usize> = Vec::new();
    for x in low {
        if out.iter().all(|&o| o.abs_diff(x) as f64 >= apart * xh) {
            out.push(x);
        }
    }
    out.sort_unstable();
    out
}

/// The middle of the ink in the column at `x`.
fn stroke_middle(bits: &Bits, x: usize) -> (f64, f64) {
    let rows: Vec<usize> = bits.pixels().filter(|p| p.0 == x || p.0 + 1 == x).map(|p| p.1).collect();
    let y = if rows.is_empty() { bits.y as f64 + bits.h as f64 / 2.0 } else { rows.iter().sum::<usize>() as f64 / rows.len() as f64 };
    (x as f64, y)
}

impl Row {
    pub fn new(ink: &Ink, line: &Line, stroke: f64, hand: bool) -> Row {
        let (base, xh) = (line.base, line.x_height);
        let mut parts = line.pieces.clone();
        if parts.len() > MOST_PIECES {
            parts.sort_by_key(|p| std::cmp::Reverse(p.area));
            parts.truncate(MOST_PIECES);
        }
        let foot = |p: &Part| (p.y + p.h) as f64;
        let middle = |p: &Part| p.x as f64 + p.w as f64 / 2.0;
        let is_mark = |p: &Part| {
            let b = base.at(middle(p));
            let above = foot(p) < b - MARK_FOOT * xh && (p.h as f64) < 0.95 * xh;
            let below = p.y as f64 > b + 0.12 * xh && (p.h as f64) < 0.6 * xh;
            above || below
        };
        let (marks, bodies): (Vec<Part>, Vec<Part>) = parts.into_iter().partition(is_mark);
        // Each mark to the letter under or over it, or else on its own.
        let mut groups: Vec<(Part, Vec<Part>)> = bodies.into_iter().map(|b| (b, Vec::new())).collect();
        let count = groups.len();
        for m in marks {
            let above = foot(&m) < base.at(middle(&m));
            let owner = (0..count)
                .filter_map(|k| groups.get(k).map(|g| (k, g.0)))
                .filter(|(_, b)| b.h as f64 >= 0.5 * xh)
                .filter_map(|(k, b)| {
                    let (l, r) = (m.x as f64, (m.x + m.w) as f64);
                    let (bl, br) = (b.x as f64, (b.x + b.w) as f64);
                    let gap = (bl - r).max(l - br).max(0.0);
                    let over = r.min(br) - l.max(bl);
                    let beside = over >= if above { 0.3 } else { 0.6 } * m.w as f64 || (above && hand && gap < 0.35 * xh);
                    let clear = if above {
                        foot(&m) <= b.y as f64 + 0.45 * b.h as f64 + 3.0
                    } else {
                        m.y as f64 + 3.0 >= foot(&b) && foot(&b) < base.at(middle(&b)) + 0.2 * xh
                    };
                    (beside && clear).then_some(((middle(&m) - middle(&b)).abs() + gap, k))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            match owner.and_then(|(_, k)| groups.get_mut(k)) {
                Some(g) => g.1.push(m),
                None => groups.push((m, Vec::new())),
            }
        }
        let place = |p: &Part| p.x as f64 + 0.5 * (p.w as f64).min(xh);
        groups.sort_by(|a, b| place(&a.0).total_cmp(&place(&b.0)));
        let mut atoms = Vec::new();
        for (body, marks) in groups {
            let bits = Bits::of(ink, &body);
            let cuts = cuts(ink, &bits, xh, stroke);
            let mut pieces: Vec<Vec<Bits>> = Vec::new();
            for (from, to) in std::iter::once(0).chain(cuts.iter().copied()).zip(cuts.iter().copied().chain([bits.w])) {
                let (piece, _) = bits.parted(|x, _| (from..to).contains(&(x - bits.x)));
                pieces.push(piece.into_iter().collect());
            }
            for m in marks {
                let at = middle(&m) - bits.x as f64;
                let k = cuts.iter().filter(|&&c| c as f64 <= at).count();
                if let Some(p) = pieces.get_mut(k) {
                    p.push(Bits::of(ink, &m));
                }
            }
            for (k, piece) in pieces.iter().enumerate() {
                let Some(all) = Bits::joined(piece.iter()) else { continue };
                let cut = k.checked_sub(1).and_then(|k| cuts.get(k)).map(|&c| stroke_middle(&bits, bits.x + c));
                atoms.push(Atom::found(all, cut));
            }
        }
        atoms.truncate(MOST_PIECES);
        let mut row = Row { atoms, ..Row::empty(base, xh, ink.joined) };
        row.look_again();
        row
    }

    pub fn empty(base: Baseline, x_height: f64, joined: bool) -> Row {
        Row { base, x_height, atoms: Vec::new(), candidates: Vec::new(), gaps: Vec::new(), joined }
    }

    /// The row of one letter that belongs to no line.
    pub fn alone(base: Baseline, x_height: f64, letter: Atom) -> Row {
        let mut row = Row::empty(base, x_height, false);
        row.insert(letter);
        row.look_again();
        row
    }

    /// The first and the last column with ink.
    pub fn extent(&self) -> Option<(f64, f64)> {
        let x0 = self.atoms.iter().map(|a| a.bits.x).min()?;
        Some((x0 as f64, self.atoms.iter().map(|a| a.bits.right()).fold(0.0, f64::max)))
    }

    /// The widths of the words from left to right, in x-heights: groups of ink between gaps wider than `gap`.
    pub fn words(&self, gap: f64) -> Vec<f64> {
        let mut ends: Vec<(f64, f64)> = Vec::new();
        for (atom, before) in self.atoms.iter().zip(&self.gaps) {
            let (x0, x1) = (atom.bits.x as f64, atom.bits.right());
            match ends.last_mut().filter(|_| *before <= gap) {
                Some(word) => *word = (word.0.min(x0), word.1.max(x1)),
                None => ends.push((x0, x1)),
            }
        }
        ends.into_iter().map(|(x0, x1)| ((x1 - x0) / self.x_height).max(0.0)).collect()
    }

    /// The gap between two letters in x-heights as the eye sees it: from side to side over the
    /// height of the small letters, where a round or an open side counts as standing farther off.
    pub fn gap(&self, left: &[&Bits], right: &[&Bits]) -> f64 {
        let (Some(from), Some(to)) = (left.iter().map(|b| b.right()).reduce(f64::max), right.iter().map(|b| b.x as f64).reduce(f64::min)) else {
            return f64::MAX;
        };
        let deep = OPEN_SIDE * self.x_height;
        let base = self.base.at((from + to) / 2.0);
        let rows = (base - self.x_height).max(0.0) as usize..base.max(0.0) as usize;
        let count = rows.len().max(1) as f64;
        let open: f64 = rows
            .map(|y| {
                let l = left.iter().filter_map(|b| b.ends(y)).map(|e| e.1 as f64 + 1.0).reduce(f64::max);
                let r = right.iter().filter_map(|b| b.ends(y)).map(|e| e.0 as f64).reduce(f64::min);
                l.map_or(deep, |l| (from - l).min(deep)) + r.map_or(deep, |r| (r - to).min(deep))
            })
            .sum();
        (to - from + open / count) / self.x_height
    }

    /// The candidates of the pieces as they are now: after [`Row::join`], [`Row::insert`], [`Row::remove`], [`Row::split`], [`Row::drag`]
    /// and [`Row::holding`], once for all of them.
    pub fn look_again(&mut self) {
        let most = if self.joined { JOIN_WRITING } else { JOIN_PRINT };
        let cut_cost = if self.joined { CUT_WRITING } else { CUT_PRINT };
        let xh = self.x_height;
        let bits: Vec<&Bits> = self.atoms.iter().map(|a| &a.bits).collect();
        self.gaps =
            (0..bits.len()).map(|i| self.gap(bits.get(i.saturating_sub(4)..i).unwrap_or_default(), bits.get(i..=i).unwrap_or_default())).collect();
        let atom = |i: usize| self.atoms.get(i);
        let is_cut = |i: usize| atom(i).is_some_and(|a| a.cut.is_some());
        let mut out = Vec::new();
        for first in 0..self.atoms.len() {
            let (mut x0, mut x1) = (f64::MAX, f64::MIN);
            let mut cost = 0.0;
            for last in first..self.atoms.len() {
                let Some(a) = atom(last) else { break };
                // A piece that was cut into many can still be one letter.
                let one_part = (first + 1..=last).all(is_cut);
                if (last - first >= most && !one_part) || (last > first && (a.whole || atom(first).is_some_and(|f| f.whole))) {
                    break;
                }
                let (left, right) = (a.bits.x as f64, a.bits.right());
                if last > first && a.cut.is_none() {
                    let over = right.min(x1) - left.max(x0);
                    cost += if over > 0.5 * (right - left).min(x1 - x0) { JOIN_ABOVE } else { JOIN_APART };
                }
                (x0, x1) = (x0.min(left), x1.max(right));
                if x1 - x0 > WIDEST * xh && last > first {
                    break;
                }
                let middle = (x0 + x1) / 2.0;
                let pixels = self.atoms.get(first..=last).unwrap_or_default().iter().flat_map(|a| a.bits.pixels());
                let sides = f64::from(u8::from(is_cut(first))) + f64::from(u8::from(is_cut(last + 1)));
                let foot = a.foot.unwrap_or((a.bits.y + a.bits.h) as f64);
                let initial = a.whole && a.bits.h as f64 > INITIAL * xh;
                let (base, size) = if initial { (foot, a.bits.h as f64 / CAPITAL) } else { (self.base.at(middle), xh) };
                out.push(Candidate {
                    first,
                    last,
                    look: look(pixels, middle, base, size),
                    width: (x1 - x0) / size,
                    x0,
                    x1,
                    cost: cost + if a.whole { 0.0 } else { cut_cost * sides },
                });
            }
        }
        self.candidates = out;
    }

    /// Whether the piece `i` was cut from the one before it.
    pub fn is_cut(&self, i: usize) -> bool {
        self.atoms.get(i).is_some_and(|a| a.cut.is_some())
    }

    fn union(&self, first: usize, last: usize) -> Option<Bits> {
        Bits::joined(self.atoms.get(first..=last)?.iter().map(|a| &a.bits))
    }

    /// Pieces `first..=last` replaced.
    fn replace(&mut self, first: usize, last: usize, with: Vec<Atom>) {
        if first <= last && last < self.atoms.len() {
            self.atoms.splice(first..=last, with);
        }
    }

    /// Makes one letter of the pieces, with a name if the person gave one.
    pub fn join(&mut self, first: usize, last: usize, name: Option<u32>) {
        let cut = self.atoms.get(first).and_then(|a| a.cut);
        if let Some(bits) = self.union(first, last) {
            self.replace(first, last, vec![self.changed(first, bits, cut, name)]);
        }
    }

    /// The piece `first` with other ink.
    fn changed(&self, first: usize, bits: Bits, cut: Option<(f64, f64)>, name: Option<u32>) -> Atom {
        let (marked, foot) = self.atoms.get(first).map_or((false, None), |a| (a.marked, a.foot));
        Atom { marked, foot, ..Atom::made(bits, cut, name) }
    }

    /// Adds a letter made by the person at its place from left to right.
    pub fn insert(&mut self, atom: Atom) {
        let place = |b: &Bits| b.x as f64 + 0.5 * (b.w as f64).min(self.x_height);
        let at = self.atoms.partition_point(|a| place(&a.bits) <= place(&atom.bits));
        self.atoms.insert(at, atom);
    }

    pub fn remove(&mut self, first: usize, last: usize) {
        self.replace(first, last, Vec::new());
    }

    /// The same line with other pieces.
    pub fn with(&self, atoms: Vec<Atom>) -> Row {
        let mut row = self.holding(atoms);
        row.look_again();
        row
    }

    /// As [`Row::with`], not looked at yet.
    pub fn holding(&self, atoms: Vec<Atom>) -> Row {
        Row { atoms, ..Row::empty(self.base, self.x_height, self.joined) }
    }

    /// How ink of this line looks as a letter.
    pub fn seen(&self, bits: &Bits) -> Candidate {
        let (x0, x1) = (bits.x as f64, bits.right());
        let middle = (x0 + x1) / 2.0;
        let look = look(bits.pixels(), middle, self.base.at(middle), self.x_height);
        Candidate { first: 0, last: 0, look, width: (x1 - x0) / self.x_height, x0, x1, cost: 0.0 }
    }

    /// Two letters of the pieces, parted at `x` or at the thinnest place near the middle. Returns the column; `None` if there is no ink on
    /// one side of it.
    pub fn split(&mut self, first: usize, last: usize, x: Option<f64>) -> Option<usize> {
        let bits = self.union(first, last)?;
        let columns = bits.columns();
        let thinnest = || {
            let n = columns.len() as f64;
            let cost = |i: usize| columns.get(i).copied().unwrap_or(0.0) + 0.3 * self.x_height * (2.0 * i as f64 / n - 1.0).powi(2);
            let near = (columns.len() / 5..columns.len() - columns.len() / 5).min_by(|&a, &b| cost(a).total_cmp(&cost(b)));
            bits.x + near.unwrap_or(columns.len() / 2)
        };
        let at = x.map_or_else(thinnest, |x| x.max(0.0) as usize);
        let cut = self.atoms.get(first).and_then(|a| a.cut);
        let (Some(left), Some(right)) = bits.parted(|x, _| x < at) else { return None };
        let touched = columns.get(at.saturating_sub(bits.x)).is_some_and(|c| *c > 0.0);
        let between = touched.then(|| stroke_middle(&bits, at));
        let whole = |bits, cut| self.changed(first, bits, cut, None);
        let halves = vec![whole(left, cut), whole(right, between)];
        self.replace(first, last, halves);
        Some(at)
    }

    /// The box of the pieces with one side moved to `to`: ink goes to the neighbour or comes from it.
    pub fn drag(&mut self, first: usize, last: usize, side: Side, to: f64) {
        let Some(bits) = self.union(first, last) else { return };
        let cut = self.atoms.get(first).and_then(|a| a.cut);
        let name = self.atoms.get(first).and_then(|a| a.name);
        let limit = to.max(0.0) as usize;
        match side {
            Side::Top | Side::Bottom => {
                let (kept, _) = bits.parted(|_, y| if side == Side::Top { y >= limit } else { y < limit });
                if let Some(bits) = kept {
                    let kept = self.changed(first, bits, cut, name);
                    self.replace(first, last, vec![kept]);
                }
            }
            Side::Left | Side::Right => {
                let left = side == Side::Left;
                let inside = |x: usize| if left { x >= limit } else { x < limit };
                let neighbour = if left { first.checked_sub(1) } else { Some(last + 1).filter(|&n| n < self.atoms.len()) };
                let (Some(mut mine), given) = bits.parted(|x, _| inside(x)) else { return };
                let mut other = neighbour.and_then(|n| self.atoms.get(n)).map(|a| a.bits.clone());
                let taken = other.as_ref().and_then(|o| {
                    let (a, b) = o.parted(|x, _| inside(x));
                    // Overhanging letters overlap: a neighbour that reaches in only a little stays.
                    a.filter(|a| a.w as f64 > 0.12 * self.x_height && given.is_none()).map(|a| (a, b))
                });
                if let Some((a, rest)) = taken {
                    mine = Bits::joined([&mine, &a].into_iter()).unwrap_or(mine);
                    other = rest;
                }
                let touch = |a: &Bits, b: &Bits| a.x as f64 <= b.right() + 0.15 * self.x_height && b.x as f64 <= a.right() + 0.15 * self.x_height;
                let mut loose = None;
                if let Some(g) = given {
                    match &other {
                        Some(o) if touch(o, &g) => other = Bits::joined([o, &g].into_iter()),
                        _ => loose = Some(g),
                    }
                }
                let changed = |bits: Bits, cut| self.changed(neighbour.unwrap_or(first), bits, cut, None);
                let loose = loose.map(|bits| Atom::found(bits, None));
                let border = Some((limit as f64, self.base.at(limit as f64) - 0.5 * self.x_height)).filter(|_| other.is_some() || loose.is_some());
                let own = |cut| self.changed(first, mine.clone(), cut, name);
                let mut with: Vec<Atom> = Vec::new();
                if left {
                    let before = neighbour.and_then(|n| self.atoms.get(n)).and_then(|a| a.cut);
                    with.extend(other.map(|b| changed(b, before)));
                    with.extend(loose);
                    with.push(own(border));
                    self.replace(neighbour.unwrap_or(first), last, with);
                } else {
                    with.push(own(cut));
                    with.extend(loose);
                    with.extend(other.map(|b| changed(b, border)));
                    self.replace(first, neighbour.unwrap_or(last), with);
                }
            }
        }
    }
}

/// A side of a letter's box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}
