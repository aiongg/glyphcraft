//! The Master Compatibility view as data (H3.q.2): every source layer of one glyph placed as the view lays them out,
//! with its shapes, each path segment's match state against the rest of its group, and the lines that join
//! corresponding start nodes, component centres and anchors.
//!
//! Rows: `view.showMasterCompatibility`, `editView.masterCompatibility`, `masterCompatibility.*`,
//! `interpolation.compatibilityView`.
//!
//! Contract:
//! - Layers are compared as [`crate::compat`] compares them: the shapes are the paths and components (images left
//!   out), matched by index within a group of layers.
//! - The main sources (master layers in master order, then intermediate layers) form group 0; each alternate set is a
//!   group of its own, placed after a wider gap. Without usable sources (no designspace, or more masters than the
//!   sources allow) the master layers form group 0 in master order. A current layer that is no source (a backup) is
//!   placed first in group 0. At most [`MAX_PLACED`] layers are placed; [`CompatView::complete`] says whether every
//!   source was.
//! - Each layer starts where the one before it ends plus a quarter em and sits 0.08 em higher; the current layer stays
//!   at (0, 0). Everything is in font units with each layer's offset applied.
//! - A segment is incompatible when another layer of its group lacks the path, or when the first node whose kind, count
//!   or closedness differs is one of the segment's nodes (so every later segment is too). When the node counts differ,
//!   a closed path's closing segment is incompatible on both layers, since it joins different nodes on each. Otherwise
//!   it turns when its chord turns by more than [`crate::ANGLE_WARNING_DEGREES`] against another layer of the group.
//! - Where the stored nodes agree but the layers differ once corners and attachments are fitted
//!   ([`MismatchKind::Attachment`]), the segments that meet at the host node are incompatible.
//! - Lines join one group's layers in placed order; a layer that lacks the element gives its (0, 0). At most
//!   [`MAX_LINES`] line pieces are made, and as many for the probe lines of selected nodes.
//! - Nodes stand where the outline has them ([`Layer::resolved`]).
//! - Nothing here fails: an unreadable path or component is left out of the shapes.

use std::borrow::Cow;
use std::collections::BTreeSet;

use glyphcraft_geom::{Affine, BezPath, PathSeg, Piece, Point, Segment, segments};
use glyphcraft_model::{Component, Font, Glyph, Layer, Path, Shape};

use crate::ANGLE_WARNING_DEGREES;
use crate::compat::{MismatchKind, attachment_difference, fitted_shapes};
use crate::designspace::Designspace;
use crate::labels::layer_title;
use crate::sources::GlyphSources;

/// Most layers placed.
pub const MAX_PLACED: usize = 64;
/// Most shapes per layer and anchors per group joined with lines.
pub const MAX_LINKED: usize = 1_024;
/// Most line pieces (one between each neighbouring pair of a group's layers) made, and as many for the probe.
pub const MAX_LINES: usize = 4_000;
/// Most segments whose difference is spelled out.
const MAX_NOTES: usize = 4_000;
/// Most segment-against-layer comparisons; segments past this are left out and the view is not complete.
pub const MAX_COMPARISONS: usize = 4_000_000;
/// The gap after each layer, the rise from one layer to the next and the extra gap before an alternate set, as
/// shares of the em.
const GAP_EM: f64 = 0.25;
const RISE_EM: f64 = 0.08;
const GROUP_GAP_EM: f64 = 0.75;

/// The view of one glyph.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CompatView {
    pub layers: Vec<ViewLayer>,
    pub links: Vec<Link>,
    /// The lines of the selected nodes.
    pub probe: Vec<Link>,
    /// Every source layer was placed, every segment compared and every line made.
    pub complete: bool,
}

/// What a placed layer is to the glyph.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LayerRole {
    #[default]
    Master,
    Intermediate,
    Alternate,
    /// The current layer when it is no source (a backup layer).
    Other,
}

impl LayerRole {
    pub fn as_str(self) -> &'static str {
        match self {
            LayerRole::Master => "master",
            LayerRole::Intermediate => "intermediate",
            LayerRole::Alternate => "alternate",
            LayerRole::Other => "other",
        }
    }
}

