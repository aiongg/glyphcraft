//! Corner components fitted into outlines.
//!
//! The fitting (`corner_fit`) is ported from glyphsLib `filters/cornerComponents.py` (Apache-2.0,
//! commit a8ceb23), whose rules follow the output of the reference app's version 3.5. The way corners
//! are spliced into a node list is based on fontc `glyphs-reader/src/corner_components.rs`
//! (Apache-2.0, commit 4504578); see `NOTICE`.
//!
//! A corner component is a `Corner` hint on a layer: it names a corner glyph (`_corner.serif`)
//! and the node of a path it sits on, with a scale and an alignment. The corner glyph's first
//! path, an open path drawn around the layer origin (or its `origin` anchor), is scaled, turned
//! to the host path's strokes by the alignment, and spliced into the host path in place of the
//! node: the incoming stroke is cut where the corner starts and the outgoing one where it ends, a
//! curve as far along it as the corner's end is from the corner's origin. A `left` anchor in the
//! corner glyph stands in for the start of its path when the corner is turned and slid onto the
//! strokes, a `right` anchor for the end; a corner mirrored by its scale exchanges the two. The
//! corner glyph's other paths are added to the layer as they are fitted. Inserted nodes are rounded
//! to whole units, as both reference compilers round them. Corners are fitted in the order of their
//! hints, and of several on one node the first that fits is drawn.
//!
//! Beyond the port:
//! - Off-curve nodes before a line node are read past: the outline drops them.
//! - A quadratic stroke is measured as the cubic it equals and keeps its one handle.
//! - Intermediate layers of the corner glyph named with a width and height in percent
//!   (`Width 150 Height 100`) are interpolated for the hint's scale on each axis they vary, their
//!   `origin`, `left` and `right` anchors with their nodes; an axis without such a layer is stretched. A
//!   layer that varies both (`Width 150 Height 150`) corrects what the two axes give together.
//! - A corner on an extra node (an intersection of two closed paths) is fitted on the outline the
//!   two paths have with their overlap removed (`corner_join`), which replaces them. Corners on
//!   the paths' own nodes go with the nodes; one on a node that lies inside the outline is left
//!   out, and so is a corner on two segments that do not cross or whose outline cannot be told.

use std::collections::{BTreeSet, HashMap};

use glyphcraft_geom::{Affine, CubicBez, Line, ParamCurve, ParamCurveArclen, PathSeg, Point, QuadBez, Vec2};
use glyphcraft_plist::{Array, Dict, Layout, Num, Number, Str, Value};

use crate::attach::{Placed, Unfitted, farthest};
use crate::corner_fit::{CornerShape, Stroke};
use crate::corner_join::Joined;
use crate::fitted_marks::Marks;
use crate::super_smooth::resolved_shapes;
use crate::{Family, Font, Glyph, Hint, Layer, MAX_OUTLINE_ELEMENTS, Node, NodeKind, Path, Shape, in_range};

/// The hint type of a corner component.
pub const CORNER_HINT: &str = "Corner";
/// Largest corner scale, in either direction, as a factor (100 is 10,000 %).
pub const MAX_CORNER_SCALE: f64 = 100.0;
/// Most node moves fitting the corners of one layer may cost: splicing a corner into a long path
/// moves every node after it.
pub const MAX_CORNER_WORK: usize = 50_000_000;
/// What a node added to a layer costs in moves: the work runs out at [`MAX_OUTLINE_ELEMENTS`] added
/// nodes, more than an outline may hold, so that many copies of a large glyph cannot fill the memory.
pub(crate) const ADDED_NODE_COST: usize = MAX_CORNER_WORK / MAX_OUTLINE_ELEMENTS;

/// What reading `glyph` for one fitting may cost: its layers and their nodes.
pub(crate) fn reading_cost(glyph: &Glyph) -> usize {
    let nodes = |s: &Shape| if let Shape::Path(p) = s { p.nodes.len() + 1 } else { 1 };
    glyph.layers.iter().map(|l| l.shapes.iter().map(nodes).sum::<usize>() + 1).sum()
}

/// The nodes of `layer`, as shape and node index, whose corner reaches past the end of a side of the node, alone or with
/// the corner at the other end of that side. Fitting such a corner spoils the outline. Corners on extra nodes are not
/// measured, nor are those past [`MAX_CORNER_WORK`].
pub fn overreaching(font: &Font, layer: &Layer) -> Vec<(usize, usize)> {
    /// How far past the end of a side a corner may reach, in font units.
    const SLACK: f64 = 0.5;
    let shapes = resolved_shapes(&layer.shapes);
    // Per node with a corner: how far it reaches back along the side that arrives, and on along the side that leaves.
    let mut reaches: HashMap<(usize, usize), (f64, f64)> = HashMap::new();
    let mut work = 0usize;
    for hint in layer.info.hints.iter().filter_map(|h| corner_hint(h).ok().flatten()) {
        let CornerTarget::Node { shape, node } = hint.target else { continue };
        let Some(Shape::Path(path)) = shapes.get(shape) else { continue };
        let len = path.nodes.len();
        if node >= len {
            continue;
        }
        let at = if path.closed { (node + 1) % len } else { node };
        // Of several corners on one node the first is drawn.
        if reaches.contains_key(&(shape, at)) {
            continue;
        }
        let Some(glyph) = font.glyph(&hint.name) else { continue };
        if charge(&mut work, reading_cost(glyph)).is_err() {
            break;
        }
        let Ok(corner) = read_corner(glyph, &layer.master, hint.scale) else { continue };
        if let Some(reach) = reach_of(corner, hint.alignment, &path.nodes, at) {
            reaches.insert((shape, at), reach);
        }
    }
    let mut out: Vec<(usize, usize)> = reaches
        .iter()
        .filter(|&(&(shape, at), &(back, on))| {
            let Some(Shape::Path(path)) = shapes.get(shape) else { return false };
            let len = path.nodes.len();
            // The next node on the curve, going `step` nodes at a time.
            let neighbour = |step: usize| {
                let mut i = at;
                (0..len).find_map(|_| {
                    i = (i + step) % len;
                    path.nodes.get(i).filter(|n| n.on_curve()).map(|_| i)
                })
            };
            // What the corner at the other end of a side takes of it.
            let taken = |i: Option<usize>| i.and_then(|i| reaches.get(&(shape, i))).copied().unwrap_or_default();
            let too_far = |side: Option<PathSeg>, reach: f64, other: f64| {
                side.is_some_and(|side| !degenerate(side) && reach > 0.0 && reach + other > side.arclen(1e-6) + SLACK)
            };
            too_far(previous_segment(&path.nodes, at), back, taken(neighbour(len.saturating_sub(1))).1)
                || too_far(next_segment(&path.nodes, at), on, taken(neighbour(1)).0)
        })
        .map(|(&node, _)| node)
        .collect();
    out.sort_unstable();
    out
}

