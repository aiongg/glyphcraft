//! Closed contours that blend node by node and are ruined between two drawings all the same: one
//! runs the other way round than its counterpart, or begins so far from where its counterpart does
//! that what lies between them folds.
//!
//! The measure is the area halfway. Two contours that belong together keep theirs: of 110,000 pairs
//! in Oswald, Inter, Newsreader and the glyphsLib test fonts all but the ones with a wrong first
//! point keep more than 0.6 of it, nearly all more than 0.9. A contour is only called astray when
//! another first point (or, for one that runs the other way, turning it round) keeps the area and
//! brings the nodes far closer to their counterparts. So an unusual pair that no such change helps is
//! left alone, and so is a shape whose area changes its sign because it closes a little past itself
//! or crosses itself, while its nodes stand where they belong.

use kurbo::Vec2;

use crate::contour_match::contour;
use crate::segment::{NodePoint, NodeType};

/// What the halfway contour keeps of the area at most when a first point is called wrong.
const FOLDED: f64 = 0.6;
/// What it has to keep once the contour is put right.
const WHOLE: f64 = 0.9;
/// The squared distances between counterparts, put right, are at most this share of what they were.
const CLOSER: f64 = 0.25;
/// Most nodes of a contour that is looked at: trying every first point takes quadratic time.
pub const MAX_ASTRAY_NODES: usize = 1_000;

/// The area below which a contour is not looked at, in a font of `upem` units to the em: a square
/// whose side is a hundredth of the em.
pub fn least_area(upem: f64) -> f64 {
    (upem * 0.01).powi(2)
}

/// How a contour is stored against its counterpart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Astray {
    /// It runs the other way round, so the contour turns inside out between the two.
    Opposite,
    /// It runs the same way and begins at another node, so the contour folds between the two.
    Elsewhere,
}

/// The signed area of a closed contour.
fn area(list: &[NodePoint]) -> f64 {
    let size = contour(list).moments().green[0];
    size * size.abs()
}

fn joins(a: &[NodePoint], b: &[NodePoint]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.kind == y.kind)
}

fn halfway(a: &[NodePoint], b: &[NodePoint]) -> Vec<NodePoint> {
    a.iter().zip(b).map(|(x, y)| NodePoint::new(x.point.midpoint(y.point), x.kind)).collect()
}

/// The squared distances between the nodes of `a` and their counterparts, each contour seen from the
/// middle of its nodes, added up.
fn apart(a: &[NodePoint], b: &[NodePoint]) -> f64 {
    let middle = |list: &[NodePoint]| list.iter().fold(Vec2::ZERO, |sum, n| sum + n.point.to_vec2()) / list.len().max(1) as f64;
    let (of_a, of_b) = (middle(a), middle(b));
    a.iter().zip(b).map(|(x, y)| ((x.point.to_vec2() - of_a) - (y.point.to_vec2() - of_b)).hypot2()).sum()
}

/// The contour run through the other way: each on-curve node ends the segment that began at it.
fn reversed(list: &[NodePoint]) -> Vec<NodePoint> {
    let on: Vec<NodeType> = list.iter().map(|n| n.kind).filter(|k| *k != NodeType::OffCurve).collect();
    let mut next = on.iter().cycle().skip(1);
    let mut out: Vec<NodePoint> = list
        .iter()
        .map(|n| match n.kind {
            NodeType::OffCurve => *n,
            kind => NodePoint::new(n.point, next.next().copied().unwrap_or(kind)),
        })
        .collect();
    out.reverse();
    out
}