/// One placed layer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewLayer {
    pub layer: String,
    /// The master name and special-layer label, as the view's texts name the layer.
    pub title: String,
    pub role: LayerRole,
    /// 0 for the main sources, then one group per alternate set.
    pub group: usize,
    /// Relative to the current layer, in font units.
    pub offset: (f64, f64),
    pub width: f64,
    /// The current (edited) layer.
    pub current: bool,
    pub shapes: Vec<ViewShape>,
    /// Each path segment with its state against the rest of the group; none when the group has one layer.
    pub segments: Vec<ViewSegment>,
}

/// One outline shape of a placed layer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewShape {
    /// The index among the layer's outline shapes (paths and components).
    pub index: usize,
    /// The index in the layer's shapes (images counted), as `glyph.swapShapes` takes it.
    pub slot: usize,
    /// The base glyph of a component; `None` for a path.
    pub component: Option<String>,
    pub outline: BezPath,
    /// Where the index is written: the start node or the component's centre; on the current layer only.
    pub label: Option<Point>,
}

/// How a segment matches its counterparts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum SegmentState {
    #[default]
    Compatible,
    /// Its chord turns by more than the warning angle against a layer of its group.
    Turns,
    /// It has no counterpart, or its nodes differ from that point on.
    Incompatible,
}

impl SegmentState {
    pub fn as_str(self) -> &'static str {
        match self {
            SegmentState::Compatible => "compatible",
            SegmentState::Turns => "turns",
            SegmentState::Incompatible => "incompatible",
        }
    }
}

/// One path segment of a placed layer and how it matches.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewSegment {
    /// The path's index among the layer's outline shapes.
    pub shape: usize,
    /// The node indices that start and end it.
    pub start: usize,
    pub end: usize,
    pub state: SegmentState,
    /// How it differs from its counterpart; empty for a compatible segment.
    pub note: String,
    pub path: BezPath,
}

/// What a line joins.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LinkKind {
    /// A path's start node (its first on-curve node).
    #[default]
    Start,
    /// A component's centre (the centre of its outline's bounds).
    Centre,
    Anchor,
    /// A selected node.
    Node,
}

impl LinkKind {
    pub fn as_str(self) -> &'static str {
        match self {
            LinkKind::Start => "start",
            LinkKind::Centre => "centre",
            LinkKind::Anchor => "anchor",
            LinkKind::Node => "node",
        }
    }
}

/// Where a line meets a layer.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LinkEnd {
    pub at: Point,
    /// The layer, as an index into [`CompatView::layers`].
    pub placed: usize,
    /// The shape's index in the layer's shapes (images counted); `None` for an anchor or a node, and where the layer
    /// lacks the shape.
    pub shape: Option<usize>,
}

/// A line across the layers of one group.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Link {
    pub kind: LinkKind,
    pub group: usize,
    /// The outline shape index for a start or centre line, the anchor name for an anchor line, `shape:node` for a
    /// node line.
    pub name: String,
    /// One end per layer of the group.
    pub ends: Vec<LinkEnd>,
    /// How the layers of the group differ in it; empty when they agree.
    pub note: String,
    /// The component base names or anchor names that differ within the group, with where they are written.
    pub mismatches: Vec<(Point, String)>,
}

/// The view of `glyph` with `current` as the edited layer, and the lines of the nodes `points` (shape index in the
/// current layer's shapes, node index).
pub fn view(font: &Font, glyph: &Glyph, current: &Layer, points: &BTreeSet<(usize, usize)>) -> CompatView {
    let (placed, all_placed) = placement(font, glyph, current);
    let stored = placed.iter().filter_map(|p| glyph.layers.iter().find(|l| l.id == p.layer).or((p.layer == current.id).then_some(current)));
    let resolved: Vec<Cow<Layer>> = stored.map(|l| l.resolved()).collect();
    let layers: Vec<&Layer> = resolved.iter().map(|l| &**l).collect();
    if layers.len() != placed.len() {
        return CompatView::default();
    }
    let mut out = CompatView { complete: all_placed, ..CompatView::default() };
    let mut budget = Budget { notes: 0, comparisons: 0, complete: true };
    let fitted = fitted_shapes(font, glyph);
    for (p, layer) in placed.iter().zip(&layers) {
        let others: Vec<&Layer> = placed.iter().zip(&layers).filter(|(q, l)| q.group == p.group && l.id != layer.id).map(|(_, l)| *l).collect();
        let mut view = place_layer(font, layer, p, &others, layer.id == current.id, &mut budget);
        for other in &others {
            let Some(MismatchKind::Attachment { kind, glyph, shape, node, .. }) = attachment_difference(layer, other, &fitted) else {
                continue;
            };
            let Some(shape) = view_shape(layer, shape) else { continue };
            // Stored differences are marked segment by segment already.
            for s in view.segments.iter_mut().filter(|s| s.shape == shape && (s.start == node || s.end == node)) {
                if s.state != SegmentState::Incompatible {
                    s.state = SegmentState::Incompatible;
                    s.note = format!(
                        "{}: the {kind} `{glyph}` at node {} of shape {} gives another outline than on {}",
                        view.title,
                        node.saturating_add(1),
                        shape.saturating_add(1),
                        layer_title(font, other)
                    );
                }
            }
        }
        out.layers.push(view);
    }
    let (links, links_complete) = links(font, &placed, &layers);
    out.links = links;
    out.probe = probe_links(&placed, &layers, current, points);
    out.complete = out.complete && budget.complete && links_complete;
    out
}