/// How far `corner`, fitted to node `at` of a path, reaches back along the side that arrives there and on along the side that
/// leaves: on a curve the distance at which it is cut, on a line how far along it the corner's end lies.
fn reach_of(mut corner: CornerShape, alignment: CornerAlignment, nodes: &[Node], at: usize) -> Option<(f64, f64)> {
    let node = nodes.get(at).filter(|n| n.on_curve())?.point();
    let (back, on) = (previous_segment(nodes, at)?.reverse(), next_segment(nodes, at)?);
    let (cuts, _) = corner.place(alignment, node, (Stroke::new(back), Stroke::new(on)));
    let reach = |side: PathSeg, cut: f64, end: Point| match side {
        PathSeg::Line(l) if l.p0 != l.p1 => (end - node).dot((l.p1 - l.p0).normalize()).max(0.0),
        _ => cut,
    };
    Some((reach(back, cuts.distances.0, corner.first()), reach(on, cuts.distances.1, corner.last())))
}

/// How a corner follows a diagonal stem (the hint's `options`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CornerAlignment {
    /// The start follows the diagonal; turned to the outgoing stroke (`options` 0).
    #[default]
    Left,
    /// The end follows the diagonal; turned to the incoming stroke (1).
    Right,
    /// Turned to the mean of both strokes' angles (2).
    Both,
    /// A value the reference stores (3): not turned, but mirrored to fit an inside corner as the
    /// turned ones are.
    Unused,
    /// Neither turned nor mirrored to fit (4).
    Unaligned,
}

impl CornerAlignment {
    /// The alignment a stored `options` value stands for; an unknown value reads as the default,
    /// as fontc reads it.
    pub fn from_option(value: f64) -> Self {
        match value {
            1.0 => Self::Right,
            2.0 => Self::Both,
            3.0 => Self::Unused,
            4.0 => Self::Unaligned,
            _ => Self::Left,
        }
    }

    /// The stored `options` value.
    pub fn option(self) -> i64 {
        match self {
            Self::Left => 0,
            Self::Right => 1,
            Self::Both => 2,
            Self::Unused => 3,
            Self::Unaligned => 4,
        }
    }
}

/// Where a corner sits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CornerTarget {
    /// A node of a path: the shape index and the node index.
    Node { shape: usize, node: usize },
    /// An extra node: the intersection of the segment ending at `node` of path `shape` with the
    /// segment ending at `other_node` of path `other_shape`.
    Intersection { shape: usize, node: usize, other_shape: usize, other_node: usize },
}

/// A corner component as a `Corner` hint stores it.
#[derive(Clone, Debug, PartialEq)]
pub struct CornerHint {
    /// The corner glyph.
    pub name: String,
    pub target: CornerTarget,
    /// Horizontal and vertical scale as factors; a negative factor mirrors the corner.
    pub scale: Vec2,
    pub alignment: CornerAlignment,
}

impl CornerHint {
    /// A corner of `name` on node `node` of path `shape`, unscaled and aligned to the left.
    ///
    /// `node` counts in file order, unlike the rest of the model: on a closed path the start
    /// node is last, so `node` k is the model's node `(k + 1) % len`. On an open path the two
    /// orders agree.
    pub fn new(name: impl Into<String>, shape: usize, node: usize) -> Self {
        Self { name: name.into(), target: CornerTarget::Node { shape, node }, scale: Vec2::new(1.0, 1.0), alignment: CornerAlignment::Left }
    }

    /// Whether the scale mirrors the corner (one factor negative).
    pub fn is_flipped(&self) -> bool {
        self.scale.x * self.scale.y < 0.0
    }

    /// The hint that stores this corner, with the keys a version 3 `.glyphs` file writes.
    pub fn to_hint(&self) -> Hint {
        let int = |v: usize| Value::Number(Number::int(i64::try_from(v).unwrap_or(i64::MAX)));
        let float = |v: f64| Number::float(v).map_or_else(|| Value::Number(Number::int(1)), Value::Number);
        let pair = |items: Vec<Value>| Value::Array(Array { items, layout: Layout::Compact, ..Default::default() });
        let mut d = Dict::new();
        d.insert("name", Value::String(Str::new(self.name.clone())));
        if self.alignment != CornerAlignment::Left {
            d.insert("options", Value::Number(Number::int(self.alignment.option())));
        }
        let origin = match self.target {
            CornerTarget::Node { shape, node } => vec![int(shape), int(node)],
            CornerTarget::Intersection { shape, node, other_shape, other_node } => vec![int(shape), int(node), int(other_shape), int(other_node)],
        };
        d.insert("origin", pair(origin));
        if self.scale != Vec2::new(1.0, 1.0) {
            d.insert("scale", pair(vec![float(self.scale.x), float(self.scale.y)]));
        }
        d.insert("type", Value::String(Str::new(CORNER_HINT)));
        Hint::new(Family::Glyphs, Value::Dict(d))
    }
}

/// Why a corner could not be fitted.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[error("corner component `{corner}`: {message}")]
pub struct CornerError {
    pub corner: String,
    pub message: String,
}

/// Whether `hint` is a corner component.
pub fn is_corner(hint: &Hint) -> bool {
    hint.kind() == Some(CORNER_HINT)
}

/// The corner component `hint` stores; `Ok(None)` when it is another kind of hint, `Err` when
/// it is a corner whose keys cannot be read.
pub fn corner_hint(hint: &Hint) -> Result<Option<CornerHint>, String> {
    if !is_corner(hint) {
        return Ok(None);
    }
    let Some(d) = hint.value.as_dict() else { return Ok(None) };
    let name = d.get("name").and_then(Value::as_str).filter(|s| !s.is_empty()).ok_or("the hint names no corner glyph")?;
    let origin = numbers(d.get("origin").ok_or("the hint has no origin")?).ok_or("the hint's origin is not a list of numbers")?;
    let index = |v: f64| (v.is_finite() && v >= 0.0 && v.fract() == 0.0 && v <= f64::from(u32::MAX)).then_some(v as usize);
    let indices: Option<Vec<usize>> = origin.iter().map(|&v| index(v)).collect();
    let target = match indices.as_deref() {
        Some(&[shape, node]) => CornerTarget::Node { shape, node },
        Some(&[shape, node, other_shape, other_node]) => CornerTarget::Intersection { shape, node, other_shape, other_node },
        _ => return Err("the hint's origin is not a path index and a node index".into()),
    };
    let scale = match d.get("scale") {
        None => Vec2::new(1.0, 1.0),
        Some(v) => match numbers(v).as_deref() {
            Some(&[x, y]) => Vec2::new(x, y),
            _ => return Err("the hint's scale is not two numbers".into()),
        },
    };
    if !(scale.x.is_finite() && scale.y.is_finite() && scale.x.abs() <= MAX_CORNER_SCALE && scale.y.abs() <= MAX_CORNER_SCALE) {
        return Err(format!("the scale ({}, {}) is not a number or is beyond ±{MAX_CORNER_SCALE}", scale.x, scale.y));
    }
    let alignment = d.get("options").and_then(number).map_or(CornerAlignment::Left, CornerAlignment::from_option);
    Ok(Some(CornerHint { name: name.to_string(), target, scale, alignment }))
}

/// A number, or a string that spells one.
fn number(v: &Value) -> Option<f64> {
    v.as_num().map(Num::as_f64).or_else(|| v.as_str()?.trim().parse().ok())
}

