//! Puts results of the boolean engine back together at the lowest points of curves.
//!
//! linesweeper sweeps from low `y` to high and works to a tolerance measured across the curves.
//! Where several curves leave one point upwards along the horizontal (two identical ovals at their
//! bottom, a corner on the bottom of an oval), it takes them apart only once they are half the
//! tolerance higher. Along such a curve that height is reached a few thousandths of a unit to
//! several hundredths away from the point, so a result can have
//!
//! - an extra node beside the bottom point on each curve;
//! - a node at the bottom point itself, for a place further along the curve, with the curve bent
//!   to start there: two results that should run along one curve then enclose a sliver;
//! - a contour that passes the bottom point twice.
//!
//! [`Bottoms::repair`] moves such nodes to the bottom point, drops the pieces left between them,
//! and takes the curves that end there from the input again.

use std::collections::{HashMap, HashSet};

use glyphcraft_geom::{BezPath, ParamCurve, ParamCurveNearest, PathSeg, Point};

use crate::MERGE_DISTANCE;
use crate::contour::unit_roots;

/// Farthest from a bottom point, in units, that a result node is moved to it. The bottom of a
/// circle with a radius of 60,000 units is this wide at the height the engine works to.
const MAX_REACH: f64 = 0.5;
/// Height of a row of [`Bottoms::cells`], in units: the inputs' grid.
const ROW: f64 = 1.0 / crate::SNAP;
/// Halvings that find where a curve has risen: 2⁻⁶⁰ of a curve is no length.
const HALVINGS: usize = 60;
/// Curves tried for one piece of a result. More than a few meet at a point only in made-up input.
const MAX_TRIES: usize = 64;

/// A point's exact coordinates, as bits.
type PointKey = (u64, u64);

fn key(p: Point) -> PointKey {
    ((p.x + 0.0).to_bits(), (p.y + 0.0).to_bits())
}

/// A point where input curves end or have their lowest point.
struct Spot {
    point: Point,
    /// An input segment ends here; otherwise it is the lowest point within a curve.
    end: bool,
    /// The curves through it, as indices into [`Bottoms::curves`] with the parameter there.
    curves: Vec<(usize, f64)>,
    /// See [`Bottoms::reach`]; worked out when first needed.
    reach: Option<f64>,
}

/// Where the curves of an operation's input start upwards, or could.
pub(crate) struct Bottoms {
    curves: Vec<PathSeg>,
    spots: Vec<Spot>,
    by_point: HashMap<PointKey, usize>,
    /// The spots by column ([`MAX_REACH`] wide) and row ([`ROW`] high).
    cells: HashMap<(i64, i64), Vec<usize>>,
    /// The ends of all input segments. The engine gives those back exactly.
    ends: HashSet<PointKey>,
    /// How far above a bottom point the engine may still take its curves for one.
    band: f64,
}

/// A piece of a repaired contour.
struct Part {
    seg: PathSeg,
    /// The input curve it was taken from, with the parameters at its ends.
    cut: Option<(usize, f64, f64)>,
    /// The spot at its start, when a node was moved there.
    from: Option<usize>,
}

impl Bottoms {
    /// The bottoms of the prepared input `paths`, for an engine tolerance of `eps`.
    pub fn new(paths: &[&BezPath], eps: f64) -> Self {
        let mut out =
            Self { curves: Vec::new(), spots: Vec::new(), by_point: HashMap::new(), cells: HashMap::new(), ends: HashSet::new(), band: 2.0 * eps };
        for seg in paths.iter().flat_map(|p| p.segments()) {
            out.ends.extend([key(seg.start()), key(seg.end())]);
            let (a, b) = match seg {
                PathSeg::Line(_) => continue,
                PathSeg::Quad(q) => (q.p1.y - q.p0.y, q.p2.y - q.p1.y),
                PathSeg::Cubic(c) => (c.p1.y - c.p0.y, c.p3.y - c.p2.y),
            };
            // y' in power form: its roots are the highest and lowest points within the curve.
            let roots = match seg {
                PathSeg::Cubic(c) => {
                    let middle = c.p2.y - c.p1.y;
                    unit_roots(a - 2.0 * middle + b, 2.0 * (middle - a), a)
                }
                _ => unit_roots(0.0, b - a, a),
            };
            let index = out.curves.len();
            out.curves.push(seg);
            out.add(seg.start(), true, index, 0.0);
            out.add(seg.end(), true, index, 1.0);
            for t in roots {
                let p = seg.eval(t);
                let lowest = [t - 1e-3, t + 1e-3].iter().all(|&u| seg.eval(u).y >= p.y);
                if lowest && p.distance(seg.start()) > MERGE_DISTANCE && p.distance(seg.end()) > MERGE_DISTANCE {
                    out.add(p, false, index, t);
                }
            }
        }
        out
    }