struct Budget {
    notes: usize,
    comparisons: usize,
    complete: bool,
}

/// Where a layer is placed.
struct Placed {
    layer: String,
    role: LayerRole,
    offset: (f64, f64),
    group: usize,
}

/// The layers placed for `glyph`, in order, `current` at (0, 0), and whether every source was placed.
fn placement(font: &Font, glyph: &Glyph, current: &Layer) -> (Vec<Placed>, bool) {
    let mut order: Vec<(String, usize, LayerRole)> = Vec::new();
    let mut all = true;
    let mut push = |id: &str, group: usize, role: LayerRole, order: &mut Vec<(String, usize, LayerRole)>| {
        if order.iter().any(|(l, _, _)| l == id) || !glyph.layers.iter().any(|l| l.id == id) {
            return;
        }
        if order.len() < MAX_PLACED {
            order.push((id.to_string(), group, role));
        } else {
            all = false;
        }
    };
    let sources = Designspace::new(font).ok().and_then(|ds| GlyphSources::of(font, &ds, &glyph.name).ok());
    match &sources {
        Some(s) => {
            for src in &s.main {
                let role = if src.is_master { LayerRole::Master } else { LayerRole::Intermediate };
                push(&src.layer_id, 0, role, &mut order);
            }
            for (k, set) in s.alternates.iter().enumerate() {
                for src in &set.sources {
                    push(&src.layer_id, k.saturating_add(1), LayerRole::Alternate, &mut order);
                }
            }
        }
        None => {
            for m in font.masters.iter() {
                if let Some(l) = glyph.layer(&m.id) {
                    push(&l.id, 0, LayerRole::Master, &mut order);
                }
            }
        }
    }
    if !order.iter().any(|(l, _, _)| *l == current.id) {
        order.insert(0, (current.id.clone(), 0, LayerRole::Other));
        if order.len() > MAX_PLACED {
            order.truncate(MAX_PLACED);
            all = false;
        }
    }
    let em = f64::from(font.units_per_em.max(1));
    let mut x = 0.0;
    let mut placed: Vec<Placed> = Vec::with_capacity(order.len());
    for (k, (id, group, role)) in order.into_iter().enumerate() {
        if placed.last().is_some_and(|p| p.group != group) {
            x += GROUP_GAP_EM * em;
        }
        let width = glyph.layers.iter().find(|l| l.id == id).map_or(current.width, |l| l.width);
        placed.push(Placed { layer: id, role, offset: (x, k as f64 * RISE_EM * em), group });
        x += if width.is_finite() { width.max(0.0) } else { 0.0 } + GAP_EM * em;
    }
    if let Some((cx, cy)) = placed.iter().find(|p| p.layer == current.id).map(|p| p.offset) {
        for p in &mut placed {
            p.offset = (p.offset.0 - cx, p.offset.1 - cy);
        }
    }
    (placed, all)
}

fn is_outline(s: &Shape) -> bool {
    matches!(s, Shape::Path(_) | Shape::Component(_))
}

/// The layer's outline shapes (paths and components; images left out), in order, with their index in the layer's
/// shapes.
fn outline_shapes(layer: &Layer) -> Vec<(usize, &Shape)> {
    layer.shapes.iter().enumerate().filter(|(_, s)| is_outline(s)).take(MAX_LINKED).collect()
}

/// The view's number for the shape an attachment's `shape` counts. The check counts unread shapes too, which the
/// view does not draw.
fn view_shape(layer: &Layer, shape: usize) -> Option<usize> {
    let mut all = layer.shapes.iter().filter(|s| !matches!(s, Shape::Image(_)));
    let before = all.by_ref().take(shape).filter(|s| is_outline(s)).count();
    all.next().filter(|s| is_outline(s)).map(|_| before)
}