/// The numbers of a list (version 3) or of a `{a, b}` string (version 2); at most four.
fn numbers(v: &Value) -> Option<Vec<f64>> {
    match v {
        Value::Array(a) if a.items.len() <= 4 => a.items.iter().map(number).collect(),
        Value::String(s) => {
            let inner = s.as_str().trim().trim_start_matches('{').trim_end_matches('}');
            let parts: Vec<&str> = inner.split(',').collect();
            if parts.len() > 4 {
                return None;
            }
            parts.iter().map(|p| p.trim().parse::<f64>().ok()).collect()
        }
        _ => None,
    }
}

/// The shapes of `layer` with every corner component fitted in; `Ok(None)` when the layer has
/// no corner hint, `Err` naming the first that cannot be fitted ([`fit_corners`] fits the
/// others all the same). A corner whose glyph does not exist is left out, and so are one on an extra
/// node that is no longer a crossing and one on a node that already has a corner.
pub fn insert_corners(font: &Font, layer: &Layer) -> Result<Option<Vec<Shape>>, CornerError> {
    match fit_corners(font, layer, None)? {
        None => Ok(None),
        Some(fitted) => match fitted.failed.into_iter().next() {
            Some(f) => Err(CornerError { corner: f.glyph, message: f.message }),
            None => Ok(Some(fitted.shapes)),
        },
    }
}

/// A layer's shapes with its corners fitted in, and the corners left out, each list in the order of
/// the hints.
pub(crate) struct FittedCorners {
    pub(crate) shapes: Vec<Shape>,
    pub(crate) failed: Vec<Unfitted>,
    /// Those on a node that already has a corner.
    pub(crate) repeated: Vec<Unfitted>,
}

/// As [`insert_corners`], each corner fitted on its own: one that cannot be fitted, or whose keys
/// cannot be read, is left out, the nodes under it stay as they were, and it is listed with its
/// position in the layer's hints. `Err` when the layer as a whole passes a work or node limit.
/// `notes` gets the place of every corner that was fitted.
pub(crate) fn fit_corners(font: &Font, layer: &Layer, notes: Option<&mut Vec<Placed>>) -> Result<Option<FittedCorners>, CornerError> {
    if !layer.info.hints.iter().any(is_corner) {
        return Ok(None);
    }
    let mut hints = Vec::new();
    let mut positions = Vec::new();
    let mut failed = Vec::new();
    for (i, h) in layer.info.hints.iter().enumerate() {
        match corner_hint(h) {
            Ok(Some(c)) => {
                hints.push(c);
                positions.push(i);
            }
            Ok(None) => {}
            Err(message) => {
                let glyph = h.value.as_dict().and_then(|d| d.get("name")).and_then(Value::as_str).unwrap_or("").to_string();
                failed.push(Unfitted { hint: i, kind: "corner", glyph, message });
            }
        }
    }
    let mut shapes = resolved_shapes(&layer.shapes).into_owned();
    let applied = apply(font, &layer.master, &mut shapes, &hints, notes.is_some())?;
    if let Some(notes) = notes {
        notes.extend(applied.placed.into_iter().filter_map(|p| Some(Placed { hint: *positions.get(p.hint)?, ..p })));
    }
    let unfitted =
        |(k, message): (usize, String)| Some(Unfitted { hint: *positions.get(k)?, kind: "corner", glyph: hints.get(k)?.name.clone(), message });
    failed.extend(applied.failed.into_iter().filter_map(unfitted));
    failed.sort_by_key(|f| f.hint);
    let repeated = applied.repeated.into_iter().map(|k| (k, "an earlier corner is on the same node".to_string()));
    Ok(Some(FittedCorners { shapes, failed, repeated: repeated.filter_map(unfitted).collect() }))
}

/// [`apply`] that refuses when any corner cannot be fitted.
fn apply_all(font: &Font, master: &str, shapes: &mut Vec<Shape>, hints: &[CornerHint]) -> Result<Applied, CornerError> {
    let applied = apply(font, master, shapes, hints, false)?;
    match applied.failed.first() {
        Some((k, message)) => Err(CornerError { corner: hints.get(*k).map(|c| c.name.clone()).unwrap_or_default(), message: message.clone() }),
        None => Ok(applied),
    }
}

/// The shape indices of the paths that `corners` change.
fn changed_paths(font: &Font, corners: &[CornerHint]) -> BTreeSet<usize> {
    let mut out = BTreeSet::new();
    for c in corners.iter().filter(|c| font.glyph(&c.name).is_some()) {
        match c.target {
            CornerTarget::Node { shape, .. } => out.extend([shape]),
            CornerTarget::Intersection { shape, other_shape, .. } => out.extend([shape, other_shape]),
        }
    }
    out
}

/// `layer` with the corner hints at `indices` (positions in the layer's hints) fitted into its
/// paths and removed. The other corner, cap, segment and brush hints on those paths keep pointing at
/// the nodes they sat on, or at the segments they sat on. Hint node indices count in file order, with a closed
/// path's start node last ([`CornerHint::new`]). A corner on an extra node is refused: there is no
/// node to put it on while the paths overlap. A super-smooth node of such a path stays one where the
/// corners left its two curves alone. The outline stays as it was drawn: a corner that is not
/// drawn, for an earlier one on its node, is removed without being fitted when it is chosen, and
/// goes with the earlier one when that is.
pub fn decompose_corners(font: &Font, layer: &Layer, indices: &[usize]) -> Result<Layer, CornerError> {
    let bad = |corner: &str, message: String| CornerError { corner: corner.to_string(), message };
    let mut chosen = Vec::new();
    for &i in indices {
        let hint = layer.info.hints.get(i).ok_or_else(|| bad("", format!("the layer has no hint {i}")))?;
        let corner = corner_hint(hint).map_err(|m| bad("", m))?.ok_or_else(|| bad("", format!("hint {i} is not a corner component")))?;
        if matches!(corner.target, CornerTarget::Intersection { .. }) {
            return Err(bad(&corner.name, format!("corner {i} sits on an extra node: remove the overlap first")));
        }
        if !chosen.iter().any(|(j, _)| *j == i) {
            chosen.push((i, corner));
        }
    }
    chosen.sort_by_key(|(i, _)| *i);
    let (hints, removed) = drawn_and_removed(font, layer, &chosen);
    let mut out = layer.clone();
    let lengths: Vec<usize> = layer.shapes.iter().map(|s| if let Shape::Path(p) = s { p.nodes.len() } else { 0 }).collect();
    let marks = Marks::take(&mut out, changed_paths(font, &hints));
    let inserted = apply_all(font, &layer.master, &mut out.shapes, &hints)?.inserted;
    let own: Vec<usize> = (0..layer.shapes.len()).collect();
    marks.put_back(&mut out.shapes, &own);
    let kept: Vec<Hint> = layer
        .info
        .hints
        .iter()
        .enumerate()
        .filter(|(i, _)| !removed.contains(i))
        .map(|(_, h)| {
            let moved = |shape: usize, node: usize| {
                let len = lengths.get(shape).copied().unwrap_or(0);
                let Some(n) = node.checked_rem(len) else { return node };
                let shift = shift_of(&inserted, shape, n);
                if shift == 0 { node } else { n.saturating_add(shift) }
            };
            match corner_hint(h) {
                Ok(Some(CornerHint { target: CornerTarget::Node { shape, node }, .. })) => with_nodes(h, &[(node, moved(shape, node))]),
                Ok(Some(CornerHint { target: CornerTarget::Intersection { shape, node, other_shape, other_node }, .. })) => {
                    with_nodes(h, &[(node, moved(shape, node)), (other_node, moved(other_shape, other_node))])
                }
                _ => match crate::attach::attachment(h) {
                    Ok(Some(a)) => {
                        let (shape, node) = a.origin();
                        with_nodes(h, &[(node, moved(shape, node))])
                    }
                    _ => h.clone(),
                },
            }
        })
        .collect();
    out.info.hints = kept;
    Ok(out)
}

