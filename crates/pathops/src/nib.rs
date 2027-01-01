//! Nibs: the space an oval nib is round in, and the strokes of a flat one
//! (`docs/spec/03a-edit-view-drawing.md` § 17, *Nibs*).
//!
//! A flat nib is a rectangle that keeps its angle while its middle follows the path; its stroke is the area it covers on the
//! way. While the path's direction stays between two neighbouring sides of the nib, two opposite corners draw the edges of the
//! stroke. So each segment is split where it runs along a side of the nib, and the parts in a row with the same direction
//! make one contour:
//!
//! | Piece of the contour | What it is |
//! |---|---|
//! | One edge | The path, moved by the nib's corner on its right |
//! | The end | Two sides of the nib, over the corner that is ahead |
//! | The other edge | The path back, moved by the corner on its left |
//! | The start | Two sides of the nib, over the corner that is behind |
//!
//! The edges are the path's own curves, so nothing is fitted. A variable font takes the same contours: a source whose path does
//! not take a direction that another takes has a part without length there.
//!
//! Where the stroke has widths of its own at nodes, the nib grows and shrinks ([`swelling`]): each of its sides covers the area
//! between the ways of its two corners.

use glyphcraft_geom::{Affine, BezPath, CubicBez, ParamCurve, Point, Vec2};

use crate::contour::unit_roots;
use crate::stroke::{STROKE_TOLERANCE, StrokeStyle, Subpath, degenerate, oriented, path_of, straighten};
use crate::stroke_redraw::without_slivers;
use crate::stroker::{Bez, tangent, unit};
use crate::{MAX_SEGMENTS, PathOpError, union};

/// A split nearer than this to an end of its curve, in the curve's parameter, is left out.
const AT_END: f64 = 2e-3;
/// A direction this near to a side of the nib, as the sine of the angle between them, runs along it.
const ALONG: f64 = 1e-9;
/// Every direction: the mark of a part without length.
const ANY: u8 = 0b1111;
/// Deepest halving of a stretch whose width does not change evenly.
const MAX_DEPTH: u32 = 6;
/// Step of the numeric derivative of a width, in curve parameter.
const DERIV_STEP: f64 = 1e-4;

/// The end of the pen a stroke is drawn with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tip {
    /// An ellipse. While it is level, a stroke with widths of its own at nodes has a round pen instead.
    #[default]
    Plain,
    /// An ellipse, also in a stroke with widths of its own at nodes.
    Oval,
    /// A rectangle. It makes ends and corners itself and lies on the path: position, joins and caps don't count.
    Flat,
}

/// The sine and cosine of `degrees`, exact for quarter turns.
fn sin_cos(degrees: f64) -> (f64, f64) {
    let angle = degrees.rem_euclid(360.0);
    if angle == 0.0 {
        (0.0, 1.0)
    } else if angle == 90.0 {
        (1.0, 0.0)
    } else if angle == 180.0 {
        (0.0, -1.0)
    } else if angle == 270.0 {
        (-1.0, 0.0)
    } else {
        angle.to_radians().sin_cos()
    }
}

/// The space an oval nib is a round pen in: turned so that the nib is level, and squeezed along its longer side.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Frame {
    pub into: Affine,
    pub back: Affine,
    /// Of the round pen.
    pub diameter: f64,
    /// The shorter side of the nib by the longer one.
    pub squeeze: f64,
    /// The directions the page's level and upright lines have there.
    pub axes: [Vec2; 2],
}

impl Frame {
    /// The page itself, with a round pen.
    fn page(diameter: f64) -> Self {
        Self { into: Affine::IDENTITY, back: Affine::IDENTITY, diameter, squeeze: 1.0, axes: [Vec2::new(1.0, 0.0), Vec2::new(0.0, 1.0)] }
    }
}

