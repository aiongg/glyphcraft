//! A corner or the end of a stroke that is drawn in a path, taken out of it and stored as the shape that the fitting
//! ([`glyphcraft_model::corner`], [`glyphcraft_model::attach`]) puts back: the way there of `cornerComponent.fromSelection`
//! and `capComponent.fromSelection` ([`super::make_shape`]).
//!
//! - The drawing is a [`Run`] of nodes, from the one where it leaves the outline to the one where it comes back.
//! - The lines beside a **corner** meet in the plain corner. The corner glyph has it at (0, 0) and is drawn as for the left
//!   foot of a stem, whatever corner it was made from: turned so that the level edge runs to the right, and for a corner
//!   where that edge ends (a right foot, a left head) mirrored and drawn the other way round.
//! - The fitting turns a corner by its last node, which therefore has to lie on the level edge, ahead of the corner. A drawing
//!   that ends before it, at the tip of a serif, gets one more node there.
//! - The sides beside a **stroke end** are extended to the end line: level where the drawing stands on two feet or on a flat
//!   edge, else at right angles to the stroke, at the farthest point of the drawing. Beside a bent side the end line joins
//!   the ends of the drawing. The cap glyph has the line on its x axis, `node1` at (0, 0) and `node2` at its other end.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use glyphcraft_geom::{Line, Piece, Point, Rect, Segment, Vec2};
use glyphcraft_model::{Anchor, Layer, Node, NodeKind, Path, Shape};

use super::node::reversed;
use super::shape_places::spend;

/// Why nodes make no shape.
pub(super) type Reason = &'static str;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Corner,
    Cap,
}

/// Nodes of one path that follow each other, handles included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Run {
    pub shape: usize,
    pub first: usize,
    pub count: usize,
    /// For a corner: the level edge begins there in the direction of the path; else it ends there, and the shape is mirrored.
    pub leaves: bool,
}

/// The lines beside a corner meet at this many degrees at least; those beside a stroke end run alike within [`ALIKE`].
const APART: f64 = 20.0;
const ALIKE: f64 = 45.0;
/// Nodes of a drawing this close to the farthest one stand on the same level.
const LEVEL: f64 = 1.0;
/// How far the node that is added to a corner lies ahead of it, where there is room.
const AHEAD: f64 = 10.0;
/// A corner glyph ends this far ahead of its corner at least.
const LEAST_AHEAD: f64 = 0.5;
/// A drawing that keeps this close to the plain outline is none.
const NOTHING: f64 = 0.01;
/// Stored coordinates are rounded to this many parts of a unit, as files write them.
const PARTS: f64 = 1000.0;
/// Points looked at on each piece of a curve to tell two outlines apart.
const SAMPLES: usize = 24;
/// What the nearest place on a piece takes to find, in work units.
const NEAREST_WORK: usize = 100;

impl Run {
    /// The indices of the nodes on a path of `len` nodes.
    pub fn nodes(&self, len: usize) -> impl Iterator<Item = usize> + use<> {
        let first = self.first;
        (0..self.count).filter_map(move |k| first.checked_add(k)?.checked_rem(len))
    }

    pub fn last(&self, len: usize) -> Option<usize> {
        self.nodes(len).last()
    }

    pub fn meets(&self, other: &Run, len: usize) -> bool {
        self.shape == other.shape && {
            let own: BTreeSet<usize> = self.nodes(len).collect();
            other.nodes(len).any(|n| own.contains(&n))
        }
    }

