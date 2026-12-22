//! Puts results of the boolean engine back together at the lowest points of curves.
//!
//! linesweeper sweeps from low `y` to high and works to a tolerance measured across the curves.
//! Where several curves leave one point upwards along the horizontal (two identical ovals at their
//! bottom, a corner on the bottom of an oval), it takes them apart only once they are half the
//! tolerance higher. Along such a curve that height is reached some way from the point: a
//! hundredth of a unit where the curve has a radius of 100 units, a tenth at 10,000. So a result
//! can have
//!
//! - an extra node beside the bottom point on each curve;
//! - a node at the bottom point itself, for a place further along the curve, with the curve bent
//!   to start there: two results that should run along one curve then enclose a sliver;
//! - a contour that passes the bottom point twice.
//!
//! # The rule
//!
//! A spot is an end of an input curve or the lowest point within one. A node is *beside* it when it
//! is within the tolerance band of its height and no farther away than a curve that rises from the
//! spot is when it leaves the band. [`Bottoms::repair`] looks at each run of nodes beside a spot:
//!
//! - A node stays when an input segment ends there, or when one of its two neighbouring pieces does
//!   not lie on an input segment through the spot: something else crosses there. Pieces of at most
//!   [`MERGE_DISTANCE`] are skipped to find the neighbours, as the engine can return a crossing
//!   twice. Of the pieces between two nodes of a run only lines are tested: a curve that short lies
//!   along any curve through the spot.
//! - Every other node is the engine's own and goes. When no node of the run stays, the spot itself
//!   takes their place. Otherwise the curve that enters or leaves the run is drawn to the first
//!   node that stays, if that lies on it.
//! - A curve whose end changed is taken from the input again, when the input has a piece between
//!   the two ends that runs where the engine's does.
//! - A curve that then ends where it starts and lies flat beside the spots, there and back, goes.
//!   Its off-curve points can reach from one spot to the next where two lowest points are
//!   hundredths of a unit apart.
//!
//! A repaired contour whose area or bounds differ from the engine's by more than nodes moved along
//! such a distance explain is not used: the engine's stands, whatever went wrong.

use std::collections::{HashMap, HashSet};

use glyphcraft_geom::{BezPath, Line, ParamCurve, ParamCurveNearest, PathSeg, Point, Shape};

use crate::MERGE_DISTANCE;
use crate::contour::unit_roots;

/// Farthest from a spot, in units, that a node is beside it. The engine's own nodes are this far
/// from the bottom of a curve with a radius of 10,000 units, ten times the em of most fonts.
const MAX_REACH: f64 = 0.1;
/// Height of a row of [`Bottoms::cells`], in units: the inputs' grid.
const ROW: f64 = 1.0 / crate::SNAP;
/// Halvings that find where a curve leaves the band, to the precision of its parameter.
const HALVINGS: usize = 60;
/// Curves looked at per spot. More than a few meet at a point only in made-up input.
const MAX_CURVES: usize = 64;
/// Spots kept per cell and tried per node: with more, some nodes stay as the engine made them.
const MAX_SPOTS: usize = 8;
/// Stretches of a curve searched for a point one by one, so that each pass of the curve by the
/// point is found, and the most passes tried.
const STRETCHES: usize = 16;
const MAX_PASSES: usize = 8;
/// Nodes looked at on each side of a node beside a spot. The engine makes at most a few.
const MAX_RUN: usize = 64;

/// A point's exact coordinates, as bits.
type PointKey = (u64, u64);

fn key(p: Point) -> PointKey {
    ((p.x + 0.0).to_bits(), (p.y + 0.0).to_bits())
}

struct Spot {
    point: Point,
    /// An input segment ends here; otherwise it is the lowest point within a curve.
    end: bool,
    /// The curves through it, as indices into [`Bottoms::curves`] with the parameter there.
    curves: Vec<(usize, f64)>,
    /// How far a node beside it can be; see [`Bottoms::new`].
    reach: f64,
}

/// The spots of an operation's input.
pub(crate) struct Bottoms {
    curves: Vec<PathSeg>,
    spots: Vec<Spot>,
    by_point: HashMap<PointKey, usize>,
    /// The spots from which a curve rises along the horizontal, by column ([`MAX_REACH`] wide) and
    /// row ([`ROW`] high).
    cells: HashMap<(i64, i64), Vec<usize>>,
    /// The ends of all input segments. The engine gives those back exactly.
    ends: HashSet<PointKey>,
    /// How far from a spot's height a node beside it can be.
    band: f64,
}

/// A piece of the contour under repair with the node it starts at.
struct Step {
    seg: PathSeg,
    /// Where it starts, and the spot there.
    start: Point,
    spot: Option<usize>,
    /// An input segment ends at the start.
    fixed: bool,
    /// The node was part of a run already.
    done: bool,
    dropped: bool,
    /// The input curve to take the piece from, when one of its ends changed.
    curve: Option<usize>,
}

/// A piece of the repaired contour.
struct Part {
    seg: PathSeg,
    /// The input curve it was taken from, with the parameters at its ends.
    cut: Option<(usize, f64, f64)>,
    /// The spot at its start.
    from: Option<usize>,
}