impl StrokeStyle {
    pub(crate) fn frame(&self) -> Frame {
        let page = Frame::page(self.width);
        let level = if self.width >= self.height {
            let s = self.height / self.width;
            Frame {
                into: Affine::scale_non_uniform(s, 1.0),
                back: Affine::scale_non_uniform(1.0 / s, 1.0),
                diameter: self.height,
                squeeze: s,
                ..page
            }
        } else {
            let s = self.width / self.height;
            Frame { into: Affine::scale_non_uniform(1.0, s), back: Affine::scale_non_uniform(1.0, 1.0 / s), squeeze: s, ..page }
        };
        if self.angle == 0.0 {
            return level;
        }
        let (sin, cos) = sin_cos(self.angle);
        let into = level.into * Affine::new([cos, -sin, sin, cos, 0.0, 0.0]);
        let [a, b, c, d, ..] = into.as_coeffs();
        let [x, y] = page.axes;
        let axes = [unit(Vec2::new(a, b)).unwrap_or(x), unit(Vec2::new(c, d)).unwrap_or(y)];
        Frame { into, back: Affine::new([cos, sin, -sin, cos, 0.0, 0.0]) * level.back, axes, ..level }
    }

    /// Whether the pen is round in a stroke with widths of its own at nodes, whatever the height.
    pub(crate) fn is_round_with_widths(&self) -> bool {
        self.angle == 0.0 && self.tip == Tip::Plain
    }

    /// [`StrokeStyle::frame`] for a stroke with widths of its own at nodes, which can have a round pen.
    pub(crate) fn frame_of_widths(&self) -> Frame {
        if self.is_round_with_widths() { Frame::page(self.width) } else { self.frame() }
    }
}

/// A flat nib by its sides and its corners from the middle, counter-clockwise: behind and below, ahead and below, ahead and
/// above, behind and above, along and across the nib.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FlatNib {
    along: Vec2,
    across: Vec2,
    corners: [Vec2; 4],
}

impl FlatNib {
    pub(crate) fn new(style: &StrokeStyle) -> Self {
        let (sin, cos) = sin_cos(style.angle);
        let (along, across) = (Vec2::new(cos, sin), Vec2::new(-sin, cos));
        let (u, v) = (along * (style.width / 2.0), across * (style.height / 2.0));
        Self { along, across, corners: [-u - v, u - v, u + v, v - u] }
    }

    fn corner(&self, i: usize) -> Vec2 {
        self.corners.get(i % 4).copied().unwrap_or(Vec2::ZERO)
    }

    /// The corners of the nib at `p`, `size` times as large.
    pub(crate) fn at(&self, p: Point, size: f64) -> [Point; 4] {
        self.corners.map(|c| p + c * size)
    }

    /// Where `seg` runs along a side of the nib, from its start to its end, both included.
    pub(crate) fn splits(&self, seg: &Bez) -> Vec<f64> {
        let mut at = vec![0.0];
        if let Bez::Cubic(c) = seg {
            let mut roots = [self.along, self.across].map(|side| roots_along(c, side)).concat();
            roots.retain(|t| (AT_END..=1.0 - AT_END).contains(t));
            roots.sort_by(f64::total_cmp);
            roots.dedup_by(|a, b| *a - *b < AT_END);
            at.extend(roots);
        }
        at.push(1.0);
        at
    }

    /// The parts of `seg` in order, each with the directions it has: bit 0 for along and across, then counter-clockwise by quarter
    /// turns. One that runs along a side has two.
    fn parts(&self, seg: &Bez) -> Vec<Part> {
        if degenerate(seg) {
            return vec![Part { from: 0.0, to: 1.0, mask: ANY }];
        }
        let mut out = Vec::new();
        for w in self.splits(seg).windows(2) {
            let &[from, to] = w else { continue };
            let direction = match seg {
                Bez::Line(a, b) => unit(*b - *a),
                Bez::Cubic(c) => tangent(c, 0.5 * (from + to)),
            };
            let Some(t) = direction else { continue };
            let (x, y) = (t.dot(self.along), t.dot(self.across));
            let fits = [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)].map(|(i, j)| x * i >= -ALONG && y * j >= -ALONG);
            let mask = fits.iter().enumerate().fold(0, |mask, (q, fits)| if *fits { mask | (1 << q) } else { mask });
            out.push(Part { from, to, mask });
        }
        out
    }
}