/// `layer` with the corner hints at `indices` fitted and removed, when some sit on extra nodes: the paths that cross
/// there are joined first, as [`insert_corners`] joins them, and the paths left without an outline are removed. The
/// other hints are left as they were, so the caller has to keep them on their nodes. A corner whose extra node is no
/// longer a crossing, or whose paths cannot be joined, is refused.
pub fn decompose_joined_corners(font: &Font, layer: &Layer, indices: &[usize]) -> Result<Layer, CornerError> {
    let bad = |corner: &str, message: String| CornerError { corner: corner.to_string(), message };
    let mut chosen: Vec<(usize, CornerHint)> = Vec::new();
    for i in indices.iter().copied().collect::<BTreeSet<usize>>() {
        let hint = layer.info.hints.get(i).ok_or_else(|| bad("", format!("the layer has no hint {i}")))?;
        chosen.push((i, corner_hint(hint).map_err(|m| bad("", m))?.ok_or_else(|| bad("", format!("hint {i} is not a corner component")))?));
    }
    let (chosen, removed) = drawn_and_removed(font, layer, &chosen);
    let fitted = fit_extra_corners(font, &layer.master, &layer.shapes, &chosen);
    for (c, fitted) in chosen.iter().zip(&fitted) {
        if fitted.is_none() && matches!(c.target, CornerTarget::Intersection { .. }) {
            return Err(bad(&c.name, "its two paths do not cross at its extra node, or cannot be joined there".into()));
        }
    }
    let mut out = layer.clone();
    let marks = Marks::take(&mut out, changed_paths(font, &chosen));
    let emptied = apply_all(font, &layer.master, &mut out.shapes, &chosen)?.emptied;
    let own: Vec<usize> = (0..layer.shapes.len()).filter(|i| !emptied.contains(i)).collect();
    marks.put_back(&mut out.shapes, &own);
    let kept = layer.info.hints.iter().enumerate().filter(|(i, _)| !removed.contains(i)).map(|(_, h)| h.clone());
    out.info.hints = kept.collect();
    Ok(out)
}

/// Of the corners `chosen` for decomposing (positions in the layer's hints and corners), those the
/// outline draws, and the positions of all that go: the chosen ones, and those left undrawn because
/// a chosen one is on their node.
fn drawn_and_removed(font: &Font, layer: &Layer, chosen: &[(usize, CornerHint)]) -> (Vec<CornerHint>, BTreeSet<usize>) {
    let repeated = fit_corners(font, layer, None).ok().flatten().map(|f| f.repeated).unwrap_or_default();
    let undrawn: BTreeSet<usize> = repeated.iter().map(|f| f.hint).collect();
    let drawn: Vec<CornerHint> = chosen.iter().filter(|(i, _)| !undrawn.contains(i)).map(|(_, c)| c.clone()).collect();
    let mut removed: BTreeSet<usize> = chosen.iter().map(|(i, _)| *i).collect();
    removed.extend(undrawn.into_iter().filter(|&i| {
        let corner = layer.info.hints.get(i).and_then(|h| corner_hint(h).ok().flatten());
        corner.is_some_and(|corner| drawn.iter().any(|c| c.target == corner.target))
    }));
    (drawn, removed)
}

/// `hint` with the nodes of its origin, each `(old, new)`, on the same paths.
fn with_nodes(hint: &Hint, nodes: &[(usize, usize)]) -> Hint {
    let mut out = hint.clone();
    if nodes.iter().all(|(old, new)| old == new) {
        return out;
    }
    let Value::Dict(d) = &mut out.value else { return out };
    let Some(origin) = d.get_mut("origin") else { return out };
    match origin {
        Value::Array(a) => {
            for (slot, (_, node)) in a.items.iter_mut().skip(1).step_by(2).zip(nodes) {
                *slot = Value::Number(Number::int(i64::try_from(*node).unwrap_or(i64::MAX)));
            }
        }
        Value::String(s) => {
            let mut parts: Vec<String> = numbers(&Value::String(s.clone())).unwrap_or_default().iter().map(|v| format!("{v}")).collect();
            for (slot, (_, node)) in parts.iter_mut().skip(1).step_by(2).zip(nodes) {
                *slot = format!("{node}");
            }
            *s = Str::new(format!("{{{}}}", parts.join(", ")));
        }
        _ => {}
    }
    out
}

/// One corner spliced into a path, in the path's node numbering before any corner was added.
struct Inserted {
    shape: usize,
    vertex: usize,
    added: usize,
    /// The nodes went to the front of the list, as those after a closed path's last node do.
    front: bool,
}

/// How far the nodes added by `inserted` move node `vertex` of path `shape` in the node list: a
/// corner moves every node after its own, and one whose nodes went to the front moves them all.
fn shift_of(inserted: &[Inserted], shape: usize, vertex: usize) -> usize {
    inserted.iter().filter(|ins| ins.shape == shape && (ins.front || ins.vertex < vertex)).map(|ins| ins.added).sum()
}

/// What [`apply`] did: where each corner went, and the positions in its `hints` of those it
/// left out, with the reason. `emptied` lists the paths that joining left without an outline, by the
/// index they had; they are removed.
struct Applied {
    inserted: Vec<Inserted>,
    failed: Vec<(usize, String)>,
    /// The positions of those on a node that already has a corner.
    repeated: Vec<usize>,
    emptied: Vec<usize>,
    /// The places of the corners when they were asked for, each with its position in `hints`.
    placed: Vec<Placed>,
}

/// Most times the paths are joined again without the corners on extra nodes that could not be
/// fitted, so that a corner left out leaves its two paths unjoined.
const MAX_JOIN_ROUNDS: usize = 4;

