//! Which curve is almost straight, and which extremes lack a node. The checks report what these functions find, and Tidy up
//! Paths and Add Extremes repair what they find, so that nothing reported is left over.

use kurbo::{Point, Vec2};

use crate::segment::{Piece, round_point};

/// The largest limit [`almost_straight`] is asked with.
pub const MAX_STRAIGHTEN: f64 = 100.0;
/// Steps along each piece of a curve to measure how far it strays from the line between its ends.
const STEPS: u32 = 32;

/// An extreme lacks no node when one there would leave a segment shorter than this many units (the `shortSegments`
/// threshold)…
pub const MIN_EXTREME_SEGMENT: f64 = 3.0;
/// …or shorter than both this many units and this share of the curve it is on (its chord). The share keeps the extremes of
/// small round shapes.
pub const SHORT_EXTREME_SEGMENT: f64 = 10.0;
pub const SHORT_EXTREME_SHARE: f64 = 0.1;
/// Whatever the limit, an extreme closer than this many units to a node, or to the extreme before it, is not a new point.
pub const SAME_POINT: f64 = 1e-3;
/// A parameter this close to where two pieces of a spline meet is at that point.
pub const PIECE_END: f64 = 1e-9;

/// Distance from `p` to the line segment from `a` to `b`.
pub fn dist_to_segment(p: Point, a: Point, b: Point) -> f64 {
    let ab = b - a;
    let len2 = ab.hypot2();
    if len2 <= 0.0 {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

/// The first and the last point of a segment given as its pieces.
fn ends(pieces: &[Piece]) -> Option<(Point, Point)> {
    let from = match pieces.first()? {
        Piece::Line(l) => l.p0,
        Piece::Quad(q) => q.p0,
        Piece::Cubic(c) => c.p0,
    };
    let to = match pieces.last()? {
        Piece::Line(l) => l.p1,
        Piece::Quad(q) => q.p2,
        Piece::Cubic(c) => c.p3,
    };
    Some((from, to))
}

/// How far a curve, given as its pieces, strays from the line between its ends, when that is less than `limit` units. `None`
/// too for a curve whose handles lie on that line, which is straight, and for one that ends where it starts.
pub fn almost_straight(pieces: &[Piece], limit: f64) -> Option<f64> {
    let (from, to) = ends(pieces)?;
    let off = |p: Point| dist_to_segment(p, from, to);
    let bent = pieces.iter().any(|piece| match piece {
        Piece::Line(_) => false,
        Piece::Quad(q) => off(q.p1) > 0.0,
        Piece::Cubic(c) => off(c.p1) > 0.0 || off(c.p2) > 0.0,
    });
    if from == to || !bent {
        return None;
    }
    let strays = pieces.iter().flat_map(|piece| (0..=STEPS).map(move |i| piece.eval(f64::from(i) / f64::from(STEPS)))).map(off).fold(0.0, f64::max);
    (strays < limit).then_some(strays)
}

/// Which coordinate has its extreme: the tangent there is perpendicular to that axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// `x` is at a minimum or maximum: the tangent is vertical.
    X,
    /// `y` is at a minimum or maximum: the tangent is horizontal.
    Y,
}

impl Axis {
    pub fn of(self, v: Vec2) -> f64 {
        match self {
            Axis::X => v.x,
            Axis::Y => v.y,
        }
    }
}

/// An extreme inside a segment.
#[derive(Clone, Copy, Debug)]
pub struct Extreme {
    /// The piece of the segment it is on, and where on it.
    pub piece: usize,
    pub t: f64,
    pub axis: Axis,
    pub point: Point,
}

/// The extremes inside a segment, given as its pieces, that lack a node, in path order: without those too close to its ends
/// or to the one before. Too close is less than `least` units, or by the rule of [`MIN_EXTREME_SEGMENT`] without it. The
/// distances are those of the points on the grid of `grid` units (0: no grid). Where a curve only levels out and then goes
/// on the same way is no extreme.
pub fn missing_extremes(pieces: &[Piece], least: Option<f64>, grid: f64) -> Vec<Extreme> {
    let Some((from, to)) = ends(pieces) else { return Vec::new() };
    let mut found = Vec::new();
    for (i, piece) in pieces.iter().enumerate() {
        // The derivative is a positive multiple of `a t² + b t + c`.
        let (a, b, c) = match piece {
            Piece::Line(_) => continue,
            Piece::Quad(q) => (Vec2::ZERO, (q.p2 - q.p1) - (q.p1 - q.p0), q.p1 - q.p0),
            Piece::Cubic(c) => {
                let (d0, d1, d2) = (c.p1 - c.p0, c.p2 - c.p1, c.p3 - c.p2);
                (d0 - 2.0 * d1 + d2, 2.0 * (d1 - d0), d0)
            }
        };
        for axis in [Axis::X, Axis::Y] {
            for t in sign_changing_roots(axis.of(a), axis.of(b), axis.of(c), 0.0, 1.0) {
                // An implied on-curve point of a spline at an extreme is a point there already.
                if (i > 0 && t <= PIECE_END) || (i + 1 < pieces.len() && t >= 1.0 - PIECE_END) {
                    continue;
                }
                found.push(Extreme { piece: i, t, axis, point: piece.eval(t) });
            }
        }
    }
    found.sort_by(|x, y| x.piece.cmp(&y.piece).then(x.t.total_cmp(&y.t)));
    let least = match least {
        Some(n) => n.max(SAME_POINT),
        None => MIN_EXTREME_SEGMENT.max(SHORT_EXTREME_SEGMENT.min(SHORT_EXTREME_SHARE * from.distance(to))),
    };
    let end = round_point(to, grid);
    let mut last = round_point(from, grid);
    let mut kept = Vec::with_capacity(found.len());
    for mut e in found {
        let p = round_point(e.point, grid);
        if p.distance(last) < least || p.distance(end) < least {
            continue;
        }
        // The spline's implied points become nodes when it is cut. An extreme that rounds to the
        // place of one is that node.
        let meets = |t: f64| pieces.get(e.piece).is_some_and(|piece| p.distance(round_point(piece.eval(t), grid)) < SAME_POINT);
        if e.piece > 0 && meets(0.0) {
            e.t = 0.0;
        } else if e.piece + 1 < pieces.len() && meets(1.0) {
            e.t = 1.0;
        }
        last = p;
        kept.push(e);
    }
    kept
}

/// The real roots of `a t² + b t + c` strictly inside (`lo`, `hi`) at which the polynomial
/// changes sign. Coefficients near zero relative to the largest one count as zero.
pub fn sign_changing_roots(a: f64, b: f64, c: f64, lo: f64, hi: f64) -> Vec<f64> {
    let scale = a.abs().max(b.abs()).max(c.abs());
    if !(scale.is_finite() && scale > 0.0) {
        return Vec::new();
    }
    let eps = scale * 1e-12;
    let mut roots = Vec::new();
    if a.abs() <= eps {
        if b.abs() > eps {
            roots.push(-c / b);
        }
    } else {
        let disc = b * b - 4.0 * a * c;
        if disc > 0.0 {
            let sq = disc.sqrt();
            // The stable form: no cancellation between `b` and the square root.
            let q = -0.5 * (b + b.signum() * sq);
            roots.push(q / a);
            if q != 0.0 {
                roots.push(c / q);
            }
        }
    }
    roots.retain(|t| t.is_finite() && *t > lo && *t < hi);
    roots.sort_by(f64::total_cmp);
    roots.dedup();
    roots
}