    /// The run of the on-curve nodes in `chosen`; handles among them are passed over.
    pub fn of(path: &Path, shape: usize, chosen: &BTreeSet<usize>) -> Result<Run, Reason> {
        const ONE: Reason = "the nodes have to follow each other: select the whole drawing, from the one side to the other";
        let on: Vec<(usize, bool)> = path.nodes.iter().enumerate().filter(|(_, n)| n.on_curve()).map(|(i, _)| (i, chosen.contains(&i))).collect();
        let picked = on.iter().filter(|(_, picked)| *picked).count();
        if picked < 2 {
            return Err("select at least two nodes: the drawing with the two nodes where it joins the plain outline");
        }
        if picked == on.len() {
            return Err("every node of the path is selected: leave the outline that the drawing sits on");
        }
        let before = |i: usize| if i > 0 { on.get(i - 1) } else { on.last().filter(|_| path.closed) };
        let mut starts = on.iter().enumerate().filter(|(i, (_, picked))| *picked && !before(*i).is_some_and(|(_, picked)| *picked));
        let (Some((at, &(first, _))), None) = (starts.next(), starts.next()) else { return Err(ONE) };
        let last = on.get((at + picked - 1).checked_rem(on.len()).unwrap_or(0)).ok_or(ONE)?.0;
        let ends = |i: usize| Some(i) == on.first().map(|n| n.0) || Some(i) == on.last().map(|n| n.0);
        if !path.closed && (ends(first) || ends(last)) {
            return Err("the drawing reaches the end of an open path: it needs an outline on both sides");
        }
        let count = if last >= first { last - first + 1 } else { (path.nodes.len() - first).saturating_add(last + 1) };
        Ok(Run { shape, first, count, leaves: true })
    }
}

/// A path with its segments, gone through once.
pub(super) struct Drawn<'l> {
    pub path: &'l Path,
    segments: Vec<Segment>,
    ending: HashMap<usize, usize>,
    starting: HashMap<usize, usize>,
}