/// Fits `hints` into `shapes` in their order, and says where each went; the paths
/// that cross at a corner's extra node are joined first. A hint counts a closed path's nodes as the reference's format
/// stores them, with the start node last (glyphsLib keeps that numbering in a UFO's hints), while
/// the model keeps the start node first; the paths are turned to the format's order for the
/// fitting, as fontc fits them, and back afterwards. `note` asks for the places of the corners.
fn apply(font: &Font, master: &str, shapes: &mut Vec<Shape>, hints: &[CornerHint], note: bool) -> Result<Applied, CornerError> {
    let original = shapes.clone();
    let mut failed: Vec<(usize, String)> = Vec::new();
    for _ in 0..MAX_JOIN_ROUNDS {
        shapes.clone_from(&original);
        turn_closed_paths(shapes, true);
        let skip: BTreeSet<usize> = failed.iter().map(|f| f.0).collect();
        let extras: Vec<[usize; 4]> = hints
            .iter()
            .enumerate()
            .filter_map(|(k, h)| match h.target {
                CornerTarget::Intersection { shape, node, other_shape, other_node } if !skip.contains(&k) && font.glyph(&h.name).is_some() => {
                    Some([shape, node, other_shape, other_node])
                }
                _ => None,
            })
            .collect();
        let joined = if extras.is_empty() { Joined::default() } else { crate::corner_join::join(shapes, &extras) };
        let own = shapes.len();
        let mut applied = apply_in_format_order(font, master, shapes, hints, &joined, &skip, note)?;
        if let Some(own_shapes) = shapes.get_mut(..own) {
            turn_closed_paths(own_shapes, false);
        }
        for &i in joined.emptied.iter().rev() {
            if i < shapes.len() {
                shapes.remove(i);
            }
        }
        let rejoin = applied.failed.iter().any(|(k, _)| matches!(hints.get(*k).map(|h| h.target), Some(CornerTarget::Intersection { .. })));
        failed.append(&mut applied.failed);
        if !rejoin {
            return Ok(Applied { failed, ..applied });
        }
    }
    Err(CornerError { corner: String::new(), message: "the corners on extra nodes keep failing as others are left out".into() })
}

/// For each of `corners`, the path it sits on before and after it is fitted on its own, when it sits on an extra node:
/// the paths of `shapes` (a layer's shapes in `master`) that cross at the corners' extra nodes are joined first, as
/// [`insert_corners`] joins them, and the path before is the joined one. `None` for a corner on a node, one whose glyph
/// does not exist or cannot be fitted, and one whose segments do not cross. Both paths have their start node last.
pub fn fit_extra_corners(font: &Font, master: &str, shapes: &[Shape], corners: &[CornerHint]) -> Vec<Option<(Path, Path)>> {
    let extra_of = |c: &CornerHint| match c.target {
        CornerTarget::Intersection { shape, node, other_shape, other_node } if font.glyph(&c.name).is_some() => {
            Some([shape, node, other_shape, other_node])
        }
        _ => None,
    };
    let extras: Vec<[usize; 4]> = corners.iter().filter_map(extra_of).collect();
    if extras.is_empty() {
        return vec![None; corners.len()];
    }
    let mut shapes = resolved_shapes(shapes).into_owned();
    turn_closed_paths(&mut shapes, true);
    let joined = crate::corner_join::join(&mut shapes, &extras);
    let path = |shapes: &[Shape], at: usize| match shapes.get(at) {
        Some(Shape::Path(p)) => Some(p.clone()),
        _ => None,
    };
    let one = |c: &CornerHint| {
        let (at, _) = joined.extra(extra_of(c)?)?;
        let before = path(&shapes, at)?;
        let mut fitted = shapes.clone();
        let applied = apply_in_format_order(font, master, &mut fitted, std::slice::from_ref(c), &joined, &BTreeSet::new(), false).ok()?;
        if !applied.failed.is_empty() {
            return None;
        }
        Some((before, path(&fitted, at)?))
    };
    corners.iter().map(one).collect()
}

/// Moves each closed path's first node to the end (`to_format`), or its last node to the front.
fn turn_closed_paths(shapes: &mut [Shape], to_format: bool) {
    for s in shapes {
        if let Shape::Path(p) = s
            && p.closed
            && !p.nodes.is_empty()
        {
            if to_format {
                p.nodes.rotate_left(1);
            } else {
                p.nodes.rotate_right(1);
            }
        }
    }
}

fn apply_in_format_order(
    font: &Font,
    master: &str,
    shapes: &mut Vec<Shape>,
    hints: &[CornerHint],
    joined: &Joined,
    skip: &BTreeSet<usize>,
    note: bool,
) -> Result<Applied, CornerError> {
    // Whether each path is closed, and its nodes before any corner is added.
    let paths: Vec<(bool, usize)> = shapes.iter().map(|s| if let Shape::Path(p) = s { (p.closed, p.nodes.len()) } else { (false, 0) }).collect();
    let mut applied = Applied { inserted: Vec::new(), failed: Vec::new(), repeated: Vec::new(), emptied: joined.emptied.clone(), placed: Vec::new() };
    let mut taken: BTreeSet<(usize, usize)> = BTreeSet::new();
    let mut work = 0usize;
    // The order matters where a corner cuts a curve that ends at another corner's node.
    for (k, hint) in hints.iter().enumerate().filter(|(k, _)| !skip.contains(k)) {
        let target = match hint.target {
            CornerTarget::Node { shape, node } => joined.node(shape, node),
            CornerTarget::Intersection { shape, node, other_shape, other_node } => joined.extra([shape, node, other_shape, other_node]),
        };
        let Some((shape, node)) = target else { continue };
        let Some(glyph) = font.glyph(&hint.name) else { continue };
        let (closed, len) = paths.get(shape).copied().unwrap_or_default();
        let vertex = node.checked_rem(len).unwrap_or(node);
        if taken.contains(&(shape, vertex)) {
            applied.repeated.push(k);
            continue;
        }
        let limit = |message: String| CornerError { corner: hint.name.clone(), message };
        charge(&mut work, reading_cost(glyph).saturating_add(applied.inserted.len())).map_err(limit)?;
        // A fit changes its path as it goes: a copy puts it back when the corner is left out.
        let before = match shapes.get(shape) {
            Some(Shape::Path(p)) => {
                charge(&mut work, p.nodes.len()).map_err(limit)?;
                Some(p.clone())
            }
            _ => None,
        };
        let count = shapes.len();
        let at = vertex.saturating_add(shift_of(&applied.inserted, shape, vertex));
        let result =
            read_corner(glyph, master, hint.scale).map_err(Stop::Corner).and_then(|corner| fit(shapes, corner, hint.alignment, shape, at, &mut work));
        match result {
            Ok(fitted) => {
                if note && let Some((by, off)) = place_of(glyph, master, hint, &fitted, shapes, shape, count) {
                    applied.placed.push(Placed { hint: k, by, off });
                }
                taken.insert((shape, vertex));
                applied.inserted.push(Inserted { shape, vertex, added: fitted.added, front: closed && vertex + 1 == len });
            }
            Err(Stop::Layer(message)) => return Err(limit(message)),
            Err(Stop::Corner(message)) => {
                shapes.truncate(count);
                if let (Some(before), Some(Shape::Path(p))) = (before, shapes.get_mut(shape)) {
                    *p = before;
                }
                applied.failed.push((k, message));
            }
        }
    }
    Ok(applied)
}

/// Why [`fit`] stopped: this corner cannot be fitted, or the layer passes a limit.
enum Stop {
    Corner(String),
    Layer(String),
}

impl From<String> for Stop {
    fn from(message: String) -> Self {
        Stop::Corner(message)
    }
}

impl From<&str> for Stop {
    fn from(message: &str) -> Self {
        Stop::Corner(message.to_string())
    }
}

/// Adds `moves` to `work`; refuses past [`MAX_CORNER_WORK`].
fn charge(work: &mut usize, moves: usize) -> Result<(), String> {
    *work = work.saturating_add(moves);
    if *work > MAX_CORNER_WORK {
        return Err("the layer's corners would take too much work to fit".into());
    }
    Ok(())
}

/// One corner spliced into its path.
struct Fitted {
    /// How many nodes it added.
    added: usize,
    /// Where the host node, which the corner path starts at, and the first added node are on the path now.
    start: usize,
    first: usize,
    /// From the corner around its origin, at its size, to the layer.
    place: Affine,
}