    fn add(&mut self, point: Point, end: bool, curve: usize, t: f64) {
        let spots = &mut self.spots;
        let index = *self.by_point.entry(key(point)).or_insert_with(|| {
            spots.push(Spot { point, end, curves: Vec::new(), reach: None });
            spots.len() - 1
        });
        let Some(spot) = self.spots.get_mut(index) else { return };
        if spot.curves.is_empty() {
            self.cells.entry(cell(point)).or_default().push(index);
        }
        spot.end |= end;
        spot.curves.push((curve, t));
    }

    /// How far from the spot, along the horizontal, a curve that rises from it is still within
    /// [`Bottoms::band`] of its height; 0 when none rises.
    fn reach(&mut self, index: usize) -> f64 {
        let Some(spot) = self.spots.get(index) else { return 0.0 };
        if let Some(known) = spot.reach {
            return known;
        }
        let mut reach = 0.0f64;
        for &(curve, t) in &spot.curves {
            let Some(seg) = self.curves.get(curve) else { continue };
            for end in [0.0, 1.0] {
                if t == end {
                    continue;
                }
                let at = |u: f64| seg.eval(t + (end - t) * u);
                let rise = |u: f64| at(u).y - spot.point.y;
                // The curve is outside the band at `high` and within it at `low`.
                let (mut low, mut high) = (1.0, 1.0);
                for _ in 0..HALVINGS {
                    if rise(low).abs() <= self.band {
                        break;
                    }
                    high = low;
                    low /= 2.0;
                }
                for _ in 0..HALVINGS / 2 {
                    let middle = (low + high) / 2.0;
                    if rise(middle).abs() <= self.band { low = middle } else { high = middle }
                }
                if rise(low) >= 0.0 {
                    reach = reach.max((at(low).x - spot.point.x).abs());
                }
            }
        }
        let reach = reach.min(MAX_REACH);
        if let Some(spot) = self.spots.get_mut(index) {
            spot.reach = Some(reach);
        }
        reach
    }

    /// The nearest spot that a result node at `p` belongs to, at most `most` units away along the
    /// horizontal.
    fn spot_near(&mut self, p: Point, most: f64) -> Option<usize> {
        let (column, row) = cell(p);
        let mut best: Option<(f64, usize)> = None;
        for c in [column.saturating_sub(1), column, column.saturating_add(1)] {
            for r in [row.saturating_sub(1), row, row.saturating_add(1)] {
                for index in self.cells.get(&(c, r)).cloned().unwrap_or_default() {
                    let Some(spot) = self.spots.get(index) else { continue };
                    let (dx, dy) = ((p.x - spot.point.x).abs(), (p.y - spot.point.y).abs());
                    if dy <= self.band && dx <= most && best.is_none_or(|(d, _)| dx < d) && dx <= self.reach(index) + self.band {
                        best = Some((dx, index));
                    }
                }
            }
        }
        best.map(|(_, index)| index)
    }

    /// `path`, one closed contour of the engine's result, with its nodes near bottom points put on
    /// them; `None` when it has none. The result is empty when nothing is left of the contour.
    pub fn repair(&mut self, path: &BezPath) -> Option<BezPath> {
        let segs: Vec<PathSeg> = path.segments().collect();
        let n = segs.len();
        let mut nodes: Vec<(Point, Option<usize>)> = Vec::with_capacity(n);
        let mut moved: HashSet<usize> = HashSet::new();
        for (seg, before) in segs.iter().zip(segs.iter().cycle().skip(n.saturating_sub(1))) {
            let p = seg.start();
            if self.ends.contains(&key(p)) {
                nodes.push((p, self.by_point.get(&key(p)).copied()));
                continue;
            }
            // Between curves only: a line cuts a curve where it does, however near the bottom.
            let line = [seg, before].iter().any(|s| matches!(s, PathSeg::Line(l) if l.p0.distance(l.p1) > MERGE_DISTANCE));
            let spot = self.spot_near(p, if line { MERGE_DISTANCE } else { MAX_REACH });
            moved.extend(spot);
            nodes.push((spot.and_then(|s| self.spots.get(s)).map_or(p, |s| s.point), spot));
        }
        if moved.is_empty() {
            return None;
        }
        let mut parts: Vec<Part> = Vec::with_capacity(n);
        for (seg, (&(a, from), &(b, to))) in segs.iter().zip(nodes.iter().zip(nodes.iter().cycle().skip(1))) {
            let touched = |s: Option<usize>| s.filter(|s| moved.contains(s));
            let (start, end) = (touched(from), touched(to));
            if let Some(spot) = start
                && start == end
                && self.beside(seg, spot)
            {
                continue;
            }
            let cut = if start.is_some() || end.is_some() { self.cut_of(seg, (a, from), (b, to)) } else { None };
            let seg = cut.and_then(|cut| self.piece(cut)).unwrap_or(*seg);
            parts.push(Part { seg: with_ends(seg, a, b), cut, from: start });
        }
        Some(self.joined(parts))
    }

