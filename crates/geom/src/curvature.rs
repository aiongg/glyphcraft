//! Signed curvature and tangents of a piece of a segment, for the curvature comb and for
//! measuring how smooth a join is.
//!
//! Curvature is in 1 / font units and positive where the curve turns left (towards its left
//! normal). Every function answers with `None` where the derivative vanishes or a value is
//! not finite.

use kurbo::{Point, Vec2};

use crate::Piece;

/// The first and second derivative of `piece` at `t`.
fn derivatives(piece: &Piece, t: f64) -> (Vec2, Vec2) {
    match piece {
        Piece::Line(l) => (l.p1 - l.p0, Vec2::ZERO),
        Piece::Quad(q) => {
            let (a, b) = (q.p1 - q.p0, q.p2 - q.p1);
            ((a * (1.0 - t) + b * t) * 2.0, (b - a) * 2.0)
        }
        Piece::Cubic(c) => {
            let (a, b, d) = (c.p1 - c.p0, c.p2 - c.p1, c.p3 - c.p2);
            let u = 1.0 - t;
            ((a * (u * u) + b * (2.0 * u * t) + d * (t * t)) * 3.0, ((b - a) * u + (d - b) * t) * 6.0)
        }
    }
}

/// The unit tangent of `piece` at `t`, pointing the way the piece runs.
pub fn tangent(piece: &Piece, t: f64) -> Option<Vec2> {
    let (d1, _) = derivatives(piece, t);
    let len = d1.hypot();
    (len > 1e-12 && len.is_finite()).then(|| d1 / len)
}

/// The signed curvature of `piece` at `t`; zero along a line.
pub fn curvature(piece: &Piece, t: f64) -> Option<f64> {
    let (d1, d2) = derivatives(piece, t);
    let speed = d1.hypot();
    if !(speed > 1e-12 && speed.is_finite()) {
        return None;
    }
    let k = d1.cross(d2) / (speed * speed * speed);
    k.is_finite().then_some(k)
}

/// The point of `piece` at `t`, pushed along the left normal by `k * scale`; the comb tooth of
/// that sample, as the pair (on the curve, tip).
pub fn comb_tooth(piece: &Piece, t: f64, scale: f64) -> Option<(Point, Point)> {
    let k = curvature(piece, t)?;
    let tangent = tangent(piece, t)?;
    let on = piece.eval(t);
    let left = Vec2::new(-tangent.y, tangent.x);
    // The tooth points away from the centre of curvature, as a comb on a lens is read.
    let tip = on - left * (k * scale);
    (tip.x.is_finite() && tip.y.is_finite()).then_some((on, tip))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kurbo::CubicBez;

    /// A quarter circle of radius 100 as a cubic (counter-clockwise).
    fn quarter() -> Piece {
        let k = 0.552_284_749_8 * 100.0;
        Piece::Cubic(CubicBez::new((100.0, 0.0), (100.0, k), (k, 100.0), (0.0, 100.0)))
    }

    #[test]
    fn curvature_of_a_circle_arc_is_one_over_the_radius() {
        let q = quarter();
        for t in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let k = curvature(&q, t).unwrap();
            assert!((k - 0.01).abs() < 3e-4, "t={t}: {k}");
        }
    }

    #[test]
    fn a_line_has_zero_curvature_and_a_degenerate_piece_none() {
        let line = Piece::Line(kurbo::Line::new((0.0, 0.0), (10.0, 0.0)));
        assert_eq!(curvature(&line, 0.5), Some(0.0));
        let dot = Piece::Line(kurbo::Line::new((1.0, 1.0), (1.0, 1.0)));
        assert_eq!(curvature(&dot, 0.5), None);
    }
}
