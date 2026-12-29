//! How a corner component is turned, sheared and placed on the strokes beside its node.
//!
//! Ported from glyphsLib's `Lib/glyphsLib/filters/cornerComponents.py` at commit a8ceb23 (Apache
//! License 2.0), whose rules follow the output of the reference app's version 3.5; the arithmetic
//! on curves is that of fontTools' `Lib/fontTools/misc/bezierTools.py` (MIT), so that a place
//! halfway between two units rounds the same way. See `NOTICE`.
//!
//! Both strokes are read from the node outwards and measured along the curve. Each end of the
//! corner aims at the point of its stroke as far from the node as the end is from the corner's
//! origin; the corner turns as a whole by its alignment, and each end does the rest of the turning
//! itself, turned or sheared. Every loop here has a fixed number of steps.

use std::f64::consts::TAU;

use glyphcraft_geom::{Affine, PathSeg, Point, Vec2};

use crate::corner::CornerAlignment;
use crate::{Node, NodeKind, Path};

/// How many chords the length of a curve is measured with.
const LENGTH_CHORDS: u32 = 10;
/// How many times the place at a distance along a curve is corrected.
const LENGTH_STEPS: usize = 4;
/// The sine of the angle below which the two strokes run in one line. Between nodes on whole units
/// it is larger; below it, rounding would decide which way the path turns.
const STRAIGHT: f64 = 1e-12;
/// An end this close to a quarter turn, by its cosine, is not sheared.
const MIN_SHEAR_COS: f64 = 1e-4;
/// The sine of the angle up to which an end's segment runs along the end's line.
const ALONG_SIN: f64 = 0.5;

/// A curve's start, handles and end.
type Curve = [Point; 4];

/// The point of `c` at `t`.
fn curve_point([p1, p2, p3, p4]: Curve, t: f64) -> Point {
    let (t2, u) = (t * t, 1.0 - t);
    let u2 = u * u;
    let at = |a: f64, b: f64, c: f64, d: f64| u2 * u * a + 3.0 * (u2 * t * b + u * t2 * c) + t2 * t * d;
    Point::new(at(p1.x, p2.x, p3.x, p4.x), at(p1.y, p2.y, p3.y, p4.y))
}

/// The part of `c` between two of its parameters.
fn curve_part(c: Curve, from: f64, to: f64) -> Curve {
    let part = |[p1, p2, p3, p4]: [f64; 4]| {
        let c = (p2 - p1) * 3.0;
        let b = (p3 - p2) * 3.0 - c;
        let a = p4 - p1 - c - b;
        let step = to - from;
        let (step2, from2) = (step * step, from * from);
        let a1 = a * (step * step2);
        let b1 = (3.0 * a * from + b) * step2;
        let c1 = (2.0 * b * from + c + 3.0 * a * from2) * step;
        let d1 = a * (from * from2) + b * from2 + c * from + p1;
        let h1 = c1 / 3.0 + d1;
        [d1, h1, (b1 + c1) / 3.0 + h1, a1 + d1 + c1 + b1]
    };
    let [x1, x2, x3, x4] = part(c.map(|p| p.x));
    let [y1, y2, y3, y4] = part(c.map(|p| p.y));
    [Point::new(x1, y1), Point::new(x2, y2), Point::new(x3, y3), Point::new(x4, y4)]
}

/// The length of `c` as the reference app measures it: chords at even steps of `t`.
fn curve_length(c: Curve) -> f64 {
    let mut last = curve_point(c, 0.0);
    let mut length = 0.0;
    for i in 1..=LENGTH_CHORDS {
        let p = curve_point(c, f64::from(i) / f64::from(LENGTH_CHORDS));
        length += p.distance(last);
        last = p;
    }
    length
}

