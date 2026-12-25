//! A node between two cubic segments: its curvature on both sides, and the place on the line
//! between its two handles where they are equal. `glyphcraft_pathops::tension` has the operations
//! that change handles; a super-smooth node (`glyphcraft_model::super_smooth`) is drawn where
//! [`harmonize_node`] puts it.

use kurbo::{CubicBez, Point, Vec2};

/// Lengths and heights below this, in font units, count as zero.
pub const EPS: f64 = 1e-9;

/// Signed curvature at one end of a segment and its rate of change per unit of length, both
/// measured in the segment's own direction (positive curvature turns left).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curvature {
    pub curvature: f64,
    pub rate: f64,
}

/// Curvature of `c` at its first node. `None` when the first handle has no length.
pub fn curvature_at_start(c: CubicBez) -> Option<Curvature> {
    let d1 = (c.p1 - c.p0) * 3.0;
    let d2 = ((c.p2 - c.p1) - (c.p1 - c.p0)) * 6.0;
    curvature(d1, d2, third(c))
}

/// Curvature of `c` at its last node. `None` when the last handle has no length.
pub fn curvature_at_end(c: CubicBez) -> Option<Curvature> {
    let d1 = (c.p3 - c.p2) * 3.0;
    let d2 = ((c.p3 - c.p2) - (c.p2 - c.p1)) * 6.0;
    curvature(d1, d2, third(c))
}

/// The third derivative of `c`, the same everywhere along it.
fn third(c: CubicBez) -> Vec2 {
    ((c.p3 - c.p2) - (c.p2 - c.p1) * 2.0 + (c.p1 - c.p0)) * 6.0
}

/// κ = d1×d2 / |d1|³ and dκ/ds = (d1×d3 / |d1|³ − 3 (d1×d2)(d1·d2) / |d1|⁵) / |d1|.
fn curvature(d1: Vec2, d2: Vec2, d3: Vec2) -> Option<Curvature> {
    let speed = d1.hypot();
    if !(speed > EPS && speed.is_finite()) {
        return None;
    }
    let k = d1.cross(d2) / speed.powi(3);
    let dk = (d1.cross(d3) / speed.powi(3) - 3.0 * d1.cross(d2) * d1.dot(d2) / speed.powi(5)) / speed;
    (k.is_finite() && dk.is_finite()).then_some(Curvature { curvature: k, rate: dk })
}

/// A node between two cubic segments: `before` ends at it, `after` starts at it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Joint {
    pub before: CubicBez,
    pub after: CubicBez,
}

impl Joint {
    pub fn node(&self) -> Point {
        self.before.p3
    }

    /// The curvature on both sides of the node.
    pub fn curvatures(&self) -> Option<(Curvature, Curvature)> {
        Some((curvature_at_end(self.before)?, curvature_at_start(self.after)?))
    }

    pub fn finite(&self) -> bool {
        finite_cubic(self.before) && finite_cubic(self.after)
    }
}

/// Why a joint is left as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unchanged {
    /// The two segments do not meet at one node, or a handle at the node has no length.
    NotAJoint,
    /// One side is straight at the node (its far handle lies on the tangent) and the other is
    /// not, so no handle or node position gives both the same curvature.
    StraightSide,
    /// A far handle has no length, so it has no direction to change along (order G3).
    NoFarHandleDirection,
    /// No far handle lengths within reach equalise the rates of curvature change (order G3).
    NoSolution,
    /// The node is at an extreme already: both its handles are level or upright.
    AtExtreme,
    /// Neither curve has an extreme beside the node.
    NoExtreme,
    /// With the node at the extreme the curves would run elsewhere.
    ShapeChanges,
}

impl Unchanged {
    /// Whether a node a command found by itself may well be like this, so that a drawing where every node is needs no change.
    pub fn is_usual(self) -> bool {
        matches!(self, Self::AtExtreme | Self::NoExtreme | Self::ShapeChanges)
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::NotAJoint => "the node is not between two curve segments with handles",
            Self::StraightSide => "one side is straight at the node and the other is not",
            Self::NoFarHandleDirection => "a neighboring handle has no length",
            Self::NoSolution => "no handle lengths give the same rate of curvature change on both sides",
            Self::AtExtreme => "the node is at an extreme already",
            Self::NoExtreme => "there is no extreme beside the node",
            Self::ShapeChanges => "the curve would change its shape with the node at the extreme",
        }
    }
}

/// The handle lengths and stand-offs of a joint, measured on the line `u` through `on`.
pub struct Frame {
    /// The tangent direction, from the incoming handle towards the outgoing one.
    pub u: Vec2,
    /// How far the far handles stand off the tangent line (absolute values).
    pub before_height: f64,
    pub after_height: f64,
}

pub fn frame(j: &Joint, on: Point) -> Result<Frame, Unchanged> {
    let gap = (j.before.p3 - j.after.p0).hypot();
    if gap.is_nan() || gap > EPS {
        return Err(Unchanged::NotAJoint);
    }
    let u = unit(j.after.p1 - j.before.p2).ok_or(Unchanged::NotAJoint)?;
    Ok(Frame { u, before_height: u.cross(j.before.p1 - on).abs(), after_height: u.cross(j.after.p2 - on).abs() })
}

/// The share of the handle span that goes to the incoming side: the curvatures `2h / 3a²` are
/// equal when `a / b = √h₁ / √h₂`. `Ok(None)`: both sides are straight at the node already.
pub fn split(f: &Frame, span: f64) -> Result<Option<f64>, Unchanged> {
    let tiny = EPS * span.max(1.0);
    match (f.before_height > tiny, f.after_height > tiny) {
        (false, false) => Ok(None),
        (true, true) => {
            let (s1, s2) = (f.before_height.sqrt(), f.after_height.sqrt());
            Ok(Some(span * s1 / (s1 + s2)))
        }
        _ => Err(Unchanged::StraightSide),
    }
}

/// Moves the node along the line between its two handles, which stay put, to where the
/// curvature on both sides is equal.
pub fn harmonize_node(j: Joint) -> Result<Joint, Unchanged> {
    let (a, b) = (j.before.p2, j.after.p1);
    let span = (b - a).hypot();
    if !((j.node() - a).hypot() > EPS && (b - j.node()).hypot() > EPS) {
        return Err(Unchanged::NotAJoint);
    }
    let f = frame(&j, a)?;
    let Some(first) = split(&f, span)? else { return Ok(j) };
    let node = a + f.u * first;
    let out =
        Joint { before: CubicBez::new(j.before.p0, j.before.p1, j.before.p2, node), after: CubicBez::new(node, j.after.p1, j.after.p2, j.after.p3) };
    if out.finite() { Ok(out) } else { Err(Unchanged::NoSolution) }
}

pub fn unit(v: Vec2) -> Option<Vec2> {
    let len = v.hypot();
    (len > EPS && len.is_finite()).then(|| v / len)
}

pub fn finite_cubic(c: CubicBez) -> bool {
    [c.p0, c.p1, c.p2, c.p3].iter().all(|p| p.x.is_finite() && p.y.is_finite())
}
