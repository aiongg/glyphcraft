//! Super-smooth nodes: on-curve nodes at which the outline has one tangent and one curvature, or
//! where a curve runs out of a straight segment without a bump.
//!
//! The state is [`crate::NodeInfo::super_smooth`]. It is independent of `smooth`, and a node keeps
//! it whatever its neighbours become. The node's own coordinates stay the ones the person drew;
//! the outline uses the **effective place**, worked out each time from the node's two handles and
//! the handles after them: the point on the line between its two handles where the curvature of
//! both segments is equal ([`glyphcraft_geom::joint::harmonize_node`]). The handles do not move, so:
//! - two super-smooth nodes that follow one another do not affect each other;
//! - an affine map of the drawing maps the effective places with it, so a component can be resolved
//!   before or after its transform;
//! - the nodes stay as many as they are, so masters that match go on matching.
//!
//! Between a straight segment and a cubic one the effective place is on the straight segment, as far
//! before the drawn node as the node's handle is beyond it: the curve begins there and runs to the
//! same handle, which by then is twice as long, so its curvature where it leaves the line is a
//! quarter of what it was.
//!
//! Only these nodes have an effective place ([`Path::effective_place`] says why another has none).
//! Another is drawn where it is, as the ordinary node it is.
//!
//! Which place a reader uses:
//! - Whatever uses the outline goes through [`Path::resolved`] or a function that calls it:
//!   [`Path::to_bez`], [`Path::to_contour`], [`resolved_shapes`], [`Layer::resolved`].
//! - Whatever edits nodes, or shows them for editing, reads the nodes as they are, and
//!   [`Path::to_drawn_bez`] for the path through them.
//! - An edit that splits or rewrites a curve and keeps its look starts from [`Path::settled`].
//!
//! Resolving clears the state, since an effective place must not be resolved again: what is
//! interpolated from effective places is no longer balanced exactly, and is an ordinary outline.

use std::borrow::Cow;

use glyphcraft_geom::joint::{Joint, Unchanged, harmonize_node};
use glyphcraft_geom::{CubicBez, Point};

use crate::{Layer, Node, NodeKind, Path, Shape};

/// Why a node has no effective place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoPlace {
    /// The node is a handle, ends an open path, or has a straight or quadratic segment beside it.
    NotBetweenCurves,
    /// One of the node's handles has no length.
    NoHandle,
    /// The curves bend to opposite sides at the node, so their curvatures differ in sign.
    Inflection,
    /// No place on the line between the handles will do: one of the curves is straight at the
    /// node, or so nearly that the node would end up at its handle ([`MIN_SHARE`]).
    NoSolution,
    /// The handle beside the straight segment doesn't continue it.
    NotInLine,
    /// The straight segment is too short for the curve to begin earlier on it.
    LineTooShort,
}

/// The least share of the line between the two handles that either side of an effective place
/// takes. A far handle that stands off the tangent by a rounding error alone would otherwise pull
/// the node onto its handle. A share, unlike a distance, is the same after an affine map.
pub const MIN_SHARE: f64 = 0.1;

/// The most of a straight segment that a curve takes from one end; half as much when the other end takes some too.
const LINE_SHARE: f64 = 0.9;

/// How far off the straight segment's line a handle may be and still continue it, in units: what rounding to the grid
/// leaves on a slanted line.
const HANDLE_OFF: f64 = 1.5;

/// A node where a straight segment meets a cubic one.
struct LineEnd {
    /// The place of the node at the other end of the straight segment, and its index.
    from: Point,
    other: usize,
    /// The node's handle of the curve.
    handle: Point,
}

/// How far off the line between its handles a place may be and count as on it, as a share of the line.
const ON_LINE: f64 = 1e-6;

impl NoPlace {
    pub fn message(self) -> &'static str {
        match self {
            Self::NotBetweenCurves => "the node is not between two curves, or a line and a curve",
            Self::NotInLine => "the handle does not continue the straight line",
            Self::LineTooShort => "the straight line is too short",
            Self::NoHandle => "a handle of the node has no length",
            Self::Inflection => "the two curves bend to opposite sides at the node",
            Self::NoSolution => "one curve is straight at the node, or nearly so, and the other is not",
        }
    }
}