/// The parameter at `distance` along `c`: a first guess as if the length grew evenly with `t`,
/// moved halfway to where the length measured so far puts it, [`LENGTH_STEPS`] times. With handles
/// on the start node the guess can overshoot the curve's end, where glyphsLib goes on along the
/// curve's continuation; here it stops at the end.
fn curve_t(c: Curve, distance: f64) -> f64 {
    let length = curve_length(c);
    if distance >= length {
        return 1.0;
    }
    if distance <= 0.0 {
        return 0.0;
    }
    let mut t = distance / length;
    for _ in 0..LENGTH_STEPS {
        // `min` also turns what is not a number into 1.
        t = (t * (1.0 + distance / curve_length(curve_part(c, 0.0, t))) / 2.0).min(1.0);
    }
    t
}

/// A stroke beside the corner's node, read from the node outwards.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Stroke {
    Line(Point, Point),
    Curve(Curve),
}

impl Stroke {
    /// `seg` has to start at the corner's node. A quadratic curve is read as the cubic it equals,
    /// which has the same parameters.
    pub(crate) fn new(seg: PathSeg) -> Self {
        match seg {
            PathSeg::Line(l) => Self::Line(l.p0, l.p1),
            seg => {
                let c = seg.to_cubic();
                Self::Curve([c.p0, c.p1, c.p2, c.p3])
            }
        }
    }

    /// The direction from the node to the point `distance` along the stroke; along the stroke as it
    /// leaves the node when that is the node itself, and straight up when the stroke has no length.
    fn aim(self, distance: f64) -> Vec2 {
        let (start, tries) = match self {
            Self::Line(a, b) => (a, [b; 4]),
            Self::Curve(c) => {
                let [a, h1, h2, b] = c;
                (a, [curve_point(c, curve_t(c, distance)), h1, h2, b])
            }
        };
        tries.into_iter().find(|p| *p != start).map_or(Vec2::new(0.0, 1.0), |p| unit(p - start))
    }

    /// Whether the stroke is a curve no longer than `distance`.
    fn ends_within(self, distance: f64) -> bool {
        matches!(self, Self::Curve(c) if distance >= curve_length(c))
    }

    /// The parameter at `distance` along the stroke, for cutting a curve there.
    pub(crate) fn t_at(self, distance: f64) -> f64 {
        match self {
            Self::Line(..) => 0.0,
            Self::Curve(c) => curve_t(c, distance),
        }
    }

    /// The handles and end of the part of a curve between two of its parameters.
    pub(crate) fn part(self, from: f64, to: f64) -> Option<[Point; 3]> {
        let Self::Curve(c) = self else { return None };
        let [_, h1, h2, end] = curve_part(c, from, to);
        Some([h1, h2, end])
    }
}

/// Where the strokes are cut for a corner that [`CornerShape::place`] placed.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Cuts {
    /// How far along each curved stroke, incoming then outgoing, the cut is from the node.
    pub(crate) distances: (f64, f64),
    /// The corner reaches past the end of a curved stroke: the incoming one then runs straight to
    /// the corner's start, and the outgoing one is not cut.
    pub(crate) past: (bool, bool),
}

/// A corner's paths and anchors, measured from its origin until [`CornerShape::place`] puts them on
/// the node.
pub(crate) struct CornerShape {
    /// The open path spliced into the host path.
    pub(crate) path: Path,
    /// The other paths, added to the layer.
    pub(crate) others: Vec<Path>,
    /// The anchors `left` and `right`: what the start and the end of the path are fitted by in the
    /// place of the path's end nodes. A mirrored corner exchanges them with its ends.
    anchors: (Option<Point>, Option<Point>),
    /// What each end is fitted by, from the origin: its anchor, or its node.
    ends: (Vec2, Vec2),
    /// The corner's x and y axes; mirrored with it when it is mirrored to fit.
    axes: (Vec2, Vec2),
    mirror: Option<Affine>,
    /// −1 when the ends of an unaligned corner turn the other way.
    sign: f64,
}

impl CornerShape {
    /// Stray handles, off-curve nodes before a line node, are dropped from `path`, as the outline
    /// drops them.
    pub(crate) fn new(mut path: Path, others: Vec<Path>, left: Option<Point>, right: Option<Point>) -> Self {
        drop_stray_handles(&mut path.nodes);
        Self {
            path,
            others,
            anchors: (left, right),
            ends: (Vec2::ZERO, Vec2::ZERO),
            axes: (Vec2::new(1.0, 0.0), Vec2::new(0.0, 1.0)),
            mirror: None,
            sign: 1.0,
        }
    }

