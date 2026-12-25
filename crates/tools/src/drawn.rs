//! The line the Pencil drew last, kept as the hand drew it, so that Smoothing can still change it
//! (`docs/spec/03a` § 5).

use glyphcraft_geom::fit::{fit_polyline, smoothing_accuracy};
use glyphcraft_geom::{Point, round_point};
use glyphcraft_model::{Node, NodeKind, Path};

use crate::geometry::dist;
use crate::pencil::{MIN_SAMPLE, ends_cleared, nodes_of};

/// Most smoothings whose nodes are kept to tell the line by.
const MAX_MADE: usize = 128;
/// How far a node may lie from where it was put, in units.
const SAME: f64 = 1e-3;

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
        let cleared;
        let way = if self.closed {
            &self.way
        } else {
            cleared = ends_cleared(&self.way, self.unit * accuracy.max(MIN_SAMPLE));
            &cleared
        };
        let nodes = nodes_of(&fit_polyline(way, self.unit * accuracy, self.closed), self.closed);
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
