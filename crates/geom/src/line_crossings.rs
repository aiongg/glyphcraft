//! Where a straight stretch crosses the segments of a path: what the Knife marks while one drags, and where it cuts.

use kurbo::{Line, ParamCurve, Point};

use crate::Segment;
use crate::crossings::path_seg;

/// Crossings nearer to each other than this along a segment count once.
const SAME_T: f64 = 1e-6;

/// A place where the stretch crosses a segment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LineCrossing {
    /// The on-curve node that ends the segment.
    pub end: usize,
    /// The segment parameter, 0 at its start node and 1 at its end node.
    pub t: f64,
    /// How far along the stretch it is, from 0 to 1.
    pub along: f64,
    pub at: Point,
}

/// The crossings of the stretch from `from` to `to` with `segments`, at most `most`, segment by segment and in the order
/// of `t` in each.
pub fn line_crossings(segments: &[Segment], from: Point, to: Point, most: usize) -> Vec<LineCrossing> {
    let mut out: Vec<LineCrossing> = Vec::new();
    if !(from.is_finite() && to.is_finite()) || from.distance(to) < 1e-9 {
        return out;
    }
    let line = Line::new(from, to);
    for segment in segments {
        let count = segment.pieces.len() as f64;
        let mut own: Vec<LineCrossing> = Vec::new();
        for (i, piece) in segment.pieces.iter().enumerate() {
            let curve = path_seg(piece);
            for hit in curve.intersect_line(line) {
                let at = curve.eval(hit.segment_t);
                if at.is_finite() {
                    own.push(LineCrossing { end: segment.end, t: (i as f64 + hit.segment_t) / count, along: hit.line_t, at });
                }
            }
        }
        own.sort_by(|a, b| a.t.total_cmp(&b.t));
        own.dedup_by(|b, a| (b.t - a.t).abs() < SAME_T);
        out.extend(own);
        if out.len() >= most {
            out.truncate(most);
            break;
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use crate::{NodePoint, NodeType, segments};

    #[test]
    fn a_stretch_crosses_the_sides_it_reaches() {
        let corner = |x: f64, y: f64| NodePoint::new(Point::new(x, y), NodeType::Line);
        let square = segments(&[corner(0.0, 0.0), corner(100.0, 0.0), corner(100.0, 100.0), corner(0.0, 100.0)], true);
        let across = |from: (f64, f64), to: (f64, f64)| line_crossings(&square, from.into(), to.into(), 100);
        let both = across((50.0, -20.0), (50.0, 120.0));
        assert_eq!(both.iter().map(|c| c.end).collect::<Vec<_>>(), [1, 3]);
        assert!((both[0].t - 0.5).abs() < 1e-6 && both[0].at.distance(Point::new(50.0, 0.0)) < 1e-6);
        assert_eq!(across((50.0, -20.0), (50.0, 40.0)).len(), 1, "it ends inside");
        assert!(across((150.0, 0.0), (150.0, 90.0)).is_empty() && across((50.0, 0.0), (50.0, 0.0)).is_empty());
    }
}