    /// Scales the corner; with one factor negative its paths run the other way round.
    pub(crate) fn scale(&mut self, scale: Vec2) {
        self.transform(Affine::scale_non_uniform(scale.x, scale.y));
        if scale.x * scale.y < 0.0 {
            self.reverse();
        }
    }

    /// Turns the direction of the corner's paths round, and exchanges its anchors with it.
    pub(crate) fn reverse(&mut self) {
        self.path.reverse();
        self.others.iter_mut().for_each(Path::reverse);
        self.anchors = (self.anchors.1, self.anchors.0);
    }

    fn transform(&mut self, by: Affine) {
        for n in self.path.nodes.iter_mut().chain(self.others.iter_mut().flat_map(|p| p.nodes.iter_mut())) {
            let p = by * n.point();
            (n.x, n.y) = (p.x, p.y);
        }
        self.anchors = (self.anchors.0.map(|p| by * p), self.anchors.1.map(|p| by * p));
    }

    pub(crate) fn first(&self) -> Point {
        self.path.nodes.first().map(Node::point).unwrap_or_default()
    }

    pub(crate) fn last(&self) -> Point {
        self.path.nodes.last().map(Node::point).unwrap_or_default()
    }

    /// Fits the corner to the strokes (incoming, outgoing) beside `node` and moves it there. Returns with
    /// the cuts what moved the corner as a whole: the mirroring, the turn and the slide onto the node, without
    /// what its ends did on their own.
    pub(crate) fn place(&mut self, alignment: CornerAlignment, node: Point, strokes: (Stroke, Stroke)) -> (Cuts, Affine) {
        let mut aims = (strokes.0.aim(self.first().to_vec2().hypot()), strokes.1.aim(self.last().to_vec2().hypot()));
        self.ends = self.fitted_by();
        if self.turns_the_other_way(aims) {
            // The corner is mirrored to fit; unaligned, its ends turn the other way instead.
            if alignment == CornerAlignment::Unaligned {
                self.sign = -1.0;
            } else {
                let angle = self.first().to_vec2().angle();
                let mirror = rotate(angle) * Affine::scale_non_uniform(1.0, -1.0) * rotate(-angle);
                self.transform(mirror);
                self.axes = (turned(mirror, self.axes.0), turned(mirror, self.axes.1));
                self.mirror = Some(mirror);
                self.ends = self.fitted_by();
            }
        }

        // Each end aims again, as far along its stroke as fitting it would leave it from the origin.
        let fit = self.end_fit(alignment, true, aims, true).unwrap_or(Affine::IDENTITY);
        let in_reach = (fit * self.first()).to_vec2().hypot();
        aims.0 = strokes.0.aim(in_reach);
        let fit = self.end_fit(alignment, false, aims, true).unwrap_or(Affine::IDENTITY);
        let out_reach = (fit * self.last()).to_vec2().hypot();
        aims.1 = strokes.1.aim(out_reach);

        let rotation = self.rotation(alignment, aims);
        for start in [true, false] {
            if let Some(fit) = self.end_fit(alignment, start, aims, false) {
                self.move_end(start, fit);
            }
        }
        let distances = (self.first().to_vec2().hypot(), self.last().to_vec2().hypot());
        let past = (strokes.0.ends_within(in_reach.max(distances.0)), strokes.1.ends_within(out_reach));
        let to = self.slide(alignment, node, rotation, aims);
        self.transform(to);
        (Cuts { distances, past }, to * self.mirror.unwrap_or(Affine::IDENTITY))
    }

    fn fitted_by(&self) -> (Vec2, Vec2) {
        (self.anchors.0.unwrap_or_else(|| self.first()).to_vec2(), self.anchors.1.unwrap_or_else(|| self.last()).to_vec2())
    }