/// Where `c` runs in direction `side`.
fn roots_along(c: &CubicBez, side: Vec2) -> Vec<f64> {
    let [d0, d1, d2] = [c.p1 - c.p0, c.p2 - c.p1, c.p3 - c.p2].map(|d| d.cross(side));
    // Along the side all the way: nothing to split.
    let size = [c.p1 - c.p0, c.p2 - c.p1, c.p3 - c.p2].iter().map(|d| d.hypot()).fold(0.0, f64::max);
    if [d0, d1, d2].iter().all(|d| d.abs() <= ALONG * size) {
        return Vec::new();
    }
    unit_roots(d0 - 2.0 * d1 + d2, 2.0 * (d1 - d0), d0)
}

/// A part of a segment whose direction stays between two neighbouring sides of the nib.
#[derive(Clone, Copy, Debug)]
struct Part {
    from: f64,
    to: f64,
    mask: u8,
}

/// The same part in every source: the directions they share, and its range, `None` in a source that does not take the direction.
struct Row {
    mask: u8,
    ranges: Vec<Option<(f64, f64)>>,
}

/// The parts of one segment in the sources `lists`, in one order that has those of each source in theirs.
fn rows(lists: &[Vec<Part>]) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    for (k, list) in lists.iter().enumerate() {
        rows = with_source(rows, k, list);
    }
    rows
}

/// `rows` of `k` sources with the parts of one more: as many go with a row as can, the others get a row of their own.
fn with_source(rows: Vec<Row>, k: usize, list: &[Part]) -> Vec<Row> {
    let columns = list.len() + 1;
    // How many pairs the rows from `i` on and the parts from `j` on make.
    let mut pairs = vec![0usize; (rows.len() + 1) * columns];
    let get = |pairs: &[usize], i: usize, j: usize| pairs.get(i * columns + j).copied().unwrap_or(0);
    for (i, row) in rows.iter().enumerate().rev() {
        for (j, part) in list.iter().enumerate().rev() {
            let both = if row.mask & part.mask != 0 { 1 + get(&pairs, i + 1, j + 1) } else { 0 };
            let best = both.max(get(&pairs, i + 1, j)).max(get(&pairs, i, j + 1));
            if let Some(slot) = pairs.get_mut(i * columns + j) {
                *slot = best;
            }
        }
    }
    let mut out = Vec::with_capacity(rows.len() + list.len());
    let (mut i, mut j) = (0, 0);
    let mut rows = rows.into_iter().peekable();
    loop {
        match (rows.peek(), list.get(j)) {
            (Some(row), Some(part)) if row.mask & part.mask != 0 && get(&pairs, i, j) == 1 + get(&pairs, i + 1, j + 1) => {
                let Some(mut row) = rows.next() else { break };
                row.mask &= part.mask;
                row.ranges.push(Some((part.from, part.to)));
                out.push(row);
                (i, j) = (i + 1, j + 1);
            }
            (Some(_), part) if part.is_none() || get(&pairs, i + 1, j) >= get(&pairs, i, j + 1) => {
                let Some(mut row) = rows.next() else { break };
                row.ranges.push(None);
                out.push(row);
                i += 1;
            }
            (_, Some(part)) => {
                let mut ranges = vec![None; k];
                ranges.push(Some((part.from, part.to)));
                out.push(Row { mask: part.mask, ranges });
                j += 1;
            }
            (_, None) => break,
        }
    }
    out
}

/// One contour of a stroke, as each source draws it.
type Contour = Vec<Vec<Bez>>;