/// What a piece that enters or leaves a run lies on.
#[derive(Clone, Copy)]
enum Along {
    /// A line through the spot.
    Line,
    /// An input curve through the spot.
    Curve(usize),
}

/// What [`Bottoms::mend`] did to a run.
enum Mended {
    No,
    Yes,
    /// The run is the whole contour, which is one point.
    Gone,
}

impl Bottoms {
    /// The spots of the prepared input `paths`, for an engine tolerance of `eps`.
    ///
    /// The band is twice the tolerance: four times the height of the engine's nodes, because in
    /// input that was turned for a retry the lowest points are elsewhere.
    pub fn new(paths: &[&BezPath], eps: f64) -> Self {
        let mut out =
            Self { curves: Vec::new(), spots: Vec::new(), by_point: HashMap::new(), cells: HashMap::new(), ends: HashSet::new(), band: 2.0 * eps };
        for seg in paths.iter().flat_map(|p| p.segments()) {
            out.ends.extend([key(seg.start()), key(seg.end())]);
            if matches!(seg, PathSeg::Line(_)) {
                continue;
            }
            let index = out.curves.len();
            out.curves.push(seg);
            let level = level_points(&seg);
            out.add(&seg, index, 0.0, true, &level);
            out.add(&seg, index, 1.0, true, &level);
            for &t in &level {
                let p = seg.eval(t);
                let lowest = [t - 1e-3, t + 1e-3].iter().all(|&u| seg.eval(u).y >= p.y);
                if lowest && p.distance(seg.start()) > MERGE_DISTANCE && p.distance(seg.end()) > MERGE_DISTANCE {
                    out.add(&seg, index, t, false, &level);
                }
            }
        }
        for (index, spot) in out.spots.iter().enumerate() {
            // Nodes nearer than this are merged with the spot anyway.
            if spot.reach > MERGE_DISTANCE {
                let cell = out.cells.entry(cell(spot.point)).or_default();
                if cell.len() < MAX_SPOTS {
                    cell.push(index);
                }
            }
        }
        out
    }

    /// Adds the point of `seg`, curve `index`, at `t` as a spot.
    fn add(&mut self, seg: &PathSeg, index: usize, t: f64, end: bool, level: &[f64]) {
        let point = match t {
            0.0 => seg.start(),
            1.0 => seg.end(),
            _ => seg.eval(t),
        };
        let reach = [0.0, 1.0].into_iter().filter(|&to| to != t).map(|to| rises(seg, t, to, level, point, self.band)).fold(0.0, f64::max);
        let spots = &mut self.spots;
        let at = *self.by_point.entry(key(point)).or_insert_with(|| {
            spots.push(Spot { point, end, curves: Vec::new(), reach: 0.0 });
            spots.len() - 1
        });
        let Some(spot) = self.spots.get_mut(at) else { return };
        spot.end |= end;
        spot.reach = spot.reach.max(reach.min(MAX_REACH));
        spot.curves.push((index, t));
    }

    fn is_beside(&self, p: Point, spot: &Spot) -> bool {
        (p.x - spot.point.x).abs() <= spot.reach + self.band && (p.y - spot.point.y).abs() <= self.band
    }

    /// Is all of `seg` beside `spot`?
    fn is_within(&self, seg: &PathSeg, spot: &Spot) -> bool {
        every_point(seg, |p| self.is_beside(p, spot))
    }

    /// Is all of `seg` beside the spots `near`, or between two of them? No higher or lower than they
    /// are, that is, and no farther to a side than a node beside one of them can be.
    fn is_among(&self, seg: &PathSeg, near: &[usize]) -> bool {
        let spots = || near.iter().filter_map(|&s| self.spots.get(s));
        let left = spots().map(|s| s.point.x - s.reach).fold(f64::INFINITY, f64::min) - self.band;
        let right = spots().map(|s| s.point.x + s.reach).fold(f64::NEG_INFINITY, f64::max) + self.band;
        let low = spots().map(|s| s.point.y).fold(f64::INFINITY, f64::min) - self.band;
        let high = spots().map(|s| s.point.y).fold(f64::NEG_INFINITY, f64::max) + self.band;
        every_point(seg, |p| (left..=right).contains(&p.x) && (low..=high).contains(&p.y))
    }

    /// The spots `p` is beside, the nearest first.
    fn spots_beside(&self, p: Point) -> Vec<usize> {
        let (column, row) = cell(p);
        let mut found: Vec<(f64, usize)> = Vec::new();
        for c in [column.saturating_sub(1), column, column.saturating_add(1)] {
            for r in [row.saturating_sub(1), row, row.saturating_add(1)] {
                for &index in self.cells.get(&(c, r)).map_or(&[][..], Vec::as_slice) {
                    if let Some(spot) = self.spots.get(index).filter(|s| self.is_beside(p, s)) {
                        found.push(((p.x - spot.point.x).abs(), index));
                    }
                }
            }
        }
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        found.truncate(MAX_SPOTS);
        found.into_iter().map(|(_, index)| index).collect()
    }