impl<'l> Drawn<'l> {
    pub fn of(path: &'l Path) -> Drawn<'l> {
        let segments = path.segments();
        let ending = segments.iter().enumerate().map(|(i, s)| (s.end, i)).collect();
        let starting = segments.iter().enumerate().map(|(i, s)| (s.start, i)).collect();
        Drawn { path, segments, ending, starting }
    }

    fn point(&self, node: usize) -> Option<Point> {
        self.path.nodes.get(node).map(Node::point)
    }

    /// The segments before and after `run`.
    fn sides(&self, run: &Run) -> Option<(&Segment, &Segment)> {
        let last = run.last(self.path.nodes.len())?;
        Some((self.segments.get(*self.ending.get(&run.first)?)?, self.segments.get(*self.starting.get(&last)?)?))
    }

    /// What `run` is drawn as: the end of a stroke where the outline comes and goes along two sides that run alike, else a
    /// corner.
    pub fn kind(&self, run: &Run) -> Result<Kind, Reason> {
        const LOST: Reason = "the drawing needs an outline on both sides";
        let (arrives, leaves) = self.sides(run).ok_or(LOST)?;
        let way = |points: Vec<Point>, from: Point| points.into_iter().find(|p| *p != from).and_then(|p| unit(p - from));
        let mut before = controls(arrives.pieces.last().ok_or(LOST)?);
        before.reverse();
        let after = controls(leaves.pieces.first().ok_or(LOST)?);
        let back = before.first().copied().and_then(|from| way(before, from));
        let on = after.first().copied().and_then(|from| way(after, from));
        let (back, on) = back.zip(on).ok_or(LOST)?;
        Ok(if back.dot(on) >= ALIKE.to_radians().cos() { Kind::Cap } else { Kind::Corner })
    }

    /// Where the plain outline has its nodes in place of `run`: one for a corner, two for a stroke end.
    pub fn plain(&self, run: &Run, kind: Kind) -> Result<Vec<Point>, Reason> {
        const LOST: Reason = "the drawing needs an outline on both sides";
        let (arrives, leaves) = self.sides(run).ok_or(LOST)?;
        let len = self.path.nodes.len();
        let start = self.point(run.first).ok_or(LOST)?;
        let end = run.last(len).and_then(|n| self.point(n)).ok_or(LOST)?;
        let sides = (straight(arrives), straight(leaves));
        let mut points: Vec<Point> = run.nodes(len).filter_map(|n| self.path.nodes.get(n)).map(Node::point).collect();
        if !points.iter().all(|p| p.x.is_finite() && p.y.is_finite()) {
            return Err("a coordinate is not a number");
        }
        let hosts = match (kind, sides) {
            (Kind::Corner, (Some(a), Some(b))) => vec![corner(a, b)?],
            (Kind::Corner, _) => return Err("the outline beside the selected nodes has to be straight on both sides to meet in a corner"),
            (Kind::Cap, (Some(a), Some(b))) => {
                let on: Vec<Point> = run.nodes(len).filter_map(|n| self.path.nodes.get(n)).filter(|n| n.on_curve()).map(Node::point).collect();
                stroke_end(a, b, &on)?.to_vec()
            }
            (Kind::Cap, _) if start.distance(end) > LEVEL => vec![start, end],
            (Kind::Cap, _) => return Err("the drawing begins and ends at one point: it has no width to sit on"),
        };
        let mut line = vec![start];
        line.extend(&hosts);
        line.push(end);
        // What lies between two nodes counts too: a slanted cut has both of its own on the sides.
        let before_last = run.nodes(len).take(run.count.saturating_sub(1));
        let pieces = before_last.filter_map(|n| self.segments.get(*self.starting.get(&n)?)).flat_map(|s| &s.pieces);
        points.extend(pieces.flat_map(|piece| [0.25, 0.5, 0.75].map(|t| piece.eval(t))));
        let near =
            |p: &Point| line.windows(2).any(|w| matches!(w, [a, b] if Piece::Line(Line::new(*a, *b)).nearest(*p).is_some_and(|(d, _)| d <= NOTHING)));
        if points.iter().all(near) {
            return Err("nothing is drawn there: the outline is plain already");
        }
        Ok(hosts)
    }

    /// Whether the corner drawn by `run` ends before its level edge goes on ahead of `host`, so that its shape needs one more
    /// node there. The shape has it in all masters or in none.
    pub fn falls_short(&self, run: &Run, host: Point) -> Option<bool> {
        Some(self.end_ahead(run, host)? < LEAST_AHEAD)
    }

    /// How far the end of the drawing on the level edge lies ahead of `host`.
    fn end_ahead(&self, run: &Run, host: Point) -> Option<f64> {
        let end = if run.leaves { run.last(self.path.nodes.len())? } else { run.first };
        let x = (self.point(end)? - host).dot(self.level(run, host)?);
        Some(if run.leaves { x } else { -x })
    }

    /// How long the level edge of a corner is from the end of its drawing, or from `host`, on to the point `next`.
    pub fn room(&self, run: &Run, host: Point, next: Point) -> Option<f64> {
        let x = (next - host).dot(self.level(run, host)?);
        Some(if run.leaves { x } else { -x } - self.end_ahead(run, host)?.max(0.0))
    }

    /// The unit vector along the level edge of the corner at `host`, in the direction of the path.
    fn level(&self, run: &Run, host: Point) -> Option<Vec2> {
        let (arrives, leaves) = self.sides(run)?;
        let along = if run.leaves { self.point(leaves.end)? - host } else { host - self.point(arrives.start)? };
        unit(along)
    }

    /// `run` with the next node of the level edge, where that only divides the edge, no farther than [`AHEAD`] from the corner
    /// at `host`: Decompose Corner leaves the end of a shape there.
    pub fn with_divider(&self, run: &Run, host: Point) -> Option<Run> {
        let len = self.path.nodes.len();
        let node = self.next(run)?;
        let (arrives, leaves) = (self.segments.get(*self.ending.get(&node)?)?, self.segments.get(*self.starting.get(&node)?)?);
        let (a, b) = (straight(arrives)?, straight(leaves)?);
        let divides = (a.p1 - a.p0).cross(b.p1 - b.p0).abs() <= NOTHING * (a.p1 - a.p0).hypot().max((b.p1 - b.p0).hypot())
            && (a.p1 - a.p0).dot(b.p1 - b.p0) > 0.0;
        let outside = |n: usize| run.nodes(len).all(|own| own != n);
        if !divides || !outside(node) || self.point(node)?.distance(host) > AHEAD + NOTHING {
            return None;
        }
        let edge = if run.leaves { arrives } else { leaves };
        let count = run.count.checked_add(edge.handles.len())?.checked_add(1)?;
        Some(Run { first: if run.leaves { run.first } else { node }, count, ..*run })
    }

    /// The node at the far end of the level edge.
    pub fn next(&self, run: &Run) -> Option<usize> {
        let (arrives, leaves) = self.sides(run)?;
        Some(if run.leaves { leaves.end } else { arrives.start })
    }

    /// `run` as the glyph of a shape, with its anchors; `hosts` are the nodes that take its place, and `ahead` is how far beyond
    /// the drawing the node lies that a corner needs where it falls short ([`Drawn::falls_short`]).
    pub fn stored(&self, run: &Run, kind: Kind, hosts: &[Point], ahead: Option<f64>) -> Option<(Path, Vec<Anchor>)> {
        let host = *hosts.first()?;
        let along = match kind {
            Kind::Corner => self.level(run, host)?,
            Kind::Cap => unit(*hosts.get(1)? - host)?,
        };
        let mirrored = kind == Kind::Corner && !run.leaves;
        let mut nodes = Vec::with_capacity(run.count.saturating_add(1));
        for n in run.nodes(self.path.nodes.len()) {
            let from = self.path.nodes.get(n)?;
            let d = from.point() - host;
            let x = d.dot(along);
            // The name, the data and the kind of join go along with the node.
            nodes.push(Node { x: part(if mirrored { -x } else { x }), y: part(along.cross(d)), ..from.clone() });
        }
        let mut path = Path::new(false, nodes);
        if mirrored {
            path = reversed(&path).ok()?;
        }
        if let Some(first) = path.nodes.first_mut() {
            first.kind = NodeKind::Line;
        }
        let anchors = match kind {
            Kind::Corner => {
                if let Some(ahead) = ahead {
                    let end = path.nodes.last()?.x.max(0.0);
                    path.nodes.push(Node::new(part(end + ahead), 0.0, NodeKind::Line));
                }
                vec![Anchor::new("origin", 0.0, 0.0)]
            }
            Kind::Cap => vec![Anchor::new("node1", 0.0, 0.0), Anchor::new("node2", part(host.distance(*hosts.get(1)?)), 0.0)],
        };
        Some((path, anchors))
    }
}

/// How far beyond its drawing the shape of a corner ends, by the least room it has on a level edge ([`Drawn::room`]).
pub(super) fn ahead(edge: f64) -> f64 {
    if edge >= 4.0 { (edge / 4.0).min(AHEAD).floor() } else { edge / 2.0 }
}

fn unit(v: Vec2) -> Option<Vec2> {
    let length = v.hypot();
    (length.is_finite() && length > 0.0).then(|| v / length)
}

fn part(v: f64) -> f64 {
    // Adding zero makes a negative zero a plain one.
    (v * PARTS).round() / PARTS + 0.0
}

fn straight(segment: &Segment) -> Option<Line> {
    match segment.pieces.as_slice() {
        [Piece::Line(line)] if line.p0 != line.p1 => Some(*line),
        _ => None,
    }
}

/// Where the line that arrives and the one that leaves meet, each extended towards the other.
fn corner(arrives: Line, leaves: Line) -> Result<Point, Reason> {
    const NONE: Reason = "the lines beside the selected nodes do not meet in a corner in front of them";
    let (a, b) = unit(arrives.p1 - arrives.p0).zip(unit(leaves.p1 - leaves.p0)).ok_or(NONE)?;
    if a.cross(b).abs() < APART.to_radians().sin() {
        if a.dot(b) > 0.0 {
            return Err(NONE);
        }
        return Err("the lines beside the selected nodes run alike and do not meet in a corner: make a stroke end of them");
    }
    let at = arrives.crossing_point(leaves).ok_or(NONE)?;
    if (at - arrives.p0).dot(a) <= 0.0 || (leaves.p1 - at).dot(b) <= 0.0 {
        return Err(NONE);
    }
    Ok(at)
}

/// Where the sides of a stroke, extended, meet its end line. `on` holds the nodes of the drawing.
fn stroke_end(arrives: Line, leaves: Line, on: &[Point]) -> Result<[Point; 2], Reason> {
    const UNLIKE: Reason = "the outline beside the selected nodes does not run alike on both sides, as at the end of a stroke";
    let (a, b) = unit(arrives.p1 - arrives.p0).zip(unit(leaves.p0 - leaves.p1)).ok_or(UNLIKE)?;
    if a.dot(b) < ALIKE.to_radians().cos() {
        return Err(UNLIKE);
    }
    let out = unit(a + b).ok_or(UNLIKE)?;
    let axis = if out.y.abs() >= out.x.abs() { Vec2::new(0.0, out.y.signum()) } else { Vec2::new(out.x.signum(), 0.0) };
    let far = |way: Vec2| on.iter().map(|p| p.to_vec2().dot(way)).fold(f64::NEG_INFINITY, f64::max);
    let lowest = far(axis);
    let mut feet = on.iter().filter(|p| p.to_vec2().dot(axis) >= lowest - LEVEL);
    let level = feet.next().is_some_and(|first| feet.any(|p| p.distance(*first) > LEVEL));
    let way = if level { axis } else { out };
    let height = far(way);
    let onto = |from: Point, along: Vec2| {
        let slope = along.dot(way);
        (slope > 0.1).then(|| from + along * ((height - from.to_vec2().dot(way)) / slope))
    };
    let (p1, p2) = onto(arrives.p1, a).zip(onto(leaves.p0, b)).ok_or(UNLIKE)?;
    if (p2 - p1).dot(leaves.p0 - arrives.p1) <= 0.0 || p1.distance(p2) <= LEVEL {
        return Err("the two sides meet before the end of the drawing");
    }
    Ok([p1, p2])
}

/// `layer` with plain nodes in place of `runs`, at `hosts`, and the first new node of each run. `None` when a run is not on it.
pub(super) fn without(layer: &Layer, runs: &[Run], hosts: &[Vec<Point>]) -> Option<(Layer, Vec<usize>)> {
    let mut out = layer.clone();
    let mut at = vec![0usize; runs.len()];
    let shapes: BTreeSet<usize> = runs.iter().map(|r| r.shape).collect();
    for shape in shapes {
        let Some(Shape::Path(path)) = out.shapes.get_mut(shape) else { return None };
        let len = path.nodes.len();
        let mut taken: BTreeMap<usize, usize> = BTreeMap::new();
        for (k, run) in runs.iter().enumerate().filter(|(_, r)| r.shape == shape) {
            for n in run.nodes(len) {
                if taken.insert(n, k).is_some() {
                    return None;
                }
            }
        }
        let mut done = BTreeSet::new();
        let mut nodes = Vec::with_capacity(len);
        for (n, node) in path.nodes.iter().enumerate() {
            let Some(&k) = taken.get(&n) else {
                nodes.push(node.clone());
                continue;
            };
            if !done.insert(k) {
                continue;
            }
            *at.get_mut(k)? = nodes.len();
            // The first node still ends the segment before the drawing.
            let mut kind = path.nodes.get(runs.get(k)?.first)?.kind;
            for p in hosts.get(k)? {
                nodes.push(Node::new(p.x, p.y, kind));
                kind = NodeKind::Line;
            }
        }
        path.nodes = nodes;
    }
    Some((out, at))
}

// ── Two drawings compared ───────────────────────────────────────────────────────────────────────

fn controls(piece: &Piece) -> Vec<Point> {
    match piece {
        Piece::Line(l) => vec![l.p0, l.p1],
        Piece::Quad(q) => vec![q.p0, q.p1, q.p2],
        Piece::Cubic(c) => vec![c.p0, c.p1, c.p2, c.p3],
    }
}

fn has_length(piece: &Piece) -> bool {
    controls(piece).windows(2).any(|w| w.first() != w.last())
}

/// What the paths of two layers draw, side by side.
pub(super) struct Compared {
    a: Vec<Piece>,
    b: Vec<Piece>,
    /// The pieces that only the one has. Those that both have are not looked at one by one.
    only_a: Vec<Piece>,
    only_b: Vec<Piece>,
}

impl Compared {
    /// `None` when `work` is spent, which is then 0, here and in the other functions.
    pub fn of(a: &[Shape], b: &[Shape], work: &mut usize) -> Option<Compared> {
        let pieces = |shapes: &[Shape]| -> Vec<Piece> {
            let paths = shapes.iter().filter_map(|s| if let Shape::Path(p) = s { Some(p) } else { None });
            paths.flat_map(|p| p.segments()).flat_map(|s| s.pieces).collect()
        };
        Compared::between(pieces(a), pieces(b), work)
    }