/// The contours that flat nibs draw along `paths`, the same path as each source has it, each with its nib. They are wound
/// counter-clockwise and overlap; each ends with a segment that returns to its start.
pub(crate) fn sweep(paths: &[Vec<Bez>], nibs: &[FlatNib]) -> Vec<Contour> {
    let count = paths.iter().map(Vec::len).min().unwrap_or(0);
    let mut out = Vec::new();
    // The parts of the contour being made, each with its piece in every source, and the directions all of them share.
    let mut chain: Vec<Vec<Bez>> = Vec::new();
    let mut shared = ANY;
    for i in 0..count {
        let here: Vec<Bez> = paths.iter().filter_map(|p| p.get(i).copied()).collect();
        let lists: Vec<Vec<Part>> = here.iter().zip(nibs).map(|(seg, nib)| nib.parts(seg)).collect();
        let straight = here.iter().all(|seg| seg.is_line() || degenerate(seg));
        // How far each source has come on the segment.
        let mut at = vec![0.0; here.len()];
        for row in rows(&lists) {
            let pieces = here.iter().zip(&row.ranges).zip(&mut at).map(|((seg, range), at)| {
                let (from, to) = range.unwrap_or((*at, *at));
                *at = to;
                piece(seg, from, to, straight)
            });
            let pieces: Vec<Bez> = pieces.collect();
            if shared & row.mask == 0 {
                out.extend(contour(&std::mem::take(&mut chain), shared, nibs));
                shared = ANY;
            }
            shared &= row.mask;
            chain.push(pieces);
        }
    }
    out.extend(contour(&chain, shared, nibs));
    out
}

fn piece(seg: &Bez, from: f64, to: f64, straight: bool) -> Bez {
    let whole = from == 0.0 && to == 1.0;
    match *seg {
        Bez::Line(a, b) => {
            let (a, b) = if whole { (a, b) } else { (a.lerp(b, from), a.lerp(b, to)) };
            if straight { Bez::Line(a, b) } else { Bez::Cubic(CubicBez::new(a, a.lerp(b, 1.0 / 3.0), a.lerp(b, 2.0 / 3.0), b)) }
        }
        Bez::Cubic(c) if straight => Bez::Line(c.eval(from), c.eval(to)),
        Bez::Cubic(c) => Bez::Cubic(if whole { c } else { c.subsegment(from..to) }),
    }
}

fn moved(b: &Bez, by: Vec2) -> Bez {
    match *b {
        Bez::Line(p, q) => Bez::Line(p + by, q + by),
        Bez::Cubic(c) => Bez::Cubic(CubicBez::new(c.p0 + by, c.p1 + by, c.p2 + by, c.p3 + by)),
    }
}

/// The contour of the parts `chain`, all of which have a direction in `shared`.
fn contour(chain: &[Vec<Bez>], shared: u8, nibs: &[FlatNib]) -> Option<Contour> {
    if chain.is_empty() {
        return None;
    }
    let behind = shared.trailing_zeros() as usize;
    let of = |(k, nib): (usize, &FlatNib)| {
        let [back, right, front, left] = [0, 1, 2, 3].map(|i| nib.corner(behind + i));
        let mut way: Vec<Bez> = chain.iter().filter_map(|pieces| pieces.get(k).copied()).collect();
        // What a part's arithmetic gave differs in the last digit from where the next one starts.
        let mut last: Option<Point> = None;
        for piece in &mut way {
            if let Some(last) = last {
                piece.set_start(last);
            }
            last = Some(piece.end());
        }
        let (Some(start), Some(end)) = (way.first().map(Bez::start), last) else { return Vec::new() };
        let mut out: Vec<Bez> = way.iter().map(|b| moved(b, right)).collect();
        out.extend([Bez::Line(end + right, end + front), Bez::Line(end + front, end + left)]);
        out.extend(way.iter().rev().map(|b| moved(&b.reversed(), left)));
        out.extend([Bez::Line(start + left, start + back), Bez::Line(start + back, start + right)]);
        out
    };
    Some(nibs.iter().enumerate().map(of).collect())
}