impl Node {
    /// Whether the node is marked super-smooth ([`crate::super_smooth`]).
    pub fn is_super_smooth(&self) -> bool {
        self.info.stored().is_some_and(|info| info.super_smooth)
    }

    /// Marks the node super-smooth, or takes the mark away.
    pub fn set_super_smooth(&mut self, on: bool) {
        if self.is_super_smooth() != on {
            self.info.super_smooth = on;
            self.info.tidy();
        }
    }
}

impl Path {
    pub fn has_super_smooth(&self) -> bool {
        self.nodes.iter().any(Node::is_super_smooth)
    }

    /// The node `by` places after `at` (before it, when negative), round a closed path.
    pub(crate) fn beside(&self, at: usize, by: isize) -> Option<&Node> {
        let to = at.checked_add_signed(by).filter(|to| *to < self.nodes.len());
        let to = match to {
            Some(to) => to,
            None if self.closed => {
                let len = isize::try_from(self.nodes.len()).ok()?;
                usize::try_from(isize::try_from(at).ok()?.checked_add(by)?.checked_rem_euclid(len)?).ok()?
            }
            None => return None,
        };
        self.nodes.get(to)
    }

    /// The two cubic segments that meet at the node `at`, whether it is marked or not. `None` when
    /// it is not an on-curve node between two of them.
    pub fn joint(&self, at: usize) -> Option<Joint> {
        let on = |by| self.beside(at, by).filter(|n| n.on_curve());
        let handle = |by| self.beside(at, by).filter(|n| !n.on_curve()).map(Node::point);
        let node = on(0).filter(|n| n.kind == NodeKind::Curve)?.point();
        let next = on(3).filter(|n| n.kind == NodeKind::Curve)?.point();
        Some(Joint {
            before: CubicBez::new(on(-3)?.point(), handle(-2)?, handle(-1)?, node),
            after: CubicBez::new(node, handle(1)?, handle(2)?, next),
        })
    }

    /// The straight segment and the cubic one that meet at the node `at`.
    fn line_end(&self, at: usize) -> Option<LineEnd> {
        let on = |by| self.beside(at, by).filter(|n| n.on_curve());
        let handle = |by| self.beside(at, by).filter(|n| !n.on_curve()).map(Node::point);
        let node = on(0)?;
        let place = |by: isize| {
            let len = isize::try_from(self.nodes.len()).ok()?;
            usize::try_from(isize::try_from(at).ok()?.checked_add(by)?.checked_rem_euclid(len)?).ok()
        };
        // The line comes to the node and a curve leaves it.
        if node.kind == NodeKind::Line
            && let (Some(from), Some(near), Some(_), Some(next)) = (on(-1), handle(1), handle(2), on(3))
            && next.kind == NodeKind::Curve
        {
            return Some(LineEnd { from: from.point(), other: place(-1)?, handle: near });
        }
        // A curve comes to the node and the line leaves it.
        if node.kind == NodeKind::Curve
            && let (Some(from), Some(near), Some(_), Some(_)) = (on(1), handle(-1), handle(-2), on(-3))
            && from.kind == NodeKind::Line
        {
            return Some(LineEnd { from: from.point(), other: place(1)?, handle: near });
        }
        None
    }

    /// Whether the node `at` lies between a straight segment and a cubic one.
    pub fn line_joint(&self, at: usize) -> bool {
        self.line_end(at).is_some()
    }

    /// Where the curve begins on the straight segment at the node `at`.
    fn line_place(&self, at: usize, end: &LineEnd) -> Result<Point, NoPlace> {
        let node = self.nodes.get(at).ok_or(NoPlace::NotBetweenCurves)?.point();
        let line = node - end.from;
        let long = line.hypot();
        if !(long > 0.0 && long.is_finite()) {
            return Err(NoPlace::LineTooShort);
        }
        let ahead = line / long;
        let arm = end.handle - node;
        let reach = arm.dot(ahead);
        if arm.cross(ahead).abs() > HANDLE_OFF {
            return Err(NoPlace::NotInLine);
        }
        if !(reach > 0.0 && reach.is_finite()) {
            return Err(NoPlace::NoHandle);
        }
        let shared = self.nodes.get(end.other).is_some_and(Node::is_super_smooth) && self.line_end(end.other).is_some();
        if reach > long * if shared { LINE_SHARE / 2.0 } else { LINE_SHARE } {
            return Err(NoPlace::LineTooShort);
        }
        Ok(node - ahead * reach)
    }