/// The place of a corner that was just fitted into path `shape`: the affine from the units of its glyph to the layer's, and how far
/// the farthest of its nodes lies from where that puts it. Its closed paths begin at `others` in `shapes`.
fn place_of(glyph: &Glyph, master: &str, hint: &CornerHint, fitted: &Fitted, shapes: &[Shape], shape: usize, others: usize) -> Option<(Affine, f64)> {
    let layer = corner_layer(glyph, master)?;
    let origin = anchor_point(layer, "origin").unwrap_or_default();
    // The whole scale of the hint, also where layers for sizes draw a part of it: what they draw otherwise than a stretch is `off`.
    let by = fitted.place * Affine::scale_non_uniform(hint.scale.x, hint.scale.y) * Affine::translate(-origin.to_vec2());
    let mut drawn: Vec<Path> = layer_paths(layer).into_iter().map(|p| p.resolved().into_owned()).collect();
    if drawn.is_empty() {
        return None;
    }
    let mut corner = CornerShape::new(drawn.remove(0), drawn, None, None);
    if hint.is_flipped() {
        // A mirrored corner runs the other way round.
        corner.reverse();
    }
    let Some(Shape::Path(host)) = shapes.get(shape) else { return None };
    let copy = host.nodes.get(fitted.start).into_iter().chain(host.nodes.iter().skip(fitted.first).take(fitted.added));
    let mut off = farthest(by, corner.path.nodes.iter().zip(copy));
    for (path, copy) in corner.others.iter().zip(shapes.iter().skip(others)) {
        if let Shape::Path(copy) = copy {
            off = off.max(farthest(by, path.nodes.iter().zip(&copy.nodes)));
        }
    }
    Some((by, off))
}

/// Splices one corner into path `shape` at its node `at`, a closed path's start node last.
fn fit(
    shapes: &mut Vec<Shape>,
    mut corner: CornerShape,
    alignment: CornerAlignment,
    shape: usize,
    at: usize,
    work: &mut usize,
) -> Result<Fitted, Stop> {
    let Some(Shape::Path(path)) = shapes.get_mut(shape) else {
        return Err(format!("there is no path at shape index {shape}").into());
    };
    let len = path.nodes.len();
    if len < 2 {
        return Err(format!("the path at shape index {shape} has fewer than two nodes").into());
    }
    let node = path.nodes.get(at).ok_or("the node index is out of range")?;
    if !node.on_curve() {
        return Err("the corner sits on an off-curve node".into());
    }
    let node = node.point();
    let instroke = previous_segment(&path.nodes, at).ok_or("the node has no incoming segment")?;
    let outstroke = next_segment(&path.nodes, at).ok_or("the node has no outgoing segment")?;
    let (incoming, outgoing) = (Stroke::new(instroke.reverse()), Stroke::new(outstroke));
    let (cuts, place) = corner.place(alignment, node, (incoming, outgoing));

    // The corner's first node takes the place of the path's node.
    let handle = prev_idx(len, at);
    match instroke {
        PathSeg::Line(_) => set_point(&mut path.nodes, at, corner.first()),
        // The corner starts beyond the curve's far end. The stroke then runs straight, and keeps its
        // handles so that the masters stay compatible.
        curve if cuts.past.0 => {
            let (start, end) = (curve.start(), rounded(corner.first()));
            let along = |f: f64| start + (end - start) * f;
            if matches!(curve, PathSeg::Quad(_)) {
                set_point(&mut path.nodes, handle, along(0.5));
            } else {
                set_point(&mut path.nodes, prev_idx(len, handle), along(1.0 / 3.0));
                set_point(&mut path.nodes, handle, along(2.0 / 3.0));
            }
            set_point(&mut path.nodes, at, end);
        }
        PathSeg::Quad(q) => {
            let part = q.subsegment(0.0..1.0 - incoming.t_at(cuts.distances.0));
            set_point(&mut path.nodes, handle, part.p1);
            set_point(&mut path.nodes, at, part.p2);
        }
        PathSeg::Cubic(_) => {
            if let Some([h1, h2, end]) = Stroke::new(instroke).part(0.0, 1.0 - incoming.t_at(cuts.distances.0)) {
                set_point(&mut path.nodes, prev_idx(len, handle), h1);
                set_point(&mut path.nodes, handle, h2);
                set_point(&mut path.nodes, at, end);
            }
        }
    }

    let new_nodes: Vec<Node> = corner.path.nodes.iter().skip(1).cloned().map(|node| round_node(node).anew()).collect();
    let added = new_nodes.len();
    if len.saturating_add(added) > MAX_OUTLINE_ELEMENTS {
        return Err(Stop::Layer(format!("the path with its corners has more than {MAX_OUTLINE_ELEMENTS} nodes")));
    }
    let others: usize = corner.others.iter().map(|p| p.nodes.len()).sum();
    charge(work, len.saturating_add(added.saturating_add(others).saturating_mul(ADDED_NODE_COST))).map_err(Stop::Layer)?;
    // After a closed path's last node, its start node, comes its first.
    let insert_at = if path.closed { next_idx(len, at) } else { at + 1 };
    path.nodes.splice(insert_at..insert_at, new_nodes);
    // The last inserted node starts the outgoing stroke, which keeps the handles of what is left of it.
    if !cuts.past.1 {
        let handle = next_idx(path.nodes.len(), (insert_at + added).saturating_sub(1));
        let t = outgoing.t_at(cuts.distances.1);
        match outstroke {
            PathSeg::Line(_) => {}
            PathSeg::Quad(q) => set_point(&mut path.nodes, handle, q.subsegment(t..1.0).p1),
            PathSeg::Cubic(_) => {
                if let Some([h1, h2, _]) = outgoing.part(t, 1.0) {
                    let second = next_idx(path.nodes.len(), handle);
                    set_point(&mut path.nodes, handle, h1);
                    set_point(&mut path.nodes, second, h2);
                }
            }
        }
    }
    if !path.nodes.iter().all(|n| in_range(n.x) && in_range(n.y)) {
        return Err("the fitted corner is not a number or lies beyond the coordinate limit".into());
    }
    for mut other in corner.others {
        other.nodes = other.nodes.into_iter().map(round_node).collect();
        if !other.nodes.iter().all(|n| in_range(n.x) && in_range(n.y)) {
            return Err("a closed path of the corner lies beyond the coordinate limit".into());
        }
        shapes.push(Shape::Path(other));
    }
    // Behind the last node of a closed path the corner is at the front, and moves the host node.
    let start = if insert_at <= at { at.saturating_add(added) } else { at };
    Ok(Fitted { added, start, first: insert_at, place })
}

/// Rounds half up, as fontc's `OtRound` does.
fn ot_round(v: f64) -> f64 {
    (v + 0.5).floor()
}

fn rounded(p: Point) -> Point {
    Point::new(ot_round(p.x), ot_round(p.y))
}

fn round_node(mut n: Node) -> Node {
    (n.x, n.y) = (ot_round(n.x), ot_round(n.y));
    n
}

fn prev_idx(len: usize, idx: usize) -> usize {
    if idx == 0 { len.saturating_sub(1) } else { idx - 1 }
}