fn place_layer(font: &Font, layer: &Layer, p: &Placed, others: &[&Layer], current: bool, budget: &mut Budget) -> ViewLayer {
    let shift = Affine::translate(p.offset);
    if layer.shapes.iter().filter(|s| is_outline(s)).count() > MAX_LINKED {
        budget.complete = false;
    }
    let mut shapes = Vec::new();
    for (index, (slot, shape)) in outline_shapes(layer).into_iter().enumerate() {
        let (outline, label, component) = match shape {
            Shape::Path(path) => (path.to_bez().ok(), start_node(path), None),
            Shape::Component(c) => (font.component_outline(c, &layer.master).ok(), Some(centre(font, c, &layer.master)), Some(c.glyph.clone())),
            _ => (None, None, None),
        };
        let Some(outline) = outline else { continue };
        let label = label.filter(|_| current).map(|q| shift * q);
        shapes.push(ViewShape { index, slot, component, outline: shift * outline, label });
    }
    let mut segments = segment_states(font, layer, others, budget);
    for s in &mut segments {
        s.path = shift * std::mem::take(&mut s.path);
    }
    let width = if layer.width.is_finite() { layer.width } else { 0.0 };
    ViewLayer {
        layer: layer.id.clone(),
        title: layer_title(font, layer),
        role: p.role,
        group: p.group,
        offset: p.offset,
        width,
        current,
        shapes,
        segments,
    }
}

fn start_node(path: &Path) -> Option<Point> {
    path.nodes.iter().find(|n| n.on_curve()).map(|n| n.point())
}

/// The centre of a component's outline, or its offset when it has none.
fn centre(font: &Font, c: &Component, master: &str) -> Point {
    use glyphcraft_geom::Shape as _;
    let fallback = c.affine() * Point::ZERO;
    match font.component_outline(c, master) {
        Ok(path) if !path.elements().is_empty() => {
            let centre = path.bounding_box().center();
            if centre.x.is_finite() && centre.y.is_finite() { centre } else { fallback }
        }
        _ => fallback,
    }
}

/// How a segment differs from its counterpart on another layer.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Difference {
    /// The other layer has no path at this place of the shape order.
    NoPath,
    /// The paths' segments differ at this node.
    Segments { node: usize },
    /// One path is open, the other closed.
    Closed,
    /// The paths have different numbers of nodes.
    Nodes { here: usize, there: usize },
    /// Compatible, but its chord turns by this many degrees.
    Turns(f64),
}

impl Difference {
    fn state(self) -> SegmentState {
        if matches!(self, Difference::Turns(_)) { SegmentState::Turns } else { SegmentState::Incompatible }
    }

    /// As the view says it of outline shape `shape` (from 0) of the layer called `here`, against the one called `there`.
    fn text(self, shape: usize, here: &str, there: &str) -> String {
        let shape = shape.saturating_add(1);
        match self {
            Difference::NoPath => format!("{here}: shape {shape} is a path, and {there} has no path in its place"),
            Difference::Segments { node } => {
                format!("{here}: shape {shape} has other segments than on {there} from node {} on", node.saturating_add(1))
            }
            Difference::Closed => format!("{here}: shape {shape} is open on one layer and closed on the other, {there}"),
            Difference::Nodes { here: a, there: b } => {
                format!("{here}: shape {shape} has {a} {nodes} against {b} on {there}", nodes = glyphcraft_model::noun(a, "node", "nodes"))
            }
            Difference::Turns(degrees) => format!("{here}: this segment of shape {shape} turns by {}° against {there}", degrees.round()),
        }
    }
}

/// Where the paths `p` and `q` first part, as a place counted from their start nodes, and how; `None` when their
/// nodes agree.
fn first_difference(p: &Path, q: &Path) -> Option<(usize, Difference)> {
    let (here, there) = (p.nodes.len(), q.nodes.len());
    let mut pairs = p.indices_from_start().zip(p.from_start().zip(q.from_start())).enumerate();
    match pairs.find(|(_, (_, (m, n)))| m.kind != n.kind).map(|(place, (node, _))| (place, node)) {
        // The node counts say more than where the kinds first part.
        Some((place, _)) if here != there => Some((place, Difference::Nodes { here, there })),
        Some((place, node)) => Some((place, Difference::Segments { node })),
        None if p.closed != q.closed => Some((0, Difference::Closed)),
        None => (here != there).then(|| (here.min(there), Difference::Nodes { here, there })),
    }
}