    /// Two drawings by their pieces, in whatever order. Pieces without a length count for nothing.
    pub fn between(mut a: Vec<Piece>, mut b: Vec<Piece>, work: &mut usize) -> Option<Compared> {
        a.retain(has_length);
        b.retain(has_length);
        spend(work, a.len().saturating_add(b.len())).then_some(())?;
        let key = |piece: &Piece| -> Vec<(u64, u64)> { controls(piece).iter().map(|p| ((p.x + 0.0).to_bits(), (p.y + 0.0).to_bits())).collect() };
        let mut count: HashMap<Vec<(u64, u64)>, usize> = HashMap::new();
        for piece in &b {
            *count.entry(key(piece)).or_default() += 1;
        }
        let mut only_a = Vec::new();
        for piece in &a {
            match count.get_mut(&key(piece)) {
                Some(n) if *n > 0 => *n -= 1,
                _ => only_a.push(*piece),
            }
        }
        let mut only_b = Vec::new();
        for piece in &b {
            if let Some(n) = count.get_mut(&key(piece)).filter(|n| **n > 0) {
                *n -= 1;
                only_b.push(*piece);
            }
        }
        Some(Compared { a, b, only_a, only_b })
    }

    /// How far apart the two are at most: the largest distance from a point of the one to the other. `None` also when a point is
    /// not a number.
    pub fn off(&self, work: &mut usize) -> Option<f64> {
        let every = |_: &Piece| true;
        Some(farthest(&self.only_a, &self.b, every, work)?.max(farthest(&self.only_b, &self.a, every, work)?))
    }