    /// Where the outline passes the node `at` when it is super-smooth, whether it is marked or not.
    pub fn effective_place(&self, at: usize) -> Result<Point, NoPlace> {
        let Some(joint) = self.joint(at) else {
            let end = self.line_end(at).ok_or(NoPlace::NotBetweenCurves)?;
            return self.line_place(at, &end);
        };
        let (from, to) = (joint.before.p2, joint.after.p1);
        let line = to - from;
        // The far handles on opposite sides of the line through the near ones.
        if line.cross(joint.before.p1 - from) * line.cross(joint.after.p2 - from) < 0.0 {
            return Err(NoPlace::Inflection);
        }
        let place = harmonize_node(joint).map_err(|e| match e {
            Unchanged::NotAJoint => NoPlace::NoHandle,
            Unchanged::StraightSide
            | Unchanged::NoFarHandleDirection
            | Unchanged::NoSolution
            | Unchanged::AtExtreme
            | Unchanged::NoExtreme
            | Unchanged::ShapeChanges => NoPlace::NoSolution,
        })?;
        // Two curves that are both straight at the node leave it where it is, on the line or off it.
        let (at, span) = (place.node() - from, line.hypot2());
        let share = at.dot(line) / span;
        let on_the_line = at.cross(line).abs() <= ON_LINE * span;
        if on_the_line && (MIN_SHARE..=1.0 - MIN_SHARE).contains(&share) { Ok(place.node()) } else { Err(NoPlace::NoSolution) }
    }

    /// The path as the outline has it: the super-smooth nodes at their effective places, as
    /// ordinary nodes. One that has none stays where it is.
    pub fn resolved(&self) -> Cow<'_, Path> {
        self.placed(false)
    }

    /// The path with its super-smooth nodes drawn at their effective places, still super-smooth.
    /// The outline is the same, and stays so when a curve beside such a node is split exactly: that
    /// keeps the curvature at the node, so the node is where the curvatures are equal already. For
    /// edits that change how a curve is written and not how it looks. When the new handles are
    /// rounded or refitted, the place moves about as far as they do.
    pub fn settled(&self) -> Cow<'_, Path> {
        self.placed(true)
    }

    fn placed(&self, keep_marks: bool) -> Cow<'_, Path> {
        if !self.has_super_smooth() {
            return Cow::Borrowed(self);
        }
        let mut out = self.clone();
        for (at, node) in out.nodes.iter_mut().enumerate().filter(|(_, n)| n.is_super_smooth()) {
            // A curve's beginning on a line is worked out from the drawn node, so while the mark stays the node does too.
            if keep_marks && self.line_joint(at) {
                continue;
            }
            node.set_super_smooth(keep_marks);
            if let Ok(to) = self.effective_place(at) {
                node.move_to(to);
                node.smooth = true;
            }
        }
        Cow::Owned(out)
    }
}

fn marked(shapes: &[Shape]) -> bool {
    shapes.iter().any(|s| matches!(s, Shape::Path(p) if p.has_super_smooth()))
}

fn resolve(shapes: &mut [Shape]) {
    for shape in shapes {
        if let Shape::Path(p) = shape
            && let Cow::Owned(new) = p.resolved()
        {
            *p = new;
        }
    }
}

/// `shapes` with their paths as the outline has them ([`Path::resolved`]).
pub fn resolved_shapes(shapes: &[Shape]) -> Cow<'_, [Shape]> {
    if !marked(shapes) {
        return Cow::Borrowed(shapes);
    }
    let mut out = shapes.to_vec();
    resolve(&mut out);
    Cow::Owned(out)
}

impl Layer {
    /// The layer with the paths of its drawing and its background as the outline has them
    /// ([`Path::resolved`]).
    pub fn resolved(&self) -> Cow<'_, Layer> {
        let behind = self.info.background.as_ref().is_some_and(|b| marked(&b.shapes));
        if !behind && !marked(&self.shapes) {
            return Cow::Borrowed(self);
        }
        let mut out = self.clone();
        resolve(&mut out.shapes);
        if behind && let Some(background) = &mut out.info.background {
            resolve(&mut background.shapes);
        }
        Cow::Owned(out)
    }
}

#[cfg(test)]
#[path = "super_smooth_tests.rs"]
mod tests;