/// Each segment of each path of `layer` with its state against `others` (the rest of its group). Nothing without
/// other layers.
fn segment_states(font: &Font, layer: &Layer, others: &[&Layer], budget: &mut Budget) -> Vec<ViewSegment> {
    let mut out = Vec::new();
    if others.is_empty() {
        return out;
    }
    let other_shapes: Vec<Vec<(usize, &Shape)>> = others.iter().map(|l| outline_shapes(l)).collect();
    let here_title = layer_title(font, layer);
    for (o, (_, shape)) in outline_shapes(layer).into_iter().enumerate() {
        let Shape::Path(p) = shape else { continue };
        let p_start = p.start();
        // Per other layer: its path, the path's start node and where the two first part.
        let counterparts: Vec<Option<Counterpart>> = other_shapes
            .iter()
            .map(|shapes| match shapes.get(o) {
                Some((_, Shape::Path(q))) => Some((q, q.start(), first_difference(p, q))),
                _ => None,
            })
            .collect();
        for seg in segments(&p.node_points(), p.closed) {
            budget.comparisons = budget.comparisons.saturating_add(others.len());
            if budget.comparisons > MAX_COMPARISONS {
                budget.complete = false;
                return out;
            }
            // The first of the worst differences.
            let mut worst: Option<(Difference, &Layer)> = None;
            for (counterpart, other) in counterparts.iter().zip(others) {
                let found = match counterpart {
                    Some((q, q_start, first)) => compare((p, p_start), (*q, *q_start), *first, &seg),
                    None => Some(Difference::NoPath),
                };
                if let Some(found) = found
                    && worst.is_none_or(|(w, _)| found.state() > w.state())
                {
                    worst = Some((found, other));
                }
            }
            let mut note = String::new();
            if let Some((difference, other)) = worst
                && budget.notes < MAX_NOTES
            {
                budget.notes += 1;
                note = difference.text(o, &here_title, &layer_title(font, other));
            }
            out.push(ViewSegment {
                shape: o,
                start: seg.start,
                end: seg.end,
                state: worst.map_or(SegmentState::Compatible, |(d, _)| d.state()),
                note,
                path: piece_path(&seg.pieces),
            });
        }
    }
    out
}

/// A path of another layer at the same place, the index of its start node, and where it first parts from this one.
type Counterpart<'a> = (&'a Path, usize, Option<(usize, Difference)>);

/// One segment of path `p` against path `q`, each with the index of its start node, given where the two first part.
fn compare(p: (&Path, usize), q: (&Path, usize), first: Option<(usize, Difference)>, seg: &Segment) -> Option<Difference> {
    // Nodes count from the start node.
    let len = p.0.nodes.len().max(1);
    let place = |node: usize| (node + len - p.1.min(len)) % len;
    let (start, end) = (place(seg.start), place(seg.end));
    if let Some((from, difference)) = first {
        // The closing segment of a closed path runs back to the start node (its end is not after its start).
        let closing = end <= start;
        if start >= from
            || end >= from
            || seg.handles.iter().any(|&h| place(h) >= from)
            || (closing && matches!(difference, Difference::Nodes { .. }))
        {
            return Some(difference);
        }
    }
    let chord = |(path, from): (&Path, usize)| {
        let node = |place: usize| path.nodes.get((from + place) % path.nodes.len().max(1)).filter(|_| place < path.nodes.len());
        let (a, b) = (node(start)?, node(end)?);
        Some((b.x - a.x, b.y - a.y))
    };
    match (chord(p), chord(q)) {
        (Some(u), Some(v)) => turn(u, v).filter(|d| *d > ANGLE_WARNING_DEGREES).map(Difference::Turns),
        _ => None,
    }
}

fn piece_path(pieces: &[Piece]) -> BezPath {
    let mut path = BezPath::new();
    for (k, piece) in pieces.iter().enumerate() {
        let seg = match piece {
            Piece::Line(l) => PathSeg::Line(*l),
            Piece::Quad(q) => PathSeg::Quad(*q),
            Piece::Cubic(c) => PathSeg::Cubic(*c),
        };
        if k == 0 {
            path.move_to(piece.eval(0.0));
        }
        match seg {
            PathSeg::Line(l) => path.line_to(l.p1),
            PathSeg::Quad(q) => path.quad_to(q.p1, q.p2),
            PathSeg::Cubic(c) => path.curve_to(c.p1, c.p2, c.p3),
        }
    }
    path
}