    /// `path`, one closed contour of the engine's result, repaired by the rule of this module;
    /// `None` when nothing changes. The result is empty when the contour is one point.
    pub fn repair(&self, path: &BezPath) -> Option<BezPath> {
        let mut steps: Vec<Step> = path
            .segments()
            .map(|seg| {
                let start = seg.start();
                let fixed = self.ends.contains(&key(start));
                let spot = if fixed { self.by_point.get(&key(start)).copied() } else { None };
                Step { seg, start, spot, fixed, done: false, dropped: false, curve: None }
            })
            .collect();
        // How far a point may have moved.
        let mut most = 0.0f64;
        for i in 0..steps.len() {
            let Some(p) = steps.get(i).filter(|s| !s.fixed && !s.done).map(|s| s.seg.start()) else { continue };
            for spot in self.spots_beside(p) {
                match self.mend(&mut steps, i, spot) {
                    Mended::Gone => return Some(BezPath::new()),
                    Mended::Yes => {
                        most = most.max(self.play(&[spot]));
                        break;
                    }
                    Mended::No => {}
                }
            }
        }
        if most == 0.0 {
            return None;
        }
        let (repaired, most) = self.redrawn(&steps, most);
        explained(path, &repaired, most).then_some(repaired)
    }

    /// Applies the rule to the run of nodes beside spot `index` around node `i`.
    fn mend(&self, steps: &mut [Step], i: usize, index: usize) -> Mended {
        let n = steps.len();
        let Some(spot) = self.spots.get(index) else { return Mended::No };
        // The run is nodes `first..=last` of an endless contour in which node `k` is step `k % n`;
        // step `k` is the piece from node `k` to the next one.
        let i = i + n;
        let run = {
            let piece = |k: usize| steps.get(k % n).map(|s| s.seg);
            let within = |k: usize| piece(k).is_some_and(|seg| self.is_within(&seg, spot));
            let short = |k: usize| piece(k).is_some_and(|seg| seg.start().distance(seg.end()) <= MERGE_DISTANCE);
            let (mut first, mut last) = (i, i);
            while i - first < MAX_RUN.min(n - 1) && within(first - 1) {
                first -= 1;
            }
            while last - i < MAX_RUN && last - first < n - 1 && within(last) {
                last += 1;
            }
            let given = |k: usize| steps.get(k % n).is_some_and(|s| s.fixed);
            let start = |k: usize| piece(k).map_or(spot.point, |seg| seg.start());
            if last - first == n - 1 && within(last) {
                let one = (first..=last).all(|k| !given(k) || start(k) == spot.point);
                return if one { Mended::Gone } else { Mended::No };
            }
            // How far the other end of the piece that enters or leaves may be from its curve.
            let slack = |k: usize| {
                let near = if given(k) { Vec::new() } else { self.spots_beside(start(k)) };
                near.into_iter().filter_map(|s| self.spots.get(s)).map(|s| s.reach).fold(0.0, f64::max)
            };
            let enters = piece(first - 1).filter(|_| !short(first - 1)).and_then(|seg| self.along(&seg, spot, seg.start(), slack(first - 1)));
            let leaves = piece(last).filter(|_| !short(last)).and_then(|seg| self.along(&seg, spot, seg.end(), slack(last + 1)));
            // Does the first piece before or after node `k` that is not short leave the spot's curves?
            let crossed = |k: usize, back: bool| {
                let mut at = if back { k - 1 } else { k };
                while (first..last).contains(&at) && short(at) {
                    at = if back { at - 1 } else { at + 1 };
                }
                match piece(at) {
                    _ if at < first => enters.is_none(),
                    _ if at >= last => leaves.is_none(),
                    Some(PathSeg::Line(l)) => !passes(&PathSeg::Line(l), spot.point, self.band),
                    _ => false,
                }
            };
            let stay: Vec<(usize, Point)> =
                (first..=last).filter(|&k| given(k) || crossed(k, true) || crossed(k, false)).map(|k| (k, start(k))).collect();
            (first, last, enters, leaves, stay)
        };
        let (first, last, enters, leaves, stay) = run;
        let mut edit = Edit { steps, changed: false };
        for k in first..=last {
            edit.at(k, |s| s.done = true);
        }
        let spot_at = |p: Point| (p == spot.point).then_some(index);
        let (Some(&(head, head_point)), Some(&(tail, tail_point))) = (stay.first(), stay.last()) else {
            edit.remove(first..last);
            edit.start(last, spot.point, Some(index));
            edit.take(first - 1, enters);
            edit.take(last, leaves);
            return Mended::Yes;
        };
        if head > first && self.lies_on(head_point, enters, edit.piece(first - 1), spot_at(head_point)) {
            edit.remove(first..head);
            edit.take(first - 1, enters);
        }
        for (&(a, from), &(b, to)) in stay.iter().zip(stay.iter().skip(1)) {
            let on = |c: usize, p: Point| !self.params(c, p, spot_at(p)).is_empty();
            if b - a > 1
                && let Some(curve) = spot.curves.iter().take(MAX_CURVES).map(|(c, _)| *c).find(|&c| on(c, from) && on(c, to))
            {
                edit.remove(a..b - 1);
                edit.start(b - 1, from, spot_at(from));
                edit.take(b - 1, Some(Along::Curve(curve)));
            }
        }
        if tail < last && self.lies_on(tail_point, leaves, edit.piece(last), spot_at(tail_point)) {
            edit.remove(tail..last);
            edit.start(last, tail_point, spot_at(tail_point));
            edit.take(last, leaves);
        }
        if edit.changed { Mended::Yes } else { Mended::No }
    }