    /// Is `seg` one of the short pieces the engine leaves beside `spot`?
    fn beside(&mut self, seg: &PathSeg, spot: usize) -> bool {
        let reach = 2.0 * self.reach(spot).max(MERGE_DISTANCE);
        let Some(at) = self.spots.get(spot).map(|s| s.point) else { return false };
        let near = |p: Point| (p.x - at.x).abs() <= reach && (p.y - at.y).abs() <= 2.0 * self.band;
        match *seg {
            PathSeg::Line(l) => near(l.p0) && near(l.p1),
            PathSeg::Quad(q) => near(q.p0) && near(q.p1) && near(q.p2),
            PathSeg::Cubic(c) => near(c.p0) && near(c.p1) && near(c.p2) && near(c.p3),
        }
    }

    /// The input curve `seg` is a piece of, with the parameters at `from` and `to`: its ends, with
    /// the spots there.
    fn cut_of(&mut self, seg: &PathSeg, from: (Point, Option<usize>), to: (Point, Option<usize>)) -> Option<(usize, f64, f64)> {
        let reach = [from.1, to.1].into_iter().flatten().map(|s| self.reach(s)).fold(0.0, f64::max);
        let through = |spot: Option<usize>| spot.and_then(|s| self.spots.get(s)).map_or(&[][..], |s| s.curves.as_slice());
        let middle = seg.eval(0.5);
        let mut best: Option<(f64, (usize, f64, f64))> = None;
        // From the end that has a spot, and back.
        for (near, far, turned) in [(from, to, false), (to, from, true)] {
            for &(curve, t) in through(near.1).iter().take(MAX_TRIES) {
                let Some(input) = self.curves.get(curve) else { continue };
                if std::mem::discriminant(input) != std::mem::discriminant(seg) {
                    continue;
                }
                let mut others: Vec<f64> =
                    through(far.1).iter().take(MAX_TRIES).filter(|(c, other)| *c == curve && *other != t).map(|(_, other)| *other).collect();
                if others.is_empty() {
                    let hit = input.nearest(far.0, 1e-9);
                    if hit.distance_sq <= MERGE_DISTANCE * MERGE_DISTANCE && hit.t != t {
                        others.push(hit.t);
                    }
                }
                for other in others {
                    let cut = if turned { (curve, other, t) } else { (curve, t, other) };
                    let Some(piece) = self.piece(cut) else { continue };
                    let off = piece.eval(0.5).distance(middle);
                    // Of curves that lie on one another always the same one, so that results along
                    // them cancel out.
                    if off <= 2.0 * reach + MERGE_DISTANCE && best.is_none_or(|(d, _)| off < d - MERGE_DISTANCE) {
                        best = Some((off, cut));
                    }
                }
            }
        }
        best.map(|(_, cut)| cut)
    }

    /// The part of an input curve between two parameters, in that direction.
    fn piece(&self, (curve, from, to): (usize, f64, f64)) -> Option<PathSeg> {
        let input = self.curves.get(curve)?;
        let (low, high) = if from <= to { (from, to) } else { (to, from) };
        let piece = if low == 0.0 && high == 1.0 { *input } else { input.subsegment(low..high) };
        Some(if from <= to { piece } else { piece.reverse() })
    }