/// A closed path of `pieces`, where lines that go on in one direction are one line.
fn closed(pieces: &[Bez]) -> BezPath {
    let mut joined: Vec<Bez> = Vec::with_capacity(pieces.len());
    for piece in pieces {
        if let (Some(Bez::Line(a, b)), Bez::Line(_, c)) = (joined.last_mut(), piece)
            && let (Some(s), Some(t)) = (unit(*b - *a), unit(*c - *b))
            && s.cross(t).abs() <= ALONG
            && s.dot(t) > 0.0
        {
            *b = *c;
        } else if !degenerate(piece) {
            joined.push(*piece);
        }
    }
    let mut path = BezPath::new();
    if let Some(first) = joined.first() {
        path.move_to(first.start());
        joined.iter().for_each(|b| b.push_to(&mut path));
        path.close_path();
    }
    path
}

/// The outline of `subpaths` stroked with the flat nib of `style`.
pub(crate) fn flat_outline(subpaths: &[Subpath], style: &StrokeStyle) -> Result<Vec<BezPath>, PathOpError> {
    let nib = FlatNib::new(style);
    let mut pieces = Vec::new();
    let mut count = 0usize;
    for sub in subpaths {
        let segs: Vec<Bez> = sub.segs.iter().flat_map(|s| straighten(*s, STROKE_TOLERANCE)).filter(|s| !degenerate(s)).collect();
        for part in sweep(&[segs], &[nib]).iter().flatten() {
            count += part.len();
            if count > MAX_SEGMENTS {
                return Err(PathOpError::TooManySegments(count));
            }
            pieces.push(closed(part));
        }
        if sub.closed && style.fill {
            pieces.push(path_of(sub.start, &sub.segs, true));
        }
    }
    let pieces: Vec<BezPath> = pieces.into_iter().filter_map(oriented).collect();
    if pieces.is_empty() {
        return Ok(Vec::new());
    }
    Ok(without_slivers(union(&pieces)?, style.width.min(style.height)))
}

/// What a flat nib covers along `c` while it is `size` times as large as its stroke says, `size` by the curve's parameter: the nib
/// at the start, and the area each of its sides covers from there.
pub(crate) fn swelling(c: &CubicBez, size: &dyn Fn(f64) -> f64, nib: &FlatNib, budget: &mut usize) -> Result<Vec<BezPath>, PathOpError> {
    let mut out = vec![closed(&ring(nib.at(c.p0, size(0.0))))];
    let reach = nib.corner(0).hypot().max(nib.corner(1).hypot());
    let rate = |t: f64| {
        let (a, b) = ((t - DERIV_STEP).max(0.0), (t + DERIV_STEP).min(1.0));
        (size(b) - size(a)) / (b - a)
    };
    // Stretches still to do, last first, so that they come in order.
    let mut stack = vec![(0.0, 1.0, 0u32)];
    while let Some((from, to, depth)) = stack.pop() {
        let third = (to - from) / 3.0;
        let (s0, s3) = (size(from), size(to));
        let sizes = [s0, s0 + rate(from) * third, s3 - rate(to) * third, s3];
        let drawn = CubicBez::new((sizes[0], 0.0), (sizes[1], 0.0), (sizes[2], 0.0), (sizes[3], 0.0));
        let off = [0.25, 0.5, 0.75].iter().map(|&u| (drawn.eval(u).x - size(from + u * (to - from))).abs() * reach).fold(0.0, f64::max);
        if depth < MAX_DEPTH && !(off <= STROKE_TOLERANCE) {
            let middle = 0.5 * (from + to);
            stack.push((middle, to, depth + 1));
            stack.push((from, middle, depth + 1));
            continue;
        }
        let part = if depth == 0 { *c } else { c.subsegment(from..to) };
        let way = |corner: Vec2| {
            let [a, b, c, d] = sizes.map(|s| corner * s);
            CubicBez::new(part.p0 + a, part.p1 + b, part.p2 + c, part.p3 + d)
        };
        for i in 0..4 {
            let (one, other) = (nib.corner(i), nib.corner(i + 1));
            // A side moves one way between these, however much it grows.
            let mut at = vec![0.0];
            at.extend(roots_along(&way(one), other - one));
            at.push(1.0);
            for w in at.windows(2) {
                let &[a, b] = w else { continue };
                *budget = budget.checked_sub(4).ok_or(PathOpError::TooManySegments(MAX_SEGMENTS + 1))?;
                let (near, far) = (way(one).subsegment(a..b), way(other).subsegment(a..b));
                let mut p = BezPath::new();
                p.move_to(near.p0);
                p.curve_to(near.p1, near.p2, near.p3);
                p.line_to(far.p3);
                p.curve_to(far.p2, far.p1, far.p0);
                p.close_path();
                out.push(p);
            }
        }
    }
    Ok(out)
}