    /// What `seg`, which enters or leaves the nodes beside `spot`, lies on; `None` when that is
    /// nothing that goes through the spot. `far` is its other end, up to `slack` off its curve.
    fn along(&self, seg: &PathSeg, spot: &Spot, far: Point, slack: f64) -> Option<Along> {
        if matches!(seg, PathSeg::Line(_)) {
            return passes(seg, spot.point, self.band).then_some(Along::Line);
        }
        let mut best: Option<(f64, usize)> = None;
        for &(index, _) in spot.curves.iter().take(MAX_CURVES) {
            let Some(curve) = self.curves.get(index).filter(|c| std::mem::discriminant(*c) == std::mem::discriminant(seg)) else { continue };
            let off = |p: Point| curve.nearest(p, 1e-6).distance_sq.sqrt();
            if off(far) > MERGE_DISTANCE + slack {
                continue;
            }
            let most = [0.25, 0.5, 0.75].into_iter().map(|t| off(seg.eval(t))).fold(0.0, f64::max);
            // Of curves that lie on one another always the first, so that results along them cancel
            // out.
            if most <= MERGE_DISTANCE + slack + spot.reach && best.is_none_or(|(b, _)| most < b - MERGE_DISTANCE) {
                best = Some((most, index));
            }
        }
        best.map(|(_, index)| Along::Curve(index))
    }

    /// Does `p`, where `spot` is, lie on what `seg` lies on?
    fn lies_on(&self, p: Point, along: Option<Along>, seg: Option<PathSeg>, spot: Option<usize>) -> bool {
        match along {
            Some(Along::Line) => seg.is_some_and(|seg| passes(&seg, p, MERGE_DISTANCE)),
            Some(Along::Curve(c)) => !self.params(c, p, spot).is_empty(),
            None => false,
        }
    }

    /// The parameters at which curve `index` passes `p`, where `spot` is: those known for the spot,
    /// then the others within [`MERGE_DISTANCE`], the nearest first.
    fn params(&self, index: usize, p: Point, spot: Option<usize>) -> Vec<f64> {
        let known = spot.and_then(|s| self.spots.get(s)).map_or(&[][..], |s| s.curves.as_slice());
        let mut out: Vec<f64> = known.iter().filter(|(c, _)| *c == index).map(|(_, t)| *t).take(MAX_PASSES).collect();
        let Some(curve) = self.curves.get(index) else { return out };
        let mut passes: Vec<(f64, f64)> = (0..STRETCHES)
            .filter_map(|i| {
                let (from, to) = (i as f64 / STRETCHES as f64, (i + 1) as f64 / STRETCHES as f64);
                let hit = curve.subsegment(from..to).nearest(p, 1e-9);
                (hit.distance_sq <= MERGE_DISTANCE * MERGE_DISTANCE).then_some((hit.distance_sq, from + hit.t * (to - from)))
            })
            .collect();
        passes.sort_by(|a, b| a.0.total_cmp(&b.0));
        out.extend(passes.into_iter().map(|(_, t)| t).take(MAX_PASSES));
        out
    }

    /// How far a point beside one of `spots` may be from where it belongs.
    fn play(&self, spots: &[usize]) -> f64 {
        2.0 * spots.iter().filter_map(|&s| self.spots.get(s)).map(|s| s.reach).fold(0.0, f64::max) + MERGE_DISTANCE
    }

