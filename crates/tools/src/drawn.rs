//! The line the Pencil drew last, kept as the hand drew it, so that Smoothing can still change it
//! (`docs/spec/03a` § 5). `path.drawFreehand` makes its line here too.
//!
//! The line is fitted with cubic curves between its sharp turns, which stay corners, and gets nodes at its extremes as
//! `path.addExtremes` adds them.

use glyphcraft_geom::fit::{fit_polyline, smoothing_accuracy};
use glyphcraft_geom::{BezPath, PathEl, Point, round_point};
use glyphcraft_model::{Node, NodeKind, Path};
use glyphcraft_pathops::{self as po, ExtremesOptions, add_extremes};

use crate::geometry::dist;
use crate::pencil::{MIN_SAMPLE, ends_cleared, nodes_of};
use crate::spaced::spaced;

/// Most smoothings whose nodes are kept to tell the line by.
const MAX_MADE: usize = 128;
/// How many times the accuracy of the smoothing the line may stray from the hand, so that its tremor gets no nodes.
const CALM: f64 = 2.5;
/// The nearest two nodes are set, in screen points. Corners stay where the hand turned.
const APART: f64 = 14.0;
/// How far a node may lie from where it was put, in units.
const SAME: f64 = 1e-3;
/// How far before and after a position, along the line and in screen points, its two directions are read. Shorter, and the
/// hand's tremor turns as sharply as a corner; longer, and a small round bend does.
const CORNER_ARM: f64 = 8.0;
/// The smallest turn between the two directions that is a corner, in degrees.
const CORNER_DEGREES: f64 = 60.0;
/// How many times as far the directions are read beside the place where a closed line comes back to its start: the hand
/// doesn't hit it exactly, and the small step there is no corner.
const SEAM: f64 = 2.0;

/// A line drawn by hand.
#[derive(Clone, Debug)]
pub struct Drawn {
    /// The positions of the hand.
    way: Vec<Point>,
    closed: bool,
    /// Font units in one screen point when it was drawn.
    unit: f64,
    /// The nodes it got, by smoothing, the latest last.
    made: Vec<(f64, Vec<Node>)>,
}

impl Drawn {
    pub fn new(way: Vec<Point>, closed: bool, unit: f64) -> Self {
        Self { way, closed, unit, made: Vec::new() }
    }

    pub fn closed(&self) -> bool {
        self.closed
    }

    /// The nodes with `smoothing`, 0 to 100, fitted to the positions of the hand; `None` when they are too few for a path.
    pub fn draw(&mut self, smoothing: f64) -> Option<Vec<Node>> {
        if let Some(at) = self.made.iter().position(|(s, _)| *s == smoothing) {
            let made = self.made.remove(at);
            self.made.push(made);
        } else {
            let nodes = self.fit(smoothing)?;
            if self.made.len() >= MAX_MADE {
                self.made.remove(0);
            }
            self.made.push((smoothing, nodes));
        }
        self.made.last().map(|(_, nodes)| nodes.clone())
    }

    fn fit(&self, smoothing: f64) -> Option<Vec<Node>> {
        let accuracy = smoothing_accuracy(smoothing);
        let within = self.unit * accuracy * CALM;
        let near = self.unit * accuracy.max(MIN_SAMPLE);
        let way = if self.closed { without_overshoot(&self.way, self.unit * CORNER_ARM) } else { &self.way };
        let corners = corners(way, self.closed, self.unit * CORNER_ARM, accuracy);
        let fitted = match corners.first() {
            None if self.closed => fit_polyline(way, within, true),
            None => fit_polyline(&ends_cleared(way, near), within, false),
            Some(&first) => {
                // A closed line is fitted from its first corner round to the same corner.
                let (way, cuts): (Vec<Point>, Vec<usize>) = if self.closed {
                    let round = way.iter().cycle().skip(first).take(way.len() + 1).copied().collect();
                    (round, corners.iter().map(|c| c.saturating_sub(first)).chain([way.len()]).collect())
                } else {
                    (way.to_vec(), [0].into_iter().chain(corners).chain([way.len().saturating_sub(1)]).collect())
                };
                let mut out = BezPath::new();
                for pair in cuts.windows(2) {
                    let &[from, to] = pair else { continue };
                    let run = ends_cleared(way.get(from..=to).unwrap_or_default(), near);
                    let run = fit_polyline(&run, within, false);
                    let goes_on = !out.is_empty();
                    out.extend(run.elements().iter().filter(|el| !(goes_on && matches!(el, PathEl::MoveTo(_)))).copied());
                }
                out
            }
        };
        let nodes = spaced(with_extremes(nodes_of(&fitted, self.closed), self.closed), self.closed, way, self.unit * APART);
        let least = if self.closed { 1 } else { 2 };
        (nodes.len() >= 2 && nodes.iter().filter(|n| n.on_curve()).count() >= least).then_some(nodes)
    }