    /// The contour `parts` draw, with two pieces of one curve that meet at its lowest point made
    /// one again.
    fn joined(&self, mut parts: Vec<Part>) -> BezPath {
        let one = |a: &Part, b: &Part| match (a.cut, b.cut, b.from.and_then(|s| self.spots.get(s))) {
            (Some((c, from, at)), Some((d, again, to)), Some(spot)) if !spot.end && c == d && at == again && (at - from) * (to - at) > 0.0 => {
                Some((c, from, to))
            }
            _ => None,
        };
        // Start where nothing is joined, so that no pair lies across the start.
        let first = (0..parts.len()).find(|&i| {
            let before = parts.get(i.checked_sub(1).unwrap_or(parts.len().saturating_sub(1)));
            before.zip(parts.get(i)).is_none_or(|(a, b)| one(a, b).is_none())
        });
        parts.rotate_left(first.unwrap_or(0));
        let mut out: Vec<Part> = Vec::with_capacity(parts.len());
        for part in parts {
            let joined = out.last().and_then(|last| one(last, &part)).and_then(|cut| Some((cut, self.piece(cut)?)));
            if let Some((cut, seg)) = joined
                && let Some(last) = out.last_mut()
            {
                last.seg = with_ends(seg, last.seg.start(), part.seg.end());
                last.cut = Some(cut);
            } else {
                out.push(part);
            }
        }
        let mut path = BezPath::new();
        if let Some(first) = out.first() {
            path.move_to(first.seg.start());
            for part in &out {
                path.push(part.seg.as_path_el());
            }
            path.close_path();
        }
        path
    }
}

/// The column and row of `p` in [`Bottoms::cells`]. Coordinates are at most
/// [`crate::MAX_COORDINATE`], so the numbers fit.
fn cell(p: Point) -> (i64, i64) {
    ((p.x / MAX_REACH).floor() as i64, (p.y / ROW).floor() as i64)
}

/// `seg` from `a` to `b`, with its off-curve points as they are.
fn with_ends(seg: PathSeg, a: Point, b: Point) -> PathSeg {
    match seg {
        PathSeg::Line(mut l) => {
            (l.p0, l.p1) = (a, b);
            PathSeg::Line(l)
        }
        PathSeg::Quad(mut q) => {
            (q.p0, q.p2) = (a, b);
            PathSeg::Quad(q)
        }
        PathSeg::Cubic(mut c) => {
            (c.p0, c.p3) = (a, b);
            PathSeg::Cubic(c)
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;

    fn path(svg: &str) -> BezPath {
        BezPath::from_svg(svg).unwrap()
    }

    /// The lower half of an oval, closed by a line.
    const BOWL: &str = "M0,50 C0,22 22,0 50,0 C78,0 100,22 100,50 Z";
    /// A bowl drawn as one curve, whose lowest point, at (50,0), is within it.
    const ONE_CURVE: &str = "M0,75 C0,-25 100,-25 100,75 Z";

    #[test]
    fn nodes_beside_the_bottom_go_and_the_curves_are_the_input_s() {
        let bowl = path(BOWL);
        let mut bottoms = Bottoms::new(&[&bowl], 1e-6);
        // As the engine returns it: a node on each side of the bottom, the right curve bent.
        let split = path(
            "M0,50 C0,22.0024 21.9962,0.0038 49.9927,0.0000005 C49.9951,0.0000002 49.9976,0 50,0 C50.0024,0 50.0049,0.0000002 50.0073,0.0000005 \
             C78.0092,0.0038 100.0013,22.0024 100,50 L0,50 Z",
        );
        assert_eq!(bottoms.repair(&split), Some(path("M0,50 C0,22 22,0 50,0 C78,0 100,22 100,50 L0,50 Z")));
        // A contour with input nodes only is left alone.
        assert_eq!(bottoms.repair(&bowl), None);
    }

    #[test]
    fn a_curve_split_at_its_lowest_point_is_one_again() {
        let input = path(ONE_CURVE);
        let mut bottoms = Bottoms::new(&[&input], 1e-6);
        let PathSeg::Cubic(c) = input.segments().next().unwrap() else { panic!("a curve") };
        let (left, short, right) = (c.subsegment(0.0..0.499_95), c.subsegment(0.499_95..0.500_05), c.subsegment(0.500_05..1.0));
        let mut split = BezPath::new();
        split.move_to(left.p0);
        for part in [left, short, right] {
            split.curve_to(part.p1, part.p2, part.p3);
        }
        split.line_to(left.p0);
        split.close_path();
        assert_eq!(bottoms.repair(&split), Some(path("M0,75 C0,-25 100,-25 100,75 L0,75 Z")));
    }

    #[test]
    fn a_line_that_cuts_a_curve_near_its_bottom_keeps_the_cut() {
        let bowl = path(BOWL);
        let mut bottoms = Bottoms::new(&[&bowl], 1e-6);
        let cut = path("M50.006,0.0000003 C78,0.0038 100,22.0024 100,50 L50.006,50 Z");
        assert_eq!(bottoms.repair(&cut), None);
    }
}