    /// Whether each curve of the one lies within `limit` of curves of its own kind on the other: a quadratic one that comes out
    /// cubic or as lines can keep its place and still is another outline.
    pub fn same_curves(&self, limit: f64, work: &mut usize) -> Option<bool> {
        let kinds: [fn(&Piece) -> bool; 2] = [|p| matches!(p, Piece::Quad(_)), |p| matches!(p, Piece::Cubic(_))];
        for (from, to) in [(&self.only_a, &self.b), (&self.only_b, &self.a)] {
            for kind in kinds {
                if farthest(from, to, kind, work)? > limit {
                    return Some(false);
                }
            }
        }
        Some(true)
    }
}

/// The largest distance from a point of the pieces `from` to the nearest of `to`, by those that `takes` picks: 0 where `from` has
/// none, and without end where only `to` has none. Pieces without a length count for nothing.
pub(super) fn farthest(from: &[Piece], to: &[Piece], takes: impl Fn(&Piece) -> bool, work: &mut usize) -> Option<f64> {
    let takes = |p: &&Piece| has_length(p) && takes(p);
    let from: Vec<&Piece> = from.iter().filter(takes).collect();
    if from.is_empty() {
        return Some(0.0);
    }
    spend(work, to.len().saturating_add(1)).then_some(())?;
    let boxes: Vec<(Rect, &Piece)> = to.iter().filter(takes).map(|p| Some((p.bounds()?, p))).collect::<Option<_>>()?;
    let mut most = 0.0f64;
    for piece in from {
        for i in 0..=SAMPLES {
            let p = piece.eval(i as f64 / SAMPLES as f64);
            if !(p.x.is_finite() && p.y.is_finite()) || !spend(work, boxes.len().saturating_add(1)) {
                return None;
            }
            let mut least = f64::INFINITY;
            for (bounds, piece) in &boxes {
                let outside = Vec2::new((bounds.x0 - p.x).max(p.x - bounds.x1).max(0.0), (bounds.y0 - p.y).max(p.y - bounds.y1).max(0.0));
                if outside.hypot() < least {
                    spend(work, NEAREST_WORK).then_some(())?;
                    least = least.min(piece.nearest(p)?.0);
                }
            }
            most = most.max(least);
        }
    }
    Some(most)
}

#[cfg(test)]
#[path = "drawn_shape_tests.rs"]
mod tests;
