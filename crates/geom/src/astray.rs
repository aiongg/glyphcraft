//! Closed contours that blend node by node and are ruined between two drawings all the same: one
//! runs the other way round than its counterpart, or begins so far from where its counterpart does
//! that what lies between them folds.
//!
//! The measure is the area halfway. Two contours that belong together keep theirs: of 90,000 pairs in
//! Oswald, Inter and Newsreader all but the ones with a wrong first point keep more than 0.6 of it,
//! nearly all more than 0.9. A contour is only called astray when another first point (or, for one
//! that runs the other way, turning it round) keeps the area and brings the nodes far closer to their
//! counterparts. So an unusual pair that no such change helps is left alone.
//!
//! A counter that closes past itself changes the sign of its area too, and its nodes can stand
//! exactly where those of a contour stand that was turned round and begins at the mirrored node. Only
//! the size tells the two apart: what has closed past itself is thin.

use kurbo::Vec2;

use crate::contour_match::contour;
use crate::segment::{NodePoint, NodeType};

/// What the halfway contour keeps of the area at most when a first point is called wrong.
const FOLDED: f64 = 0.6;
/// What it has to keep once the contour is put right.
const WHOLE: f64 = 0.9;
/// The squared distances between counterparts, put right, are at most this share of what they were.
const CLOSER: f64 = 0.25;
/// What closes past itself is thin: across the mirror it measures at most this share of its length.
const SLIM: f64 = 0.5;
/// A contour that is its counterpart mirrored was turned round, and did not close past itself, when
/// both measure at least this share of the em across the mirror,
const THICK: f64 = 0.05;
/// and the smaller at least this share of the larger.
const ALIKE: f64 = 0.5;
/// Most nodes of a contour that is looked at: trying every first point takes quadratic time.
pub const MAX_ASTRAY_NODES: usize = 1_000;

/// The area below which a contour is not looked at, in a font of `upem` units to the em: a square
/// whose side is a hundredth of the em.
fn least_area(upem: f64) -> f64 {
    (upem * 0.01).powi(2)
}

/// How a contour is stored against its counterpart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Astray {
    /// It runs the other way round, so the contour turns inside out between the two.
    Opposite,
    /// It runs the same way and begins at another node, so the contour folds between the two.
    Elsewhere,
    /// It is thin and its nodes stand mirrored: it closes past itself, or it runs the other way round.
    Flipped,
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

fn middle(list: &[NodePoint]) -> Vec2 {
    list.iter().fold(Vec2::ZERO, |sum, n| sum + n.point.to_vec2()) / list.len().max(1) as f64
}

/// The squared distances between the nodes of `a` and their counterparts, each contour seen from the
/// middle of its nodes, added up.
fn apart(a: &[NodePoint], b: &[NodePoint]) -> f64 {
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

/// Whether `b` is `a` mirrored (`close`: how far apart the nodes may stand at most) and so thin across
/// the mirror that it may as well have closed past itself.
fn closed_past_itself(a: &[NodePoint], b: &[NodePoint], close: f64, upem: f64) -> bool {
    let (of_a, of_b) = (middle(a), middle(b));
    // The mirror, at any angle, that brings the nodes closest.
    let (cos, sin) = a.iter().zip(b).fold((0.0, 0.0), |(cos, sin), (x, y)| {
        let (p, q) = (x.point.to_vec2() - of_a, y.point.to_vec2() - of_b);
        (cos + p.x * q.x - p.y * q.y, sin + p.x * q.y + p.y * q.x)
    });
    let across = Vec2::from_angle((-sin).atan2(-cos) / 2.0);
    let mirrored: Vec<NodePoint> = b
        .iter()
        .map(|n| {
            let v = n.point.to_vec2();
            NodePoint::new((v - across * (2.0 * v.dot(across))).to_point(), n.kind)
        })
        .collect();
    if apart(a, &mirrored) > close {
        return false;
    }
    let extent = |list: &[NodePoint], along: Vec2| {
        let at = list.iter().map(|n| n.point.to_vec2().dot(along));
        let (low, high) = at.fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), v| (low.min(v), high.max(v)));
        high - low
    };
    let (thin, thick, long) = {
        let (x, y) = (extent(a, across), extent(b, across));
        let thinner = if x <= y { a } else { b };
        (x.min(y), x.max(y), extent(thinner, Vec2::new(-across.y, across.x)))
    };
    thin <= long * SLIM && !(thin >= upem * THICK && thin >= thick * ALIKE)
}