fn next_idx(len: usize, idx: usize) -> usize {
    (idx + 1).checked_rem(len).unwrap_or(0)
}

fn point_at(nodes: &[Node], idx: usize) -> Option<Point> {
    nodes.get(idx).map(Node::point)
}

/// The segment ending at node `idx`, wrapping round the node list.
fn previous_segment(nodes: &[Node], idx: usize) -> Option<PathSeg> {
    let len = nodes.len();
    if len < 2 {
        return None;
    }
    let end = point_at(nodes, idx)?;
    let mut i = prev_idx(len, idx);
    if nodes.get(idx).is_some_and(|n| n.kind == NodeKind::Line) {
        // Past any stray off-curve nodes.
        for _ in 0..len {
            if nodes.get(i).is_some_and(Node::on_curve) {
                break;
            }
            i = prev_idx(len, i);
        }
    }
    let prev = nodes.get(i)?;
    if prev.kind == NodeKind::OffCurve {
        i = prev_idx(len, i);
        let c1 = nodes.get(i)?;
        if c1.kind != NodeKind::OffCurve {
            return Some(PathSeg::Quad(QuadBez::new(c1.point(), prev.point(), end)));
        }
        let start = point_at(nodes, prev_idx(len, i))?;
        Some(PathSeg::Cubic(CubicBez::new(start, c1.point(), prev.point(), end)))
    } else {
        Some(PathSeg::Line(Line::new(prev.point(), end)))
    }
}

/// The segment starting at node `idx`, wrapping round the node list.
fn next_segment(nodes: &[Node], idx: usize) -> Option<PathSeg> {
    let len = nodes.len();
    if len < 2 {
        return None;
    }
    let start = point_at(nodes, idx)?;
    let mut i = next_idx(len, idx);
    let next = nodes.get(i)?;
    if next.kind == NodeKind::OffCurve {
        // Off-curve nodes before a line node are stray: the segment is the line.
        let mut j = i;
        for _ in 0..len {
            let Some(n) = nodes.get(j) else { break };
            if n.on_curve() {
                if n.kind == NodeKind::Line {
                    return Some(PathSeg::Line(Line::new(start, n.point())));
                }
                break;
            }
            j = next_idx(len, j);
        }
        i = next_idx(len, i);
        let c2 = nodes.get(i)?;
        if c2.kind != NodeKind::OffCurve {
            return Some(PathSeg::Quad(QuadBez::new(start, next.point(), c2.point())));
        }
        let end = point_at(nodes, next_idx(len, i))?;
        Some(PathSeg::Cubic(CubicBez::new(start, next.point(), c2.point(), end)))
    } else {
        Some(PathSeg::Line(Line::new(start, next.point())))
    }
}

/// Whether a segment has no length: every point the same.
fn degenerate(seg: PathSeg) -> bool {
    match seg {
        PathSeg::Line(l) => l.p0 == l.p1,
        PathSeg::Quad(q) => q.p0 == q.p1 && q.p1 == q.p2,
        PathSeg::Cubic(c) => c.p0 == c.p1 && c.p1 == c.p2 && c.p2 == c.p3,
    }
}

fn set_point(nodes: &mut [Node], idx: usize, p: Point) {
    if let Some(n) = nodes.get_mut(idx) {
        let p = rounded(p);
        (n.x, n.y) = (p.x, p.y);
    }
}

/// The corner glyph's layer for `master`, moved so its origin (the `origin` anchor, or the layer
/// origin) is at (0, 0) and scaled by `scale`, for which its intermediate layers are interpolated.
fn read_corner(glyph: &Glyph, master: &str, scale: Vec2) -> Result<CornerShape, String> {
    let layer = corner_layer(glyph, master).ok_or_else(|| format!("the corner glyph has no layer for master `{master}`"))?;
    let mut paths: Vec<Path> = layer_paths(layer).into_iter().map(|p| p.resolved().into_owned()).collect();
    if paths.is_empty() {
        return Err("the corner glyph has no paths".into());
    }
    let anchors = CornerAnchors {
        origin: anchor_point(layer, "origin").unwrap_or_default(),
        left: anchor_point(layer, "left"),
        right: anchor_point(layer, "right"),
    };
    let (points, scale) = sized_points(glyph, layer, &anchors, scale);
    // A curve cut at no number would draw such a corner without its first node.
    if !points.iter().all(|p| p.is_finite()) {
        return Err("the corner glyph has a coordinate that is not a finite number".into());
    }
    let mut points = points.into_iter();
    for (n, p) in paths.iter_mut().flat_map(Path::from_start_mut).zip(points.by_ref()) {
        (n.x, n.y) = (p.x, p.y);
    }
    let left = anchors.left.and_then(|_| points.next());
    let right = anchors.right.and_then(|_| points.next());
    let path = paths.remove(0);
    let mut corner = CornerShape::new(path, paths, left, right);
    if corner.path.nodes.len() < 2 {
        return Err("the corner glyph's path has fewer than two nodes".into());
    }
    corner.scale(scale);
    Ok(corner)
}

/// The width and height in percent an intermediate corner layer's name gives
/// (`Width 150 Height 100`); a missing one is 100, and `None` when it gives neither.
pub fn layer_size(name: &str) -> Option<(f64, f64)> {
    let lower = name.to_ascii_lowercase();
    let words: Vec<&str> = lower.split(|c: char| c.is_whitespace() || matches!(c, ':' | ',' | '%' | '=')).filter(|w| !w.is_empty()).collect();
    let (mut w, mut h) = (None, None);
    for pair in words.windows(2) {
        let &[key, value] = pair else { continue };
        let n = value.parse::<f64>().ok().filter(|n| n.is_finite() && *n > 0.0 && *n <= MAX_CORNER_SCALE * 100.0);
        match key {
            "width" => w = w.or(n),
            "height" => h = h.or(n),
            _ => {}
        }
    }
    if w.is_none() && h.is_none() {
        return None;
    }
    Some((w.unwrap_or(100.0), h.unwrap_or(100.0)))
}

/// The layer of a corner glyph that `master` shows: its own, or that of the first master with a drawing while it has none.
pub fn corner_layer<'a>(glyph: &'a Glyph, master: &str) -> Option<&'a Layer> {
    let drawn = |layer: &&Layer| !layer_paths(layer).is_empty();
    let own = glyph.layer(master);
    own.filter(drawn).or_else(|| glyph.layers.iter().filter(|layer| layer.is_master_layer()).find(drawn)).or(own)
}

fn layer_paths(layer: &Layer) -> Vec<&Path> {
    layer.shapes.iter().filter_map(|s| if let Shape::Path(p) = s { Some(p) } else { None }).collect()
}

fn anchor_point(layer: &Layer, name: &str) -> Option<Point> {
    layer.anchors.iter().rfind(|a| a.name == name).map(|a| Point::new(a.x, a.y))
}

/// The anchors of the corner glyph's master layer that the fitting reads: the place of `origin`
/// (the layer origin without one), `left` and `right`.
struct CornerAnchors {
    origin: Point,
    left: Option<Point>,
    right: Option<Point>,
}