    /// The smoothing `path` was drawn with, when it is this line and nobody has touched its nodes. `step` is the grid of the
    /// font, which its nodes were rounded to.
    pub fn smoothing_of(&self, path: &Path, step: f64) -> Option<f64> {
        if path.closed != self.closed {
            return None;
        }
        // Handles of quadratic curves are the engine's.
        let quadratic = path.nodes.iter().any(|n| n.kind == NodeKind::QCurve);
        let counts = |n: &&Node| !quadratic || n.on_curve();
        let stands: Vec<Point> = path.nodes.iter().filter(counts).map(Node::point).collect();
        let same = |a: &Point, b: &Point| dist(*a, *b) <= SAME;
        let is = |nodes: &[Node]| {
            let put: Vec<Point> = nodes.iter().filter(counts).map(|n| round_point(n.point(), step)).collect();
            // A closed line drawn as a hole was turned round, and kept its first node.
            put.len() == stands.len()
                && (put.iter().zip(&stands).all(|(a, b)| same(a, b))
                    || (self.closed
                        && put.first().zip(stands.first()).is_some_and(|(a, b)| same(a, b))
                        && put.iter().skip(1).rev().zip(stands.iter().skip(1)).all(|(a, b)| same(a, b))))
        };
        self.made.iter().rev().find(|(_, nodes)| is(nodes)).map(|(smoothing, _)| *smoothing)
    }
}

/// A closed line whose end lies within `reach` of its start, up to where it comes nearest to it: what the hand drew past
/// it goes.
fn without_overshoot(way: &[Point], reach: f64) -> &[Point] {
    let mut way = way;
    while let [first, _, .., before, last] = way
        && dist(*last, *first) <= reach
        && dist(*before, *first) < dist(*last, *first)
        && let Some((_, shorter)) = way.split_last()
    {
        way = shorter;
    }
    way
}

/// The positions of `way`, in order, where the line turns sharply: by [`CORNER_DEGREES`] or more between the directions
/// `arm` units before and after it, and also with an arm as many times longer as the fit is looser than one screen point, so
/// that more smoothing evens out small kinks. Of positions nearer to each other than `arm` the sharpest counts. The ends of an open
/// line have no corners beside them.
fn corners(way: &[Point], closed: bool, arm: f64, accuracy: f64) -> Vec<usize> {
    let line = Measured::new(way, closed);
    let mut found: Vec<(usize, f64, f64)> = Vec::new();
    for (i, (&p, &at)) in way.iter().zip(&line.at).enumerate() {
        let to_end = at.min(line.length - at);
        if !closed && to_end < arm {
            continue;
        }
        let seam = if closed && to_end < arm * SEAM { SEAM } else { 1.0 };
        let turn = line.turn(p, at, arm * seam);
        if turn < CORNER_DEGREES || line.turn(p, at, arm * accuracy.max(1.0)) < CORNER_DEGREES {
            continue;
        }
        match found.last_mut() {
            Some(last) if at - last.1 < arm => {
                if turn > last.2 {
                    *last = (i, at, turn);
                }
            }
            _ => found.push((i, at, turn)),
        }
    }
    if closed
        && let [first, .., last] = found.as_slice()
        && first.1 + line.length - last.1 < arm
    {
        if first.2 < last.2 {
            found.remove(0);
        } else {
            found.pop();
        }
    }
    found.into_iter().map(|(i, ..)| i).collect()
}

/// A line with the way from its start to each of its positions.
struct Measured<'a> {
    way: &'a [Point],
    closed: bool,
    at: Vec<f64>,
    length: f64,
}