/// The angle in degrees (0 to 180) between two directions; `None` when either has no length.
fn turn(u: (f64, f64), v: (f64, f64)) -> Option<f64> {
    let usable = |(x, y): (f64, f64)| x.is_finite() && y.is_finite() && x.hypot(y) > 1e-9;
    if !usable(u) || !usable(v) {
        return None;
    }
    let mut d = (v.1.atan2(v.0) - u.1.atan2(u.0)).to_degrees();
    if d > 180.0 {
        d -= 360.0;
    } else if d < -180.0 {
        d += 360.0;
    }
    Some(d.abs())
}

/// The lines of every group (start nodes, component centres and anchors), and whether all were made.
fn links(font: &Font, placed: &[Placed], layers: &[&Layer]) -> (Vec<Link>, bool) {
    let mut out = Vec::new();
    let mut lines = 0usize;
    let mut groups: Vec<usize> = placed.iter().map(|p| p.group).collect();
    groups.dedup();
    for group in groups {
        let members: Vec<(usize, &Layer)> =
            placed.iter().zip(layers).enumerate().filter(|(_, (p, _))| p.group == group).map(|(i, (_, l))| (i, *l)).collect();
        let shift = |i: usize, p: Point| placed.get(i).map_or(p, |pl| Point::new(p.x + pl.offset.0, p.y + pl.offset.1));
        let shapes: Vec<Vec<(usize, &Shape)>> = members.iter().map(|(_, l)| outline_shapes(l)).collect();
        let titles: Vec<String> = members.iter().map(|(_, l)| layer_title(font, l)).collect();
        let per_link = members.len().saturating_sub(1);
        let count = shapes.iter().map(Vec::len).max().unwrap_or(0);
        for s in 0..count {
            lines = lines.saturating_add(per_link);
            if lines > MAX_LINES {
                return (out, false);
            }
            let at_s: Vec<Option<&Shape>> = shapes.iter().map(|list| list.get(s).map(|(_, x)| *x)).collect();
            let component = at_s.iter().flatten().next().is_some_and(|x| matches!(x, Shape::Component(_)));
            let bases: Vec<Option<&str>> = at_s
                .iter()
                .map(|x| match x {
                    Some(Shape::Component(c)) => Some(c.glyph.as_str()),
                    _ => None,
                })
                .collect();
            let disagree = component && bases.windows(2).any(|w| matches!(w, [a, b] if a != b));
            let mut link = Link {
                kind: if component { LinkKind::Centre } else { LinkKind::Start },
                group,
                name: s.to_string(),
                note: shape_note(s, &at_s, &titles),
                ..Link::default()
            };
            for (k, (i, layer)) in members.iter().enumerate() {
                let at = match at_s.get(k).copied().flatten() {
                    Some(Shape::Path(p)) => start_node(p),
                    Some(Shape::Component(c)) => Some(centre(font, c, &layer.master)),
                    _ => None,
                };
                let point = shift(*i, at.unwrap_or(Point::ZERO));
                let slot = shapes.get(k).and_then(|l| l.get(s)).map(|(slot, _)| *slot);
                link.ends.push(LinkEnd { at: point, placed: *i, shape: slot });
                if disagree && let Some(base) = bases.get(k).copied().flatten() {
                    link.mismatches.push((point, base.to_string()));
                }
            }
            out.push(link);
        }
        let mut names: Vec<&str> = Vec::new();
        for (_, layer) in &members {
            for a in &layer.anchors {
                if names.len() < MAX_LINKED && !names.contains(&a.name.as_str()) {
                    names.push(&a.name);
                }
            }
        }
        for name in names {
            lines = lines.saturating_add(per_link);
            if lines > MAX_LINES {
                return (out, false);
            }
            let found: Vec<Option<Point>> =
                members.iter().map(|(_, l)| l.anchors.iter().rfind(|a| a.name == name).map(|a| Point::new(a.x, a.y))).collect();
            let disagree = found.iter().any(Option::is_none);
            let lacking: Vec<&str> = titles.iter().zip(&found).filter(|(_, at)| at.is_none()).map(|(t, _)| t.as_str()).collect();
            let note = if lacking.is_empty() { String::new() } else { format!("no anchor `{name}` on {}", lacking.join(", ")) };
            let mut link = Link { kind: LinkKind::Anchor, group, name: name.to_string(), note, ..Link::default() };
            for ((i, _), at) in members.iter().zip(&found) {
                let point = shift(*i, at.unwrap_or(Point::ZERO));
                link.ends.push(LinkEnd { at: point, placed: *i, shape: None });
                if disagree && at.is_some() {
                    link.mismatches.push((point, name.to_string()));
                }
            }
            out.push(link);
        }
    }
    (out, true)
}