    /// The piece of the input curve of `step` that runs from there to `next` as the engine's piece
    /// does, give or take `play`.
    fn cut(&self, step: &Step, next: &Step, play: f64) -> Option<(usize, f64, f64)> {
        let curve = step.curve?;
        let ends = self.params(curve, next.start, next.spot);
        let mut best: Option<(f64, (usize, f64, f64))> = None;
        for from in self.params(curve, step.start, step.spot) {
            for &to in ends.iter().filter(|&&to| to != from) {
                let Some(piece) = self.piece((curve, from, to)) else { continue };
                let off = [0.25, 0.5, 0.75].into_iter().map(|t| piece.eval(t).distance(step.seg.eval(t))).fold(0.0, f64::max);
                // The first of equals, whichever way the result runs.
                if off <= play && best.is_none_or(|(b, _)| off < b - MERGE_DISTANCE) {
                    best = Some((off, (curve, from, to)));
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

    /// The contour that is left of `steps`, and how far its points may have moved: `most` or more.
    fn redrawn(&self, steps: &[Step], mut most: f64) -> (BezPath, f64) {
        let kept: Vec<&Step> = steps.iter().filter(|s| !s.dropped).collect();
        let mut parts: Vec<Part> = Vec::with_capacity(kept.len());
        for (step, next) in kept.iter().zip(kept.iter().cycle().skip(1)) {
            let mut near: Vec<usize> = step.spot.into_iter().chain(next.spot).collect();
            near.extend(self.spots_beside(step.seg.start()));
            near.extend(self.spots_beside(step.seg.end()));
            let play = self.play(&near);
            let mut cut = self.cut(step, next, play);
            let mut seg = step.seg;
            if let Some(piece) = cut.and_then(|cut| self.piece(cut)) {
                (seg, most) = (piece, most.max(play));
            }
            if step.start.distance(next.start) <= MERGE_DISTANCE && self.is_among(&seg, &near) {
                // There and back beside the spots. As a line it is merged with the next piece.
                (seg, cut) = (PathSeg::Line(Line::new(step.start, next.start)), None);
            }
            parts.push(Part { seg: with_ends(seg, step.start, next.start), cut, from: step.spot });
        }
        // Without the lines that have no length.
        parts.retain(|p| !(matches!(p.seg, PathSeg::Line(_)) && p.seg.start() == p.seg.end()));
        (self.joined(parts), most)
    }

    /// The contour `parts` draw, joined where a curve was split at its lowest point.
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

/// The steps of a contour while a run is mended. Nodes and pieces are numbered as in
/// [`Bottoms::mend`].
struct Edit<'a> {
    steps: &'a mut [Step],
    changed: bool,
}

impl Edit<'_> {
    fn at(&mut self, k: usize, change: impl FnOnce(&mut Step)) {
        let n = self.steps.len().max(1);
        if let Some(step) = self.steps.get_mut(k % n) {
            change(step);
        }
    }

    fn piece(&self, k: usize) -> Option<PathSeg> {
        self.steps.get(k.checked_rem(self.steps.len())?).map(|s| s.seg)
    }

    /// Takes pieces out, each with the node it starts at.
    fn remove(&mut self, pieces: std::ops::Range<usize>) {
        self.changed |= !pieces.is_empty();
        for k in pieces {
            self.at(k, |s| s.dropped = true);
        }
    }

    /// Piece `k` starts at `point`, where `spot` is.
    fn start(&mut self, k: usize, point: Point, spot: Option<usize>) {
        self.at(k, |s| (s.start, s.spot) = (point, spot));
    }

    /// Piece `k` is to be taken from the input curve it lies on.
    fn take(&mut self, k: usize, along: Option<Along>) {
        if let Some(Along::Curve(curve)) = along {
            self.at(k, |s| s.curve = s.curve.or(Some(curve)));
        }
    }
}

/// Can `repaired` be the contour `engine` with points moved by at most `most` units? Its area then
/// differs by at most the length of the outline times that, and each side of its bounds by at most
/// that. `most` is never less than [`MERGE_DISTANCE`], far more than the rounding of either.
fn explained(engine: &BezPath, repaired: &BezPath, most: f64) -> bool {
    let (a, b) = (engine.bounding_box(), repaired.bounding_box());
    let bounds = if repaired.elements().is_empty() {
        a.width() <= 2.0 * most && a.height() <= 2.0 * most
    } else {
        [a.x0 - b.x0, a.y0 - b.y0, a.x1 - b.x1, a.y1 - b.y1].iter().all(|d| d.abs() <= most)
    };
    bounds && (engine.area() - repaired.area()).abs() <= most * engine.perimeter(0.1)
}

/// The parameters within `seg` where it runs along the horizontal, sorted.
fn level_points(seg: &PathSeg) -> Vec<f64> {
    match *seg {
        PathSeg::Line(_) => Vec::new(),
        PathSeg::Quad(q) => {
            let (a, b) = (q.p1.y - q.p0.y, q.p2.y - q.p1.y);
            unit_roots(0.0, b - a, a)
        }
        PathSeg::Cubic(c) => {
            let (a, b, d) = (c.p1.y - c.p0.y, c.p2.y - c.p1.y, c.p3.y - c.p2.y);
            unit_roots(a - 2.0 * b + d, 2.0 * (b - a), a)
        }
    }
}

/// How far from `point`, its point at `t`, along the horizontal `seg` first gets more than `band`
/// higher on the way to parameter `to`; 0 when it goes down or never leaves the band. `level` are
/// its [`level_points`]: between two of them it only rises or only falls.
fn rises(seg: &PathSeg, t: f64, to: f64, level: &[f64], point: Point, band: f64) -> f64 {
    let outside = |u: f64| (seg.eval(u).y - point.y).abs() > band;
    let mut ahead: Vec<f64> = level.iter().copied().filter(|&u| (u - t) * (to - t) > 0.0).collect();
    if to < t {
        ahead.reverse();
    }
    let mut inside = t;
    for stop in ahead.into_iter().chain([to]) {
        if !outside(stop) {
            inside = stop;
            continue;
        }
        let mut beyond = stop;
        for _ in 0..HALVINGS {
            let middle = 0.5 * (inside + beyond);
            if outside(middle) { beyond = middle } else { inside = middle }
        }
        return if seg.eval(beyond).y > point.y { (seg.eval(inside).x - point.x).abs() } else { 0.0 };
    }
    0.0
}

/// Do all points of `seg`, on and off the curve, pass `test`?
fn every_point(seg: &PathSeg, test: impl Fn(Point) -> bool) -> bool {
    match *seg {
        PathSeg::Line(l) => test(l.p0) && test(l.p1),
        PathSeg::Quad(q) => test(q.p0) && test(q.p1) && test(q.p2),
        PathSeg::Cubic(c) => test(c.p0) && test(c.p1) && test(c.p2) && test(c.p3),
    }
}

/// Does the line through the ends of `seg` pass `p` within `most` units?
fn passes(seg: &PathSeg, p: Point, most: f64) -> bool {
    let along = seg.end() - seg.start();
    (p - seg.start()).cross(along).abs() <= most * along.hypot()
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

    /// The lower half of an oval 100 wide, closed by a line.
    const BOWL: &str = "M0,50 C0,22 22,0 50,0 C78,0 100,22 100,50 Z";
    /// The same, 500 wide: 0.0327 units from its bottom it is two millionths of a unit higher.
    const BIG_BOWL: &str = "M0,250 C0,110 110,0 250,0 C390,0 500,110 500,250 Z";
    /// Drawn as one curve, whose lowest point, at (50,0), is within it.
    const ONE_CURVE: &str = "M0,75 C0,-25 100,-25 100,75 Z";

    /// A result, and the nodes it has after the repair; `None` when it is left alone.
    struct Case {
        name: &'static str,
        input: &'static str,
        result: &'static str,
        nodes: Option<&'static [(f64, f64)]>,
    }

    const CASES: &[Case] = &[
        Case {
            name: "identical ovals: a node on each side of the bottom",
            input: BOWL,
            result: "M0,50 C0,22.0024 21.9962,0.0038 49.9927,0.0000005 C49.9951,0.0000002 49.9976,0 50,0 C50.0024,0 50.0049,0.0000002 50.0073,0.0000005 \
                     C78.0038,0.0038 100,22.0024 100,50 L0,50 Z",
            nodes: Some(&[(0.0, 50.0), (50.0, 0.0), (100.0, 50.0)]),
        },
        Case {
            name: "identical ovals: a sliver between two curves",
            input: BOWL,
            result: "M50,0.0000005 C49.9976,0.0000002 49.9976,0 50,0 C50.0024,0 50.0049,0.0000002 50.0073,0.0000005 C78.0038,0.0038 100,22.0024 100,50 \
                     C99.9959,22.0024 77.9965,0.0038 50,0.0000005 Z",
            nodes: Some(&[(50.0, 0.0), (100.0, 50.0)]),
        },
        Case {
            name: "identical curves with the bottom within them",
            input: ONE_CURVE,
            result: "M0,75 C0,24.9939 25.0031,-0.0061 49.9939,0.0000005 C49.9959,0.0000002 49.998,0 50,0 C50.002,0 50.0041,0.0000002 50.0061,0.0000005 \
                     C74.9969,-0.0061 100,24.9939 100,75 L0,75 Z",
            nodes: Some(&[(0.0, 75.0), (100.0, 75.0)]),
        },
        Case {
            name: "a corner on the bottom of an oval",
            input: "M0,-60 L50,-60 L50,0 L0,0 Z M0,50 C0,22 22,0 50,0 C78,0 100,22 100,50 Z",
            result: "M50,-60 L50,0.0000005 C78,0.0038 99.9959,22.0024 100,50 L0,50 L0,-60 Z",
            nodes: Some(&[(50.0, -60.0), (50.0, 0.0), (100.0, 50.0), (0.0, 50.0), (0.0, -60.0)]),
        },
        Case {
            name: "a crossing beside the end of a leaf with both ends at one height",
            input: "M5.25,8 C7,9 9,9 10.75,8 C9,7 7,7 5.25,8 Z M13,12 C13,9 11,7 8,7 C5,7 3,9 3,12 Z M13,4 C13,7 11,9 8,9 C5,9 3,7 3,4 Z",
            result: "M3,12 C3,10.36 3.79,8.91 5.0009,8 C3.79,7.09 3,5.63 3,4 L13,4 C13,5.63 12.21,7.09 10.9991,8 C12.21,8.91 13,10.36 13,12 Z",
            nodes: None,
        },
        Case {
            name: "a crossing beside the end of a quadratic with both ends at one height",
            input: "M5.25,8 Q8,12 10.75,8 Q8,4 5.25,8 Z",
            result: "M5.3,8 Q6,10 9,12 Q12,8 9,4 Q6,6 5.3,8 Z",
            nodes: None,
        },
        Case {
            name: "a line that cuts beside the bottom",
            input: BIG_BOWL,
            result: "M250.03125,0.0000018 C390,0.0038 500,110 500,250 L250.03125,250 Z",
            nodes: None,
        },
        Case {
            name: "the same crossing twice",
            input: BIG_BOWL,
            result: "M250.03125,0.0000018 C250.03125,0.0000018 250.03125,0.0000018 250.031250000001,0.0000018 C390,0.0038 500,110 500,250 L250.03125,250 Z",
            nodes: None,
        },
        Case {
            name: "a cut, then the engine's node",
            input: BIG_BOWL,
            result: "M250.015625,0.0000005 C250.02,0.0000007 250.024,0.000001 250.028,0.0000015 C390.01,0.003 500,110.01 500,250 L250.015625,250 Z",
            nodes: Some(&[(250.015625, 0.0000005), (500.0, 250.0), (250.015625, 250.0)]),
        },
        Case {
            name: "the bottom, the engine's node, then a cut",
            input: BIG_BOWL,
            result: "M0,250 C0,110.0054 109.9914,0.0086 249.9837,0.0000005 C249.9891,0.0000002 249.9946,0 250,0 C250.0054,0 250.0109,0.0000002 250.0163,0.0000005 \
                     C250.0214,0.0000008 250.0263,0.0000013 250.03125,0.0000019 L250.03125,250 Z",
            nodes: Some(&[(0.0, 250.0), (250.0, 0.0), (250.03125, 0.0000019), (250.03125, 250.0)]),
        },
        Case {
            name: "a stem that is slightly curved",
            input: BIG_BOWL,
            result: "M250.016,0.0000005 C390,0.0038 500,110 500,250 L250.0172,250 C250.0195,170 250.019,80 250.016,0.0000005 Z",
            nodes: None,
        },
        Case {
            name: "a drop drawn as one curve, taken from an oval: the curve is at the bottom twice",
            input: "M0,0 C28,0 50,22 50,50 C50,78 28,100 0,100 C-28,100 -50,78 -50,50 C-50,22 -28,0 0,0 Z M0,0 C-150,0 50,150 0,0 Z",
            result: "M0,0.0000005 C-0.002437,0.0000002 -0.0024371,0 0,0 C0.0024371,0 0.0048742,0.0000002 0.0073112,0.0000005 \
                     C28.0038296,0.0038298 50,22.0024371 50,50 C50,78 28,100 0,100 C-28,100 -50,78 -50,50 \
                     C-50,48.0320798 -49.891327,46.0937977 -49.6795358,44.1907084 C-46.37564,48.6183901 -42.15446,52.759155 -37.5,56.25 \
                     C-12.5000001,75 24.9999998,75 0,0.0000005 Z",
            nodes: Some(&[(0.0, 0.0), (50.0, 50.0), (0.0, 100.0), (-50.0, 50.0), (-49.6795358, 44.1907084), (-37.5, 56.25)]),
        },
        Case {
            name: "two drops drawn as one curve each",
            input: "M0,0 C-15,0 5,15 0,0 Z M0,0 C-50,150 -150,0 0,0 Z",
            result: "M-75,56.25 C-87.4957479,37.50125 -74.9914106,0.005 -0.0047425,0.0000005 C-7.4994729,0.0015811 -6.2494729,3.7503953 -3.75,5.625 \
                     C-3.2767375,5.9799469 -2.7586795,6.2677005 -2.2467061,6.4501009 C-27.1931602,74.9836464 -62.8691608,74.4462588 -75,56.25 Z",
            nodes: Some(&[(-75.0, 56.25), (0.0, 0.0), (-3.75, 5.625), (-2.2467061, 6.4501009)]),
        },
        Case {
            name: "a curve that crosses itself at a node",
            input: "M0,0 C475,0 -527,158 73,51 L-50,51 L-50,0 Z",
            result: "M0,0.0000005 C445.662254,0 -408.8599819,139.0854092 -20.5663727,67.8930767 \
                     C4.9948212,63.2065174 35.9417945,57.6087133 73,51 L-50,51 L-50,0 L0,0.0000005 Z",
            nodes: Some(&[(0.0, 0.0), (-20.5663727, 67.8930767), (73.0, 51.0), (-50.0, 51.0), (-50.0, 0.0)]),
        },
        Case {
            name: "a curve from the bottom back to it beside the bottom",
            input: BOWL,
            result: "M0,50 C0,22.0024 21.9962,0.0038 49.9927,0.0000005 C49.9951,0.0000002 49.9976,0 50,0 C50.0024,0 50.0024,0.0000002 50,0 \
                     C78,0 100,22 100,50 L0,50 Z",
            nodes: Some(&[(0.0, 50.0), (50.0, 0.0), (100.0, 50.0)]),
        },
    ];

    #[test]
    fn only_the_engine_s_own_nodes_go() {
        for case in CASES {
            let input = path(case.input);
            let bottoms = Bottoms::new(&[&input], 1e-6);
            let got = bottoms.repair(&path(case.result));
            let nodes = got.as_ref().map(|p| p.segments().map(|s| s.start()).collect::<Vec<_>>());
            let want = case.nodes.map(|n| n.iter().map(|&p| Point::from(p)).collect::<Vec<_>>());
            assert_eq!(nodes, want, "{}", case.name);
            if let Some(got) = &got {
                let (before, after) = (path(case.result).area(), got.area());
                assert!((before - after).abs() < 5.0, "{}: {before} becomes {after}", case.name);
            }
            // Every curve is the input's again.
            for seg in got.iter().flat_map(|p| p.segments()).filter(|s| !matches!(s, PathSeg::Line(_))) {
                for t in [0.25, 0.5, 0.75] {
                    let off = input.segments().map(|s| s.nearest(seg.eval(t), 1e-9).distance_sq.sqrt()).fold(f64::INFINITY, f64::min);
                    assert!(off < 1e-5, "{}: {off} at {t} of {seg:?}", case.name);
                }
            }
        }
    }

    #[test]
    fn a_curve_there_and_back_between_two_near_bottoms_goes() {
        // Two bowls whose bottoms, `a` and `b`, are 20/1024 of a unit apart, each with a reach of
        // 15/1024, the end of the piece within both.
        let (a, b) = (Point::new(50.0, 0.0), Point::new(50.01953125, 0.0));
        let bowls = [path(BOWL), glyphcraft_geom::Affine::translate((b.x - a.x, 0.0)) * path(BOWL)];
        let bottoms = Bottoms::new(&[&bowls[0], &bowls[1]], 1e-6);
        let at_a = bottoms.by_point.get(&key(a)).copied();
        assert!(at_a.is_some());
        let nodes = |tiny: &str| {
            // The engine's piece from `a` to a node beside `b`, which was moved to `a`.
            let tiny = path(tiny).segments().next().unwrap();
            assert!(bottoms.spots.iter().all(|spot| !bottoms.is_within(&tiny, spot)), "beside no single spot");
            let bowl: Vec<PathSeg> = path(BOWL).segments().collect();
            let step =
                |seg: PathSeg, start: Point, spot: Option<usize>| Step { seg, start, spot, fixed: true, done: true, dropped: false, curve: None };
            let steps = [
                step(bowl[0], Point::new(0.0, 50.0), None),
                step(tiny, a, at_a),
                step(bowl[1], a, at_a),
                step(bowl[2], Point::new(100.0, 50.0), None),
            ];
            let (repaired, _) = bottoms.redrawn(&steps, 0.02);
            repaired.segments().map(|s| (s.start().x, s.start().y)).collect::<Vec<_>>()
        };
        assert_eq!(nodes("M50,0 C50.017,0 50.018,0.0000001 50.009,0.0000002"), [(0.0, 50.0), (50.0, 0.0), (100.0, 50.0)]);
        // One that leaves their height is part of the shape.
        assert_eq!(nodes("M50,0 C50.017,0 50.018,0.01 50.009,0.0000002"), [(0.0, 50.0), (50.0, 0.0), (50.0, 0.0), (100.0, 50.0)]);
    }

    #[test]
    fn a_repair_that_changes_the_shape_is_not_used() {
        let bowl = path(BOWL);
        // The engine's bowl with its right curve bent, and then: repaired, without the right
        // curve, with that curve the other way out, and with the same area elsewhere.
        let engine = path("M0,50 C0,22 22,0 50,0 C78.0038,0.0038 100,22.0024 100,50 Z");
        assert!(explained(&engine, &bowl, 0.03));
        for wrong in ["M0,50 C0,22 22,0 50,0 Z", "M0,50 C0,22 22,0 50,0 C50,28 72,50 100,50 Z", "M10,50 C10,22 32,0 60,0 C88,0 110,22 110,50 Z", ""] {
            assert!(!explained(&engine, &path(wrong), 0.03), "{wrong}");
        }
        assert!(explained(&path("M50,0 C50.01,0 50.01,0.000001 50,0.000001 Z"), &BezPath::new(), 0.03));
    }

    #[test]
    fn a_node_is_beside_a_spot_only_up_to_where_a_curve_first_rises() {
        let reach = |svg: &str, x: f64| {
            let bottoms = Bottoms::new(&[&path(svg)], 1e-6);
            bottoms.spots.iter().find(|s| (s.point.x - x).abs() < 1e-6).map(|s| s.reach)
        };
        // Both ends at one height, and straight up from each.
        for svg in ["M0,0 C0,50 100,50 100,0 Z", "M0,0 C0,50 100,50 100,1 Z", "M0,0 C0,-50 100,50 100,0 Z"] {
            assert!(reach(svg, 0.0).unwrap() < 1e-9, "{svg}");
        }
        assert!(reach("M0,0 Q50,50 100,0 Z", 0.0).unwrap() < 1e-5);
        // From the top of an arch the curves go down.
        assert_eq!(reach("M0,0 C0,28 22,50 50,50 C78,50 100,28 100,0 Z", 50.0), Some(0.0));
        let bowl = reach(BIG_BOWL, 250.0).unwrap();
        assert!((bowl - 0.0327).abs() < 1e-4, "{bowl}");
        assert!((reach(ONE_CURVE, 50.0).unwrap() - 0.01225).abs() < 1e-4);
        assert_eq!(reach("M-900000,900000 C-900000,300000 -300000,0 0,0 C300000,0 900000,300000 900000,900000 Z", 0.0), Some(MAX_REACH));
    }
}