/// What is wrong with the way the closed contours `a` and `b` are stored against each other.
/// `None` for contours that do not join node by node, smaller ones than `least` (an area), and
/// those that no other first point or direction puts right.
pub fn astray(a: &[NodePoint], b: &[NodePoint], least: f64) -> Option<Astray> {
    if a.len() < 3 || a.len() > MAX_ASTRAY_NODES || !joins(a, b) {
        return None;
    }
    let (of_a, of_b) = (area(a), area(b));
    // Also false for an area that is not a number.
    if !(of_a.abs() >= least && of_b.abs() >= least && of_a != 0.0 && of_b != 0.0) {
        return None;
    }
    let expected = (of_a.abs() * of_b.abs()).sqrt();
    let kept = |b: &[NodePoint]| area(&halfway(a, b)) * of_a.signum() / expected;
    let found = if of_a.signum() != of_b.signum() {
        Astray::Opposite
    } else if kept(b) < FOLDED {
        Astray::Elsewhere
    } else {
        return None;
    };
    let mut other = if found == Astray::Opposite { reversed(b) } else { b.to_vec() };
    let close = apart(a, b) * CLOSER;
    let whole = (0..other.len()).any(|_| {
        other.rotate_left(1);
        joins(a, &other) && apart(a, &other) <= close && kept(&other) >= WHOLE
    });
    whole.then_some(found)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use kurbo::Point;

    use super::*;

    const LEAST: f64 = 100.0;

    fn lines(points: &[(f64, f64)]) -> Vec<NodePoint> {
        points.iter().map(|&(x, y)| NodePoint::new(Point::new(x, y), NodeType::Line)).collect()
    }

    /// An E whose stem and arms are `w` wide.
    fn e(w: f64) -> Vec<NodePoint> {
        let (r, h) = (300.0 + w, 700.0);
        let mid = (h - w) / 2.0;
        lines(&[(0.0, 0.0), (r, 0.0), (r, w), (w, w), (w, mid), (r, mid), (r, mid + w), (w, mid + w), (w, h - w), (r, h - w), (r, h), (0.0, h)])
    }

    /// A circle of four curves.
    fn circle(r: f64) -> Vec<NodePoint> {
        let k = r * 0.5523;
        let on = |x, y| NodePoint::new(Point::new(x, y), NodeType::Curve);
        let off = |x, y| NodePoint::new(Point::new(x, y), NodeType::OffCurve);
        vec![
            off(r, k),
            off(k, r),
            on(0.0, r),
            off(-k, r),
            off(-r, k),
            on(-r, 0.0),
            off(-r, -k),
            off(-k, -r),
            on(0.0, -r),
            off(k, -r),
            off(r, -k),
            on(r, 0.0),
        ]
    }

    /// A circle of `n` straight sides.
    fn polygon(r: f64, n: usize) -> Vec<NodePoint> {
        let at = |i: usize| (i as f64 / n as f64 * std::f64::consts::TAU).sin_cos();
        lines(&(0..n).map(|i| (r * at(i).1, r * at(i).0)).collect::<Vec<_>>())
    }

    fn begun_at(mut list: Vec<NodePoint>, node: usize) -> Vec<NodePoint> {
        list.rotate_left(node);
        list
    }

    fn moved(mut list: Vec<NodePoint>, x: f64) -> Vec<NodePoint> {
        list.iter_mut().for_each(|n| n.point.x += x);
        list
    }

    /// The rule over the ways two drawings of a contour can be stored.
    #[test]
    fn only_a_contour_that_another_order_of_its_nodes_puts_right_is_astray() {
        let mut mixed = e(60.0);
        mixed[2].kind = NodeType::Curve;
        let sliver = |h: f64| lines(&[(0.0, 0.0), (400.0, 0.0), (400.0, h), (0.0, h)]);
        let bow = |h: f64| lines(&[(0.0, 0.0), (300.0, 300.0), (300.0, 0.0), (0.0, h)]);
        let far = |x: f64| lines(&[(0.0, 0.0), (400.0, 0.0), (400.0, x), (0.0, 400.0)]);
        let opposite = Some(Astray::Opposite);
        let elsewhere = Some(Astray::Elsewhere);
        let cases = [
            ("two weights", e(60.0), e(180.0), None),
            ("the other way round", e(60.0), reversed(&e(180.0)), opposite),
            ("the other way round, begun elsewhere", e(60.0), begun_at(reversed(&e(180.0)), 5), opposite),
            ("both the other way round", reversed(&e(60.0)), reversed(&e(180.0)), None),
            ("half a contour on", e(60.0), begun_at(e(60.0), 6), elsewhere),
            ("a square, one corner on", polygon(200.0, 4), begun_at(polygon(200.0, 4), 1), elsewhere),
            ("a circle of curves, a quarter on", circle(100.0), begun_at(circle(150.0), 3), elsewhere),
            ("a circle of curves, the other way round", circle(100.0), begun_at(reversed(&circle(150.0)), 1), opposite),
            ("a round shape, one point on", polygon(200.0, 16), begun_at(polygon(200.0, 16), 1), None),
            ("a shape that has collapsed", sliver(80.0), sliver(0.0), None),
            ("a shape that has collapsed a little past itself", sliver(80.0), sliver(-0.2), None),
            ("a shape that closes well past itself", sliver(80.0), sliver(-3.0), None),
            ("a shape crossed over itself, one half growing", bow(310.0), bow(290.0), None),
            ("a shape crossed over itself, the other way round", bow(310.0), reversed(&bow(310.0)), opposite),
            ("a hairline and a black stem, the other way round", sliver(20.0), begun_at(reversed(&sliver(200.0)), 3), opposite),
            // Begun at the mirrored node it could as well be a stem that is folded over.
            ("a hairline and a black stem, mirrored", sliver(20.0), reversed(&sliver(200.0)), None),
            ("a letter set further to the right", e(60.0), moved(e(180.0), 900.0), None),
            ("a letter set further to the right, the other way round", e(60.0), moved(reversed(&e(180.0)), 900.0), opposite),
            ("a corner pulled far away", far(400.0), far(30.0), None),
            ("other kinds of nodes", e(60.0), mixed, None),
            ("other numbers of nodes", e(60.0), polygon(200.0, 4), None),
            ("a coordinate that is no number", e(60.0), lines(&[(f64::NAN, 0.0); 12]), None),
            ("nothing", Vec::new(), Vec::new(), None),
        ];
        for (name, a, b, expected) in cases {
            assert_eq!(astray(&a, &b, LEAST), expected, "{name}");
            assert_eq!(astray(&b, &a, LEAST), expected, "{name}, from the other side");
        }
    }

    #[test]
    fn turning_round_moves_the_kinds_to_the_nodes_that_end_the_segments() {
        let mut half = circle(100.0);
        half.truncate(9);
        half.push(NodePoint::new(Point::new(100.0, 0.0), NodeType::Line));
        let back = reversed(&half);
        assert_eq!(reversed(&back), half);
        assert!((area(&back) + area(&half)).abs() < 1e-6, "{} {}", area(&back), area(&half));
    }
}