/// How the layers of a group differ in the outline shape at `s` (each layer's, in order); empty when they agree in
/// what it is.
fn shape_note(s: usize, shapes: &[Option<&Shape>], titles: &[String]) -> String {
    let kind = |shape: &Option<&Shape>| match shape {
        Some(Shape::Path(_)) => "a path".to_string(),
        Some(Shape::Component(c)) => format!("a component of `{}`", c.glyph),
        _ => "missing".to_string(),
    };
    let kinds: Vec<String> = shapes.iter().map(kind).collect();
    let Some(first) = kinds.first() else { return String::new() };
    match kinds.iter().zip(titles).find(|(k, _)| *k != first).zip(titles.first()) {
        Some(((other, there), here)) => format!("shape {} is {first} on {here} and {other} on {there}", s.saturating_add(1)),
        None => String::new(),
    }
}

/// The lines of the nodes `points` (shape index in the current layer's shapes, node index) across the layers of its
/// group, matched by their place from the path's start node. A layer without the node gives its (0, 0).
fn probe_links(placed: &[Placed], layers: &[&Layer], current: &Layer, points: &BTreeSet<(usize, usize)>) -> Vec<Link> {
    if points.is_empty() {
        return Vec::new();
    }
    let Some(group) = placed.iter().find(|p| p.layer == current.id).map(|p| p.group) else { return Vec::new() };
    let members: Vec<(usize, &Placed, &Layer)> =
        placed.iter().zip(layers).enumerate().filter(|(_, (p, _))| p.group == group).map(|(i, (p, l))| (i, p, *l)).collect();
    let shapes: Vec<Vec<(usize, &Shape)>> = members.iter().map(|(_, _, l)| outline_shapes(l)).collect();
    let own = outline_shapes(current);
    let start = |s: &Shape| if let Shape::Path(p) = s { p.start() } else { 0 };
    let starts: Vec<Vec<usize>> = shapes.iter().map(|list| list.iter().map(|(_, s)| start(s)).collect()).collect();
    let own_starts: Vec<usize> = own.iter().map(|(_, s)| start(s)).collect();
    let per_link = members.len().saturating_sub(1).max(1);
    let mut out = Vec::new();
    for &(shape, node) in points.iter().take(MAX_LINES / per_link) {
        let Some(o) = own.iter().position(|(slot, _)| *slot == shape) else { continue };
        let mut link = Link { kind: LinkKind::Node, group, name: format!("{shape}:{node}"), ..Link::default() };
        // The node's place counted from its path's start node.
        let place = match own.get(o) {
            Some((_, Shape::Path(path))) if node < path.nodes.len() => {
                (node + path.nodes.len() - own_starts.get(o).copied().unwrap_or(0)) % path.nodes.len()
            }
            _ => node,
        };
        for (((i, p, _), list), starts) in members.iter().zip(&shapes).zip(&starts) {
            let at = match list.get(o) {
                Some((_, Shape::Path(path))) if place < path.nodes.len() => {
                    path.nodes.get((place + starts.get(o).copied().unwrap_or(0)) % path.nodes.len()).map(|n| n.point())
                }
                _ => None,
            };
            let at = at.unwrap_or(Point::ZERO);
            link.ends.push(LinkEnd { at: Point::new(at.x + p.offset.0, at.y + p.offset.1), placed: *i, shape: None });
        }
        out.push(link);
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use std::collections::BTreeSet;
    use std::sync::Arc;

    use glyphcraft_model::corner::CornerHint;
    use glyphcraft_model::plist::Value;
    use glyphcraft_model::{Axis, Family, Font, Glyph, GlyphTable, Layer, Master, Node, NodeKind, Path, PerAxis, RawShape, Shape};

    use super::{LinkKind, MAX_LINES, MAX_LINKED, MAX_PLACED, SegmentState, view};

    /// `masters` masters on a weight axis; glyph `n` with `counts[i]` squares, 200 units apart, on master `i` (the last
    /// count for the masters past the list).
    fn font(masters: usize, counts: &[usize]) -> Font {
        let mut f = Font::new("Compat");
        f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
        f.masters = Arc::new(
            (0..masters)
                .map(|i| Master { id: format!("m{i}"), name: format!("M{i}"), location: PerAxis::as_read(vec![i as f64]), ..Master::default() })
                .collect(),
        );
        let mut g = Glyph::new("n");
        for i in 0..masters {
            let count = counts.get(i).or(counts.last()).copied().unwrap_or(0);
            let mut l = Layer::new(format!("m{i}"), 600.0);
            l.shapes = (0..count).map(|k| Shape::Path(Path::rect(200.0 * k as f64, 0.0, 200.0 * k as f64 + 100.0, 100.0))).collect();
            g.layers.push(l);
        }
        f.glyphs = GlyphTable::from_glyphs(vec![Arc::new(g)]);
        f
    }

    #[test]
    fn a_missing_shape_marks_its_segments_and_its_line_runs_to_the_origin() {
        let f = font(2, &[2, 1]);
        let glyph = f.glyph("n").unwrap();
        let current = &glyph.layers[0];
        let v = view(&f, glyph, current, &[(0, 2), (1, 2)].into());
        assert!(v.complete);
        assert_eq!(v.layers.len(), 2);
        assert_eq!(v.layers[0].offset, (0.0, 0.0));
        let (dx, dy) = v.layers[1].offset;
        assert!(dx > 600.0 && dy > 0.0, "{dx} {dy}");
        assert!(v.layers[0].segments[..4].iter().all(|s| s.state == SegmentState::Compatible));
        assert_eq!(v.layers[0].segments[4].state, SegmentState::Incompatible);
        assert_eq!(v.layers[0].segments[4].note, "M0: shape 2 is a path, and M1 has no path in its place");
        assert_eq!((v.links[1].ends[1].at.x, v.links[1].ends[1].at.y, v.links[1].ends[1].shape), (dx, dy, None));
        assert_eq!(v.links[1].note, "shape 2 is a path on M0 and missing on M1");
        assert_eq!(v.probe.len(), 2);
        assert!(v.probe.iter().all(|l| l.kind == LinkKind::Node && l.ends.len() == 2));
        assert_eq!((v.probe[1].ends[1].at.x, v.probe[1].ends[1].at.y), (dx, dy), "M1 has no second shape");
    }

    /// An unread shape before the host path counts in the check's numbers and is not drawn.
    #[test]
    fn a_corner_behind_an_unread_shape_marks_its_own_path() {
        let mut f = font(2, &[2]);
        {
            let mut n = f.glyph_mut("n").unwrap();
            for l in &mut n.layers {
                l.shapes.insert(0, Shape::Raw(RawShape { family: Family::Ufo, value: Value::String("kept".into()) }));
            }
            n.layers[1].info.hints.push(CornerHint::new("_corner.a", 2, 3).to_hint());
        }
        let mut corner = Glyph::new("_corner.a");
        for i in 0..2 {
            let mut l = Layer::new(format!("m{i}"), 600.0);
            let points = [(0.0, 30.0), (-30.0, 30.0), (-30.0, 0.0), (15.0, 0.0)];
            let nodes = points.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect();
            l.shapes = vec![Shape::Path(Path::new(false, nodes))];
            corner.layers.push(l);
        }
        f.glyphs.push(corner);
        let glyph = f.glyph("n").unwrap();
        let v = view(&f, glyph, &glyph.layers[1], &BTreeSet::new());
        let marked: Vec<usize> = v.layers[1].segments.iter().filter(|s| s.state == SegmentState::Incompatible).map(|s| s.shape).collect();
        assert!(!marked.is_empty() && marked.iter().all(|&s| s == 1), "{marked:?}");
    }

    #[test]
    fn the_layers_and_lines_are_capped() {
        let f = font(2_000, &[1]);
        let glyph = f.glyph("n").unwrap();
        let v = view(&f, glyph, &glyph.layers[0], &BTreeSet::new());
        assert_eq!(v.layers.len(), MAX_PLACED);
        assert!(!v.complete);

        let f = font(5, &[MAX_LINKED]);
        let glyph = f.glyph("n").unwrap();
        let v = view(&f, glyph, &glyph.layers[0], &BTreeSet::new());
        let lines: usize = v.links.iter().map(|l| l.ends.len() - 1).sum();
        assert!(lines <= MAX_LINES, "{lines}");
        assert!(!v.complete);
    }
}