impl CornerAnchors {
    /// What is fitted of `layer`, a layer of the corner glyph: every node of its paths, each path
    /// from its start node on, then the `left` and the `right` anchor where the master layer has them,
    /// all measured from the origin. An anchor `layer` lacks is at the master layer's offset.
    fn points(&self, layer: &Layer) -> Vec<Point> {
        let origin = anchor_point(layer, "origin").unwrap_or(self.origin).to_vec2();
        let mut out: Vec<Point> = Vec::new();
        for path in layer_paths(layer) {
            out.extend(path.resolved().from_start().map(|n| n.point() - origin));
        }
        for (name, master) in [("left", self.left), ("right", self.right)] {
            if let Some(master) = master {
                out.push(anchor_point(layer, name).map_or(master - self.origin.to_vec2(), |p| p - origin));
            }
        }
        out
    }
}

/// An intermediate layer of a corner glyph with the width and height its name gives.
struct SizedLayer<'a> {
    width: f64,
    height: f64,
    layer: &'a Layer,
}

/// The points [`CornerAnchors::points`] gives of a corner glyph's master layer `layer` when the
/// corner is scaled by `scale`, and the scale still to apply.
///
/// - Layers that vary one axis (the other at 100 %) are interpolated piecewise linearly with the
///   master layer at 100 %, extrapolated beyond them, and that axis is left with only the scale's
///   sign to apply. The differences the two axes make are added.
/// - An axis without such a layer is stretched.
/// - A layer that varies both axes replaces what the rules above give at its size. What it changes
///   there fades to nothing towards 100 % on either axis, so a scale halfway between 100 % and the
///   layer on both axes is halfway between the two outlines.
fn sized_points(glyph: &Glyph, layer: &Layer, anchors: &CornerAnchors, scale: Vec2) -> (Vec<Point>, Vec2) {
    let base = anchors.points(layer);
    let base_paths = layer_paths(layer);
    let compatible = |other: &[&Path]| other.len() == base_paths.len() && other.iter().zip(&base_paths).all(|(a, b)| a.nodes.len() == b.nodes.len());
    let sized: Vec<SizedLayer> = glyph
        .layers
        .iter()
        .filter(|l| l.master == layer.master && !l.is_master_layer())
        .filter_map(|l| {
            let (width, height) = layer_size(l.info.name.as_deref()?)?;
            compatible(&layer_paths(l)).then_some(SizedLayer { width, height, layer: l })
        })
        .collect();
    let (width, height) = (scale.x.abs() * 100.0, scale.y.abs() * 100.0);
    if sized.is_empty() || (width == 100.0 && height == 100.0) {
        return (base, scale);
    }
    let own_axis = |horizontal: bool| -> Vec<(f64, &Layer)> {
        let sizes = sized.iter().map(|s| if horizontal { (s.width, s.height, s.layer) } else { (s.height, s.width, s.layer) });
        sizes.filter(|&(this, other, _)| other == 100.0 && this != 100.0).map(|(this, _, l)| (this, l)).collect()
    };
    let (widths, heights) = (own_axis(true), own_axis(false));
    // The points at a size, from the layers that vary one axis and the stretch of the others.
    let by_axis = |w: f64, h: f64| -> Vec<Point> {
        let across = axis_change(&base, anchors, layer, &widths, w);
        let upright = axis_change(&base, anchors, layer, &heights, h);
        let stretch = (if widths.is_empty() { w / 100.0 } else { 1.0 }, if heights.is_empty() { h / 100.0 } else { 1.0 });
        let change = |of: &[Vec2], i: usize| of.get(i).copied().unwrap_or_default();
        let at = |(i, p): (usize, &Point)| {
            let p = *p + change(&across, i) + change(&upright, i);
            Point::new(p.x * stretch.0, p.y * stretch.1)
        };
        base.iter().enumerate().map(at).collect()
    };
    let mut out = by_axis(width, height);
    // What the layers that vary both axes change, at the corners of the cell the size lies in.
    let both: Vec<&SizedLayer> = sized.iter().filter(|s| s.width != 100.0 && s.height != 100.0).collect();
    if let Some((near_w, far_w, f)) = cell(both.iter().map(|s| s.width), width)
        && let Some((near_h, far_h, g)) = cell(both.iter().map(|s| s.height), height)
    {
        // The triangle of the cell that holds the size: along its diagonal only the ends count.
        let corners = [(near_w, near_h, 1.0 - f.max(g)), (far_w, near_h, f - f.min(g)), (near_w, far_h, g - f.min(g)), (far_w, far_h, f.min(g))];
        for (w, h, weight) in corners {
            let Some(s) = both.iter().find(|s| s.width == w && s.height == h).filter(|_| weight != 0.0) else { continue };
            for ((p, drawn), computed) in out.iter_mut().zip(anchors.points(s.layer)).zip(by_axis(w, h)) {
                *p += (drawn - computed) * weight;
            }
        }
    }
    (out, Vec2::new(1f64.copysign(scale.x), 1f64.copysign(scale.y)))
}

/// How far each point moves from the master layer's `base` at `percent` on one axis, by the
/// layers that vary that axis alone; empty when there are none.
fn axis_change(base: &[Point], anchors: &CornerAnchors, master: &Layer, layers: &[(f64, &Layer)], percent: f64) -> Vec<Vec2> {
    if layers.is_empty() || percent == 100.0 {
        return Vec::new();
    }
    let mut stops: Vec<(f64, &Layer)> = std::iter::once((100.0, master)).chain(layers.iter().copied()).collect();
    stops.sort_by(|a, b| a.0.total_cmp(&b.0));
    stops.dedup_by(|a, b| a.0 == b.0);
    // The pair of stops around the size, or the nearest pair when it is beyond them.
    let i = stops.iter().rposition(|s| s.0 <= percent).unwrap_or(0).min(stops.len().saturating_sub(2));
    let (Some(&(a, from)), Some(&(b, to))) = (stops.get(i), stops.get(i + 1)) else { return Vec::new() };
    let f = (percent - a) / (b - a);
    if !f.is_finite() {
        return Vec::new();
    }
    let ends = anchors.points(from).into_iter().zip(anchors.points(to));
    ends.zip(base).map(|((from, to), base)| from + (to - from) * f - *base).collect()
}

/// The two neighbouring sizes among 100 % and `sizes` that `percent` lies between, the one nearer
/// to 100 % first, and how far along it lies: more than 1 beyond the last size on its side of
/// 100 %. `None` at 100 % and on a side without a size.
fn cell(sizes: impl Iterator<Item = f64>, percent: f64) -> Option<(f64, f64, f64)> {
    let away = |s: f64| (s - 100.0).abs();
    let mut side: Vec<f64> = sizes.filter(|s| (*s > 100.0) == (percent > 100.0) && *s != 100.0).collect();
    if side.is_empty() || percent == 100.0 {
        return None;
    }
    side.push(100.0);
    side.sort_by(|a, b| away(*a).total_cmp(&away(*b)));
    side.dedup();
    let i = side.iter().rposition(|s| away(*s) <= away(percent)).unwrap_or(0).min(side.len().saturating_sub(2));
    let (near, far) = (*side.get(i)?, *side.get(i + 1)?);
    let along = (percent - near) / (far - near);
    along.is_finite().then_some((near, far, along))
}

#[cfg(test)]
#[path = "corner_tests.rs"]
mod tests;