impl<'a> Measured<'a> {
    fn new(way: &'a [Point], closed: bool) -> Self {
        let mut length = 0.0;
        let mut before = way.first().copied();
        let mut at = Vec::with_capacity(way.len());
        for p in way {
            length += before.map_or(0.0, |q| dist(q, *p));
            before = Some(*p);
            at.push(length);
        }
        if closed && let (Some(first), Some(last)) = (way.first(), way.last()) {
            length += dist(*last, *first);
        }
        Self { way, closed, at, length }
    }

    /// The place `s` units from the start: round a closed line again, held to the ends of an open one.
    fn place(&self, s: f64) -> Option<Point> {
        let s = if self.closed && self.length > 0.0 { s.rem_euclid(self.length) } else { s.max(0.0).min(self.length) };
        let i = self.at.partition_point(|at| *at <= s).saturating_sub(1);
        let (from, start) = (*self.way.get(i)?, *self.at.get(i)?);
        let to = self.way.get(i + 1).or(if self.closed { self.way.first() } else { None }).copied().unwrap_or(from);
        let piece = dist(from, to);
        Some(if piece > 0.0 { from.lerp(to, ((s - start) / piece).min(1.0)) } else { from })
    }

    /// The angle in degrees by which the line turns at `p`, `at` units from its start, read `arm` units to either side, at
    /// most a quarter of a closed line.
    fn turn(&self, p: Point, at: f64, arm: f64) -> f64 {
        let arm = if self.closed { arm.min(self.length / 4.0) } else { arm };
        let (Some(before), Some(after)) = (self.place(at - arm), self.place(at + arm)) else { return 0.0 };
        let (a, b) = (p - before, after - p);
        a.cross(b).atan2(a.dot(b)).abs().to_degrees()
    }
}

/// `nodes` with nodes at the extremes of the curves, or as they are where none can be added.
fn with_extremes(nodes: Vec<Node>, closed: bool) -> Vec<Node> {
    let kind = |k: NodeKind| match k {
        NodeKind::Line => po::NodeKind::Line,
        NodeKind::Curve => po::NodeKind::Curve,
        NodeKind::QCurve => po::NodeKind::QCurve,
        NodeKind::OffCurve => po::NodeKind::OffCurve,
    };
    let contour = po::Contour::new(closed, nodes.iter().map(|n| po::Node { smooth: n.smooth, ..po::Node::new(n.point(), kind(n.kind)) }).collect());
    let Ok(added) = add_extremes(&contour, None, ExtremesOptions { force: false, grid: 0.0, min_segment: None }) else { return nodes };
    let back = |n: &po::Node| {
        let kind = match n.kind {
            po::NodeKind::Line => NodeKind::Line,
            po::NodeKind::Curve => NodeKind::Curve,
            po::NodeKind::QCurve => NodeKind::QCurve,
            po::NodeKind::OffCurve => NodeKind::OffCurve,
        };
        let mut node = Node::new(n.point.x, n.point.y, kind);
        node.smooth = n.smooth;
        node
    };
    added.nodes.iter().map(back).collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    #[test]
    fn a_drawn_line_is_known_by_its_nodes_until_one_is_moved() {
        let way: Vec<Point> = (0..200).map(|i| Point::new(f64::from(i) * 3.0, 60.0 * (f64::from(i) / 14.0).sin() + f64::from(i % 3))).collect();
        let mut line = Drawn::new(way, false, 1.0);
        let on = |nodes: &[Node]| nodes.iter().filter(|n| n.on_curve()).count();
        let (close, calm) = (line.draw(0.0).unwrap(), line.draw(100.0).unwrap());
        assert!(on(&calm) < on(&close), "{} and {} nodes", on(&calm), on(&close));
        let rounded = |nodes: &[Node]| {
            let mut nodes = nodes.to_vec();
            for n in &mut nodes {
                (n.x, n.y) = (n.x.round(), n.y.round());
            }
            Path::new(false, nodes)
        };
        assert_eq!(line.smoothing_of(&rounded(&close), 1.0), Some(0.0), "after an undo too");
        let mut path = rounded(&calm);
        assert_eq!(line.smoothing_of(&path, 1.0), Some(100.0));
        path.nodes[1].x += 1.0;
        assert_eq!(line.smoothing_of(&path, 1.0), None);
    }
}
