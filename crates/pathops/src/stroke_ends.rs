//! The straight end of an open stroke, where the path turns just before it.
//!
//! The band of a segment ends square to that segment. When the last segment is shorter than the
//! stroke is thick and the path turns at its start, the band before it reaches past the end of the
//! path on the inner side of the turn: a spike beside the end. So the stretch of the path whose
//! band does that, the *tail*, is found first ([`tail`]), and its pieces are cut along the line of
//! the end ([`behind`]). The rest of the path may pass in front of its own end; it stays whole.

use glyphcraft_geom::{BezPath, CubicBez, ParamCurve, Point, Vec2};
use kurbo::common::solve_cubic;
use kurbo::{ParamCurveArclen, PathSeg};

use crate::stroke::{ARCLEN_ACCURACY, right};
use crate::stroker::{Bez, tangent, unit};

/// How far back from the end a tail may begin, in distances of the band's farther edge from the
/// path.
const REACH: f64 = 5.0;
/// A tail runs toward the line of the end everywhere: the cosine of its largest angle with the
/// line's normal (about 75°). A sharper turn is a corner of the drawing, and keeps its shape.
const MIN_TOWARD: f64 = 0.25;
/// The band is this far behind the line where a tail begins, in distances of its farther edge from
/// the path, so that the cut meets its edges and not its corners.
const CLEAR: f64 = 0.1;
/// Places of one segment that are looked at.
const STEPS: usize = 24;
/// Distance from the line, in units, within which a point is on it.
const ON_LINE: f64 = 1e-9;

/// The line an open stroke ends at.
#[derive(Clone, Copy, Debug)]
pub(crate) struct EndLine {
    pub through: Point,
    /// The unit normal, out of the path.
    pub normal: Vec2,
}

impl EndLine {
    fn beyond(&self, p: Point) -> f64 {
        (p - self.through).dot(self.normal)
    }
}

/// Where the tail begins at the end of the path `outward` gives: its segments from that end on,
/// each drawn toward it. `edges` are the signed distances of the band's edges to the right of that
/// direction. The answer is the number of the segment, counted from the end, and the parameter on
/// it. `None` when no band reaches more than `tolerance` past the line, or when the path turns too
/// sharply for a cut.
pub(crate) fn tail(outward: impl Iterator<Item = Bez>, line: EndLine, edges: [f64; 2], tolerance: f64) -> Option<(usize, f64)> {
    let radius = edges.iter().fold(0.0, |m: f64, d| m.max(d.abs()));
    let mut left = REACH * radius;
    let (mut past, mut begins) = (false, None);
    let mut start = None;
    for (i, seg) in outward.enumerate() {
        let path = seg.path_seg();
        let length = path.arclen(ARCLEN_ACCURACY);
        let whole = length <= left;
        let from = if whole { 0.0 } else { path.inv_arclen(length - left, ARCLEN_ACCURACY) };
        for step in 0..=STEPS {
            let t = 1.0 - (1.0 - from) * step as f64 / STEPS as f64;
            let toward = match &seg {
                Bez::Line(a, b) => unit(*b - *a),
                Bez::Cubic(c) => tangent(c, t),
            };
            let Some(toward) = toward else { continue };
            if toward.dot(line.normal) < MIN_TOWARD {
                return begins;
            }
            let p = path.eval(t);
            let reach = edges.iter().map(|d| line.beyond(p + *d * right(toward))).fold(f64::NEG_INFINITY, f64::max);
            if reach > tolerance {
                (past, begins) = (true, None);
            } else if past && begins.is_none() && reach <= -CLEAR * radius {
                begins = Some((i, t));
            }
        }
        if !whole {
            return begins;
        }
        left -= length;
        start = Some((i, 0.0));
    }
    // The path is over: all of it is the tail unless a place for the cut came before.
    if past { begins.or(start) } else { None }
}

/// The part of the closed contour `path` behind `line`. Where the contour is beyond it, the result
/// runs along the line, so every point behind the line keeps its winding number.
pub(crate) fn behind(path: &BezPath, line: EndLine) -> Option<BezPath> {
    let mut out = BezPath::new();
    let mut at: Option<Point> = None;
    for seg in path.segments() {
        let mut cuts = vec![0.0];
        cuts.extend(crossings(&seg, line));
        cuts.push(1.0);
        for w in cuts.windows(2) {
            let &[from, to] = w else { continue };
            if line.beyond(seg.eval(0.5 * (from + to))) > ON_LINE {
                continue;
            }
            let part = if from == 0.0 && to == 1.0 { seg } else { seg.subsegment(from..to) };
            match at {
                None => out.move_to(part.start()),
                Some(p) if p != part.start() => out.line_to(part.start()),
                Some(_) => {}
            }
            out.push(part.as_path_el());
            at = Some(part.end());
        }
    }
    at?;
    out.close_path();
    Some(out)
}

/// The parameters inside `seg` where it crosses `line`, in order.
fn crossings(seg: &PathSeg, line: EndLine) -> Vec<f64> {
    let CubicBez { p0, p1, p2, p3 } = seg.to_cubic();
    let [a, b, c, d] = [p0, p1, p2, p3].map(|p| line.beyond(p));
    if [a, b, c, d].iter().all(|v| *v <= ON_LINE) || [a, b, c, d].iter().all(|v| *v >= -ON_LINE) {
        return Vec::new();
    }
    let mut roots: Vec<f64> = if matches!(seg, PathSeg::Line(_)) {
        vec![a / (a - d)]
    } else {
        solve_cubic(a, 3.0 * (b - a), 3.0 * (a - 2.0 * b + c), d - a + 3.0 * (b - c)).into_iter().collect()
    };
    roots.retain(|t| *t > 1e-9 && *t < 1.0 - 1e-9);
    roots.sort_by(f64::total_cmp);
    roots.dedup();
    roots
}