    /// Whether the corner turns the other way from the host path. A path that runs straight on
    /// through the node turns as at an inside corner; a corner with an end at its origin turns as an
    /// outside one.
    fn turns_the_other_way(&self, aims: (Vec2, Vec2)) -> bool {
        let cross = aims.0.cross(aims.1);
        let host = if cross.abs() > STRAIGHT {
            cross
        } else if aims.0.dot(aims.1) < 0.0 {
            1.0
        } else {
            0.0
        };
        let own = if self.ends.0 == Vec2::ZERO || self.ends.1 == Vec2::ZERO { -1.0 } else { self.ends.0.cross(self.ends.1) };
        host * own < 0.0
    }

    /// How far the corner turns as a whole for its ends to point along `aims`.
    fn rotation(&self, alignment: CornerAlignment, aims: (Vec2, Vec2)) -> f64 {
        // An end at the origin points along the corner's y axis.
        let turn = |end: Vec2, aim: Vec2| turn_to(if end == Vec2::ZERO { self.axes.1 } else { end }, aim);
        let turns = (turn(self.ends.0, aims.0), turn(self.ends.1, aims.1));
        match alignment {
            CornerAlignment::Left => turns.1,
            CornerAlignment::Right => turns.0,
            CornerAlignment::Both if self.ends.0 == Vec2::ZERO || self.ends.1 == Vec2::ZERO => {
                // The corner's x axis goes to the middle of the two strokes.
                let (a, b) = (aims.0.angle(), aims.1.angle());
                a + half_turn(b - a) / 2.0 - self.axes.0.angle()
            }
            CornerAlignment::Both => turns.0 + half_turn(turns.1 - turns.0) / 2.0,
            CornerAlignment::Unused | CornerAlignment::Unaligned => 0.0,
        }
    }

    /// The indices of an end node and the node beside it.
    fn end_nodes(&self, start: bool) -> Option<(usize, usize)> {
        let last = self.path.nodes.len().checked_sub(1)?;
        if start { (last >= 1).then_some((0, 1)) } else { Some((last, last.checked_sub(1)?)) }
    }

    /// How the start (or the end) of the corner moves so that it points along its stroke, given what
    /// the corner turns as a whole; `None` when it stays. An end whose segment runs along the line
    /// from the origin to what it is fitted by turns, taking its handle with it; another is sheared
    /// along the corner's axis nearer to that line.
    fn end_fit(&self, alignment: CornerAlignment, start: bool, aims: (Vec2, Vec2), aiming: bool) -> Option<Affine> {
        let (end, beside) = self.end_nodes(start)?;
        let segment = self.path.nodes.get(beside)?.point() - self.path.nodes.get(end)?.point();
        if segment == Vec2::ZERO {
            return None;
        }
        let (anchor, towards, aim) = if start { (self.anchors.0, self.ends.0, aims.0) } else { (self.anchors.1, self.ends.1, aims.1) };
        let pivot = anchor.unwrap_or_default().to_vec2();
        let (turn, along) = if towards == Vec2::ZERO {
            (turn_to(self.axes.1, aim), true)
        } else {
            let whole = rotate(self.rotation(alignment, aims));
            let (mut line, mut segment) = (turned(whole, unit(towards)), turned(whole, unit(segment)));
            if aiming && pivot != Vec2::ZERO {
                // The reference app moves these directions as if they were points when it aims an end
                // the second time. glyphsLib keeps that because it moves the corners of real fonts.
                let by = self.anchor_offset(whole, pivot);
                line += by;
                segment += by;
            }
            (turn_to(line, aim), line.cross(segment).abs() < ALONG_SIN)
        };
        let turn = turn * self.sign;
        let fit = if along {
            rotate(turn)
        } else if turn.cos().abs() <= MIN_SHEAR_COS {
            return None;
        } else {
            let (x, y) = self.axes;
            shear_across(if y.dot(towards).abs() > x.dot(towards).abs() { y } else { x }, turn)
        };
        Some(Affine::translate(pivot) * fit * Affine::translate(-pivot))
    }