fn ring([a, b, c, d]: [Point; 4]) -> [Bez; 4] {
    [Bez::Line(a, b), Bez::Line(b, c), Bez::Line(c, d), Bez::Line(d, a)]
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use crate::stroke::{Cap, stroke_outline};
    use crate::{StrokeSource, coverage_difference, stroke_outlines_compatible};
    use glyphcraft_geom::{PathEl, Shape as _};

    fn path(svg: &str) -> BezPath {
        BezPath::from_svg(svg).unwrap()
    }

    fn nib(angle: f64, tip: Tip) -> StrokeStyle {
        StrokeStyle { height: 24.0, angle, tip, ..StrokeStyle::new(100.0) }
    }

    /// How wide the stroke of a line is, measured across it at its middle.
    fn across(line: &str, style: &StrokeStyle) -> f64 {
        let (path, out) = (path(line), stroke_outline(&path(line), style).unwrap());
        let seg = path.segments().next().unwrap();
        let (a, b) = (seg.eval(0.0), seg.eval(1.0));
        let (middle, normal) = (a.midpoint(b), (b - a).normalize());
        let normal = Vec2::new(-normal.y, normal.x);
        let inside = |d: f64| out.iter().map(|p| p.winding(middle + normal * d)).sum::<i32>() != 0;
        let edge = |side: f64| {
            let (mut lo, mut hi) = (0.0, 200.0);
            for _ in 0..50 {
                let d = 0.5 * (lo + hi);
                if inside(side * d) { lo = d } else { hi = d }
            }
            lo
        };
        edge(1.0) + edge(-1.0)
    }

    #[test]
    fn lines_under_a_turned_nib_have_the_widths_of_the_nib_in_their_direction() {
        let (sin, cos) = 30f64.to_radians().sin_cos();
        let oval = |a: f64, b: f64| 2.0 * (50.0 * a).hypot(12.0 * b);
        let flat = |a: f64, b: f64| 100.0 * a + 24.0 * b;
        for (line, a, b) in [("M0,0 L0,700", cos, sin), ("M0,0 L700,0", sin, cos)] {
            let got = [across(line, &nib(30.0, Tip::Oval)), across(line, &nib(30.0, Tip::Flat))];
            assert!((got[0] - oval(a, b)).abs() < 0.1 && (got[1] - flat(a, b)).abs() < 1e-3, "{line}: {got:?}");
        }
    }

    #[test]
    fn a_level_oval_nib_gives_the_plain_stroke_of_a_width_and_a_height() {
        for (line, want) in [("M0,0 L0,700", [-50.0, 0.0, 50.0, 700.0]), ("M0,0 L700,0", [0.0, -12.0, 700.0, 12.0])] {
            let out = stroke_outline(&path(line), &nib(0.0, Tip::Oval)).unwrap();
            let nodes = out.iter().flat_map(|p| p.elements()).filter(|e| !matches!(e, PathEl::ClosePath)).count();
            let b = out.iter().map(|p| p.bounding_box()).reduce(|a, b| a.union(b)).unwrap();
            assert!(nodes <= 5 && [b.x0, b.y0, b.x1, b.y1].iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-9), "{line}: {nodes} {b:?}");
        }
    }

    #[test]
    fn a_nib_turned_by_a_quarter_is_the_level_one_with_its_sides_exchanged() {
        let p = path("M0,0 C0,200 300,200 300,0 L400,150");
        for cap in Cap::ALL {
            let style = |width, height, angle| StrokeStyle { height, angle, cap_start: cap, cap_end: cap, ..StrokeStyle::new(width) };
            let (turned, level) = (stroke_outline(&p, &style(60.0, 20.0, 90.0)).unwrap(), stroke_outline(&p, &style(20.0, 60.0, 0.0)).unwrap());
            let d = coverage_difference(&turned, &level).unwrap();
            assert!(d.within(0.5, 0.002), "{cap:?}: {d:?}");
        }
    }

    /// A ring, a corner, and a line along a side of the nib.
    const PATHS: [(&str, &str); 3] = [
        (
            "M300,0 C460,0 560,110 560,250 C560,390 460,500 300,500 C140,500 40,390 40,250 C40,110 140,0 300,0 Z",
            "M300,-10 C480,-10 600,90 600,250 C600,410 480,510 300,510 C120,510 0,410 0,250 C0,90 120,-10 300,-10 Z",
        ),
        (
            "M0,0 L0,500 L10,380 C60,470 130,510 210,510 C300,510 350,450 350,340 L350,0",
            "M0,0 L0,500 L20,360 C80,450 150,500 240,520 C330,520 400,440 400,330 L420,0",
        ),
        ("M0,0 L400,0 L500,100", "M0,0 L400,40 L480,150"),
    ];

    #[test]
    fn a_flat_nib_covers_every_place_it_passes_and_no_other() {
        for (svg, _) in PATHS {
            let p = path(svg);
            for angle in [0.0, 30.0, 90.0, -45.0] {
                let style = nib(angle, Tip::Flat);
                let out = stroke_outline(&p, &style).unwrap();
                let covered = |q: Point| out.iter().map(|p| p.winding(q)).sum::<i32>() != 0;
                let shape = FlatNib::new(&style);
                let places: Vec<Point> = p.segments().flat_map(|s| (0..=200).map(move |i| s.eval(f64::from(i) / 200.0))).collect();
                for q in &places {
                    assert!(shape.at(*q, 0.99).into_iter().all(covered), "{svg} {angle}: the nib at {q:?}");
                }
                let far = |q: Point| places.iter().all(|p| (q - *p).dot(shape.along).abs() > 52.0 || (q - *p).dot(shape.across).abs() > 14.0);
                for q in (-10..60).flat_map(|x| (-10..60).map(move |y| Point::new(f64::from(x) * 11.0, f64::from(y) * 11.0))).filter(|q| far(*q)) {
                    assert!(!covered(q), "{svg} {angle}: {q:?}");
                }
            }
        }
    }

    #[test]
    fn masters_with_other_nibs_keep_the_same_nodes() {
        let kinds =
            |out: &[BezPath]| -> Vec<Vec<_>> { out.iter().map(|p| p.elements().iter().map(std::mem::discriminant::<PathEl>).collect()).collect() };
        for (a, b) in PATHS {
            let (a, b) = (path(a), path(b));
            for tip in [Tip::Oval, Tip::Flat] {
                let styles = [nib(20.0, tip), StrokeStyle { width: 160.0, height: 50.0, ..nib(40.0, tip) }];
                let sources = [&a, &b].into_iter().zip(styles).map(|(path, style)| StrokeSource { path, style, widths: &[], spans: &[] });
                let out = stroke_outlines_compatible(&sources.collect::<Vec<_>>()).unwrap();
                assert_eq!(kinds(&out[0]), kinds(&out[1]), "{tip:?}");
                for ((out, path), style) in out.iter().zip([&a, &b]).zip(&styles) {
                    assert!(out.iter().all(|p| p.area() > -1e-6), "{tip:?}: a clockwise piece");
                    let d = coverage_difference(&union(out).unwrap(), &stroke_outline(path, style).unwrap()).unwrap();
                    assert!(d.within(0.5, 0.005), "{tip:?}: {d:?}");
                }
            }
        }
    }
}