/// Whether [`astray`] looks at the closed contour at all, in a font of `upem` units to the em.
pub fn judged(list: &[NodePoint], upem: f64) -> bool {
    // Also false for an area that is not a number.
    (3..=MAX_ASTRAY_NODES).contains(&list.len()) && area(list).abs() >= least_area(upem).max(f64::MIN_POSITIVE)
}

/// What is wrong with the way the closed contours `a` and `b` are stored against each other.
/// `None` for contours that do not join node by node, those that are not [`judged`] in a font of
/// `upem` units to the em, and those that no other first point or direction puts right.
pub fn astray(a: &[NodePoint], b: &[NodePoint], upem: f64) -> Option<Astray> {
    if !joins(a, b) || !judged(a, upem) || !judged(b, upem) {
        return None;
    }
    let (of_a, of_b) = (area(a), area(b));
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
    match found {
        _ if !whole => None,
        Astray::Opposite if closed_past_itself(a, b, close, upem) => Some(Astray::Flipped),
        found => Some(found),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use kurbo::Point;

    use super::*;

    const UPEM: f64 = 1_000.0;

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
        let flipped = Some(Astray::Flipped);
        let counter = |w: f64, h: f64| lines(&[(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)]);
        let upright = |w: f64| lines(&[(0.0, 0.0), (w, 0.0), (w, 700.0), (0.0, 700.0)]);
        // Its sides lie at an angle of 60 degrees; `w` is measured square to the long ones.
        let slanted = |w: f64| lines(&[(0.0, 0.0), (200.0, 346.4), (200.0 - w * 0.866, 346.4 + w * 0.5), (-w * 0.866, w * 0.5)]);
        // As `path.reverseContours` leaves it: turned round, with the first node it had.
        let turned = |list: Vec<NodePoint>| begun_at(reversed(&list), list.len() - 1);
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
            ("a counter that closes past itself by a third", counter(400.0, 20.0), counter(400.0, -7.0), flipped),
            ("a narrower one", counter(300.0, 10.0), counter(300.0, -5.0), flipped),
            ("a short one", counter(100.0, 30.0), counter(100.0, -12.0), flipped),
            ("a high one", counter(400.0, 80.0), counter(400.0, -27.0), flipped),
            ("an upright one", upright(80.0), upright(-40.0), flipped),
            ("a slanted one", slanted(20.0), slanted(-8.0), flipped),
            ("a dot, turned round", circle(20.0), begun_at(reversed(&circle(40.0)), 1), opposite),
            ("a square dot, turned round", counter(40.0, 40.0), turned(counter(80.0, 80.0)), opposite),
            ("a stem, turned round", upright(80.0), turned(upright(140.0)), opposite),
            ("a stem, turned round and begun at the mirrored node", upright(80.0), reversed(&upright(140.0)), opposite),
            ("a thin stem, turned round", upright(20.0), turned(upright(30.0)), opposite),
            ("a circle, turned round at its first node", circle(100.0), begun_at(reversed(&circle(150.0)), 1), opposite),
            ("a letter, turned round at its first node", e(60.0), turned(e(180.0)), opposite),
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
            assert_eq!(astray(&a, &b, UPEM), expected, "{name}");
            assert_eq!(astray(&b, &a, UPEM), expected, "{name}, from the other side");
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