    /// What turning by `whole` about `anchor` instead of the origin adds. For a corner mirrored to
    /// fit, the reference app adds the anchor from before the mirroring, turned over the y axis.
    fn anchor_offset(&self, whole: Affine, anchor: Vec2) -> Vec2 {
        match self.mirror {
            None => anchor - turned(whole, anchor),
            Some(mirror) => {
                let a = turned(mirror, anchor);
                a + turned(whole * mirror, Vec2::new(-a.x, a.y))
            }
        }
    }

    fn move_end(&mut self, start: bool, fit: Affine) {
        let Some((end, beside)) = self.end_nodes(start) else { return };
        let handle = self.path.nodes.get(beside).filter(|n| !n.on_curve()).map(|_| beside);
        for i in std::iter::once(end).chain(handle) {
            if let Some(n) = self.path.nodes.get_mut(i) {
                let p = fit * n.point();
                (n.x, n.y) = (p.x, p.y);
            }
        }
    }

    /// Where the corner goes, turned by `rotation`: its origin on the node, then slid along the stroke the
    /// corner is aligned to until the other end's anchor is on the line towards that end's aim.
    fn slide(&self, alignment: CornerAlignment, node: Point, rotation: f64, aims: (Vec2, Vec2)) -> Affine {
        let mut to = Affine::translate(node.to_vec2()) * rotate(rotation);
        // An end at the origin slides nothing.
        let along = |end: Vec2, aim: Vec2| if end == Vec2::ZERO { Vec2::ZERO } else { aim };
        let (incoming, outgoing) = (along(self.ends.0, aims.0), along(self.ends.1, aims.1));
        let slide = match alignment {
            CornerAlignment::Left => self.anchors.0.map(|a| (a, outgoing, incoming)),
            CornerAlignment::Right => self.anchors.1.map(|a| (a, incoming, outgoing)),
            _ => None,
        };
        if let Some((anchor, along, onto)) = slide
            && let Some(distance) = distance_to_line(to * anchor, along, node, onto)
        {
            to = Affine::translate(along * distance) * to;
        }
        to
    }
}

/// How far `point` moves along `direction` to land on the line through `origin` along `line`;
/// `None` when the two run the same way.
fn distance_to_line(point: Point, direction: Vec2, origin: Point, line: Vec2) -> Option<f64> {
    let denominator = direction.cross(line);
    (denominator.abs() > 1e-9).then(|| (origin - point).cross(line) / denominator)
}

fn unit(v: Vec2) -> Vec2 {
    let length = v.hypot();
    Vec2::new(v.x / length, v.y / length)
}

fn turned(by: Affine, v: Vec2) -> Vec2 {
    (by * v.to_point()).to_vec2()
}

/// `angle` less whole turns, at most half a turn either way.
fn half_turn(angle: f64) -> f64 {
    angle - TAU * (angle / TAU).round_ties_even()
}

/// The angle that turns `v` to point along `direction`.
fn turn_to(v: Vec2, direction: Vec2) -> f64 {
    half_turn(direction.angle() - v.angle())
}

/// A rotation whose sine and cosine are exact at quarter turns.
fn rotate(angle: f64) -> Affine {
    let snap = |v: f64| {
        if v.abs() < 1e-15 {
            0.0
        } else if v.abs() > 1.0 - 1e-15 {
            v.signum()
        } else {
            v
        }
    };
    let (s, c) = (snap(angle.sin()), snap(angle.cos()));
    Affine::new([c, s, -s, c, 0.0, 0.0])
}

/// Shears across the unit vector `axis` so that it turns by `angle`; points keep their distance
/// along the axis.
fn shear_across(axis: Vec2, angle: f64) -> Affine {
    let (Vec2 { x, y }, k) = (axis, angle.tan());
    Affine::new([1.0 - k * x * y, k * x * x, -k * y * y, 1.0 + k * x * y, 0.0, 0.0])
}

fn drop_stray_handles(nodes: &mut Vec<Node>) {
    let mut out: Vec<Node> = Vec::with_capacity(nodes.len());
    for n in nodes.drain(..) {
        if n.kind == NodeKind::Line {
            while out.last().is_some_and(|p| !p.on_curve()) {
                out.pop();
            }
        }
        out.push(n);
    }
    *nodes = out;
}
