//! The compatibility check: whether a glyph's layers can interpolate (M9.3).
//!
//! Rows: `compatibility.rules`, `compatibility.checkScope`, `compatibility.exportBlocked` (the
//! check), `compile.interpolationCompatibility`, `intermediateLayer.mustBeCompatible`,
//! `alternateLayer.compatibilityAmongThemselves`, parameter `Enforce Compatibility Check`.
//!
//! Contract:
//! - Two layers are compatible when they have the same shapes in the same order (paths and
//!   components counted together; images left out), each path the same node count, the same
//!   node kinds in the same order and the same closedness, each component the same base glyph,
//!   and the same anchors by count and name. Shapes the model keeps unread match each other.
//!   A closed path's nodes count from its start node, its first on-curve node, wherever the list
//!   has it ([`glyphcraft_model::Path::from_start`]): UFO sources of one font may list the
//!   off-curve nodes of the last segment at the end in one master and at the beginning in another.
//!   A variable font is made of layers whose anchors differ too: [`check_outlines`] leaves them out.
//! - Main sources are checked against each other; each alternate set against itself; each
//!   intermediate layer against every master layer (a guess on
//!   `intermediateLayer.mustBeCompatible`). Compatibility is an equivalence, so a group's layers
//!   are sorted into classes of mutually compatible layers; every layer outside the largest
//!   class (the first one on a tie) is reported against that class's first layer.
//! - The scope: masters with a non-zero weight at some static instance's location plus every
//!   master of a variable font setting not disabled, and every master of a designspace without
//!   such a setting, whose variable font has them all; Enforce Compatibility Check on widens the
//!   scope to every master, off hides the indicators.
//! - Only masters in the [`MasterPairs`] scope count. Intermediate layers count whenever some
//!   master of the scope does. An instance counts when it needs two or more masters; the scope
//!   is the union of the masters such instances need, a guess on `compatibility.checkScope`.
//!   The handbook speaks of pairs of masters; as compatibility is an equivalence, the union
//!   differs from pairs only when two groups of masters share no instance.
//! - Compatible layers next to each other in source order whose corresponding segments turn by
//!   more than [`crate::ANGLE_WARNING_DEGREES`] (the direction from a segment's first on-curve
//!   node to its last, a guess) get an [`AngleWarning`]; warnings do not make a glyph
//!   incompatible.
//! - The check never fails: a glyph it cannot read is reported as incompatible.
//! - Layers whose stored shapes match are compared again with their corners, caps, segment
//!   components and brushes fitted as an export fits them
//!   ([`glyphcraft_model::attach::fitted_glyph`]); a difference there is a
//!   [`MismatchKind::Attachment`]. [`check_stored`] leaves this out.
//! - [`crossings`] looks for shapes that are compatible in their stored order but stand in the wrong
//!   places, with the matching of the contour-order check (`glyphcraft_geom::contour_match`). Each
//!   layer of a group is compared with the last layer before it that had no crossing and is shaped
//!   like it, so the first layer's order is taken as right. Only another order that keeps the two
//!   compatible is reported; layers with an open path are left out.

use std::borrow::Cow;
use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::fmt;

use glyphcraft_geom::contour_match::{MAX_MATCHED_CONTOURS, Moments, better_order, contour, min_cost_matching, outline_moments};
use glyphcraft_geom::variation::VariationModel;
use glyphcraft_model::attach::{fitted_glyph, hint_origin, used_glyph};
use glyphcraft_model::{Font, Glyph, Layer, Node, NodeKind, Path, Shape, SourceFormat};

use crate::designspace::{Designspace, variable_settings};
use crate::labels::layer_title;
use crate::params::{self, enforce_compatibility};
use crate::regions::{self, SettingLimits};
use crate::sources::{GlyphSources, Source};
use crate::{ANGLE_WARNING_DEGREES, MAX_INSTANCES};

/// Most classes of mutually compatible layers kept per group; a layer that fits none of them is
/// reported against the largest.
const MAX_CLASSES: usize = 16;

/// Another shape order is reported when it scores below this, the default tolerance of the
/// contour-order check.
const CROSSING_SCORE: f64 = 0.95;

/// Most matching steps [`crossings`] spends on one glyph.
const MAX_CROSSING_WORK: u64 = 250_000_000;

/// A master's weight below this counts as zero.
const ZERO_WEIGHT: f64 = 1e-9;

/// What differs between two layers. Shape and node indices count from 0; shape indices count
/// paths and components (and shapes kept unread), images left out.
#[derive(Clone, Debug, PartialEq)]
pub enum MismatchKind {
    /// Different numbers of shapes (paths and components together).
    ShapeCount { a: usize, b: usize },
    /// A path in one layer where the other has a component, at shape index `shape`.
    ShapeKind { shape: usize },
    /// Paths at shape index `shape` with different node counts.
    NodeCount { shape: usize, a: usize, b: usize },
    /// Paths at shape index `shape` whose segments differ (line against curve, an on-curve node
    /// against a control point, or an open path against a closed one) at node `node` of the path
    /// in the first layer.
    SegmentType { shape: usize, node: usize },
    /// Components at shape index `shape` that refer to different glyphs.
    ComponentGlyph { shape: usize, a: String, b: String },
    /// Different numbers of anchors.
    AnchorCount { a: usize, b: usize },
    /// An anchor name one layer has and the other lacks.
    AnchorName { name: String },
    /// The stored shapes match, but not once the corners and attachments are fitted. `kind`
    /// (`corner`, `cap`, `segment` or `brush`) and `glyph` name the one held responsible, which
    /// sits on node `node` of the path at shape index `shape`; `difference` is what differs
    /// between the fitted shapes.
    Attachment { kind: &'static str, glyph: String, shape: usize, node: usize, difference: Box<MismatchKind> },
}

impl fmt::Display for MismatchKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MismatchKind::ShapeCount { a, b } => write!(f, "{a} {shapes} against {b}", shapes = glyphcraft_model::noun(a, "shape", "shapes")),
            MismatchKind::ShapeKind { shape } => write!(f, "shape {} is a path in one and a component in the other", shape + 1),
            MismatchKind::NodeCount { shape, a, b } => {
                write!(f, "shape {} has {a} {nodes} against {b}", shape + 1, nodes = glyphcraft_model::noun(a, "node", "nodes"))
            }
            MismatchKind::SegmentType { shape, node } => write!(f, "shape {} has different segments at node {}", shape + 1, node + 1),
            MismatchKind::ComponentGlyph { shape, a, b } => write!(f, "shape {} is a component of `{a}` against one of `{b}`", shape + 1),
            MismatchKind::AnchorCount { a, b } => write!(f, "{a} {anchors} against {b}", anchors = glyphcraft_model::noun(a, "anchor", "anchors")),
            MismatchKind::AnchorName { name } => write!(f, "only one has the anchor `{name}`"),
            MismatchKind::Attachment { kind, glyph, shape, node, difference } => {
                write!(f, "with the {kind} `{glyph}` on node {} of shape {} fitted, {difference}", node + 1, shape + 1)
            }
        }
    }
}

/// The first difference between two layers of a glyph.
#[derive(Clone, Debug, PartialEq)]
pub struct Mismatch {
    pub glyph: String,
    /// Layer ids.
    pub layer_a: String,
    pub layer_b: String,
    /// What a message calls the two ([`layer_title`]).
    pub names: [String; 2],
    pub kind: MismatchKind,
}

/// The difference as a person reads it: `Light and Bold differ: shape 2 has 12 nodes against 13`.
impl fmt::Display for Mismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b] = &self.names;
        write!(f, "{a} and {b} differ: {}", self.kind)
    }
}

/// Corresponding segments of two compatible layers that turn by more than
/// [`crate::ANGLE_WARNING_DEGREES`].
#[derive(Clone, Debug, PartialEq)]
pub struct AngleWarning {
    pub layer_a: String,
    pub layer_b: String,
    pub shape: usize,
    /// The on-curve node of `layer_a` that ends the segment.
    pub node: usize,
    /// The turn, in degrees.
    pub degrees: f64,
}

/// The result of checking one glyph.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Compat {
    /// Every pair of layers in scope is compatible.
    pub ok: bool,
    /// The first difference of each incompatible pair of layers.
    pub first_mismatch: Vec<Mismatch>,
    pub warnings: Vec<AngleWarning>,
}

/// The masters whose layers must be compatible with each other.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MasterPairs {
    /// Master ids, in the font's order.
    pub masters: Vec<String>,
    /// Whether the editor shows incompatibility indicators (Enforce Compatibility Check off hides
    /// them).
    pub indicators: bool,
}

/// Checks `sources` (one glyph's) within `scope`, the shapes as stored and as an export fits them.
pub fn check_glyph(font: &Font, sources: &GlyphSources, scope: &MasterPairs) -> Compat {
    let fitted = font.glyph(&sources.glyph).map(|g| fitted_shapes(font, g)).unwrap_or_default();
    check_fitted(font, sources, scope, &fitted, true)
}

/// [`check_glyph`] on the shapes alone, which is what a variable font needs: an anchor some layer
/// lacks varies over the layers that have it (`compile.instanceLayoutInterpolation`).
pub fn check_outlines(font: &Font, sources: &GlyphSources, scope: &MasterPairs) -> Compat {
    let fitted = font.glyph(&sources.glyph).map(|g| fitted_shapes(font, g)).unwrap_or_default();
    check_fitted(font, sources, scope, &fitted, false)
}

/// [`check_glyph`] on the stored shapes alone, which is what a static instance interpolates.
pub fn check_stored(font: &Font, sources: &GlyphSources, scope: &MasterPairs) -> Compat {
    check_fitted(font, sources, scope, &Fitted::new(), true)
}

/// The shapes of a glyph's layers with their corners and attachments fitted, by layer id; only the
/// layers the fitting changes.
pub(crate) type Fitted = HashMap<String, Vec<Shape>>;

pub(crate) fn fitted_shapes(font: &Font, glyph: &Glyph) -> Fitted {
    fitted_glyph(font, glyph).into_iter().filter_map(|(i, shapes)| Some((glyph.layers.get(i)?.id.clone(), shapes))).collect()
}

fn check_fitted(font: &Font, sources: &GlyphSources, scope: &MasterPairs, fitted: &Fitted, anchors: bool) -> Compat {
    let mut out = Compat { ok: true, ..Compat::default() };
    let Some(glyph) = font.glyph(&sources.glyph) else {
        out.ok = false;
        return out;
    };
    for (layers, complete) in layer_groups(font, glyph, sources, scope) {
        out.ok &= complete;
        check_group(font, &glyph.name, &layers, fitted, anchors, &mut out);
    }
    out
}

/// The layers in scope of the main sources and of each alternate set, each group with whether the
/// glyph has all of them. Sources at different values of a discrete axis never interpolate, so
/// each sub-space is a group of its own.
pub(crate) fn layer_groups<'a>(font: &Font, glyph: &'a Glyph, sources: &GlyphSources, scope: &MasterPairs) -> Vec<(Vec<&'a Layer>, bool)> {
    let in_scope = |s: &Source| scope.masters.contains(&s.master);
    let groups = std::iter::once(sources.main.as_slice()).chain(sources.alternates.iter().map(|a| a.sources.as_slice()));
    let place = |s: &Source| font.masters.iter().find(|m| m.id == s.master).map_or(Cow::Borrowed(&[][..]), |m| m.location.in_order(&font.axes));
    let mut spaces: Vec<Cow<'_, [f64]>> = Vec::new();
    for s in groups.clone().flatten() {
        if !spaces.iter().any(|at| regions::same_sub_space(font, at, &place(s))) {
            spaces.push(place(s));
        }
    }
    let mut out = Vec::new();
    for at in spaces {
        let here = |s: &Source| regions::same_sub_space(font, &at, &place(s));
        let any_master = sources.main.iter().any(|s| s.is_master && in_scope(s) && here(s));
        for group in groups.clone() {
            let mut layers = Vec::with_capacity(group.len());
            let mut complete = true;
            for s in group.iter().filter(|s| here(s)) {
                let counts = if s.is_master { in_scope(s) } else { any_master };
                if !counts {
                    continue;
                }
                match glyph.layers.iter().find(|l| l.id == s.layer_id) {
                    Some(l) => layers.push(l),
                    None => complete = false,
                }
            }
            out.push((layers, complete));
        }
    }
    out
}

/// Two shapes that match each other's places better than their own.
#[derive(Clone, Debug, PartialEq)]
pub struct Crossing {
    /// The layer whose order is taken as right, and the one that differs from it.
    pub layer_a: String,
    pub layer_b: String,
    /// The first shape of `layer_a` out of place, and the shape of `layer_b` that corresponds to it
    /// (indices as in [`MismatchKind`]).
    pub shape_a: usize,
    pub shape_b: usize,
    /// The shape order of `layer_b` that fits `layer_a`: every index of its shapes, images included,
    /// as `glyph.setShapeOrder` takes it.
    pub order: Vec<usize>,
    /// The cost of that order over the cost of the stored one.
    pub score: f64,
}

/// One path or component as the matching sees it.
struct Matched {
    /// Its index among the outline shapes and among all the layer's shapes.
    outline: usize,
    raw: usize,
    moments: Moments,
}

/// The paths, then the components, of a layer; `None` when a path is open or there are fewer than
/// two or more than [`MAX_MATCHED_CONTOURS`] of them.
fn matched_shapes(font: &Font, layer: &Layer) -> Option<Vec<Matched>> {
    let shapes: Vec<(usize, usize, &Shape)> =
        layer.shapes.iter().enumerate().filter(|(_, s)| !matches!(s, Shape::Image(_))).enumerate().map(|(o, (r, s))| (o, r, s)).collect();
    let count = shapes.iter().filter(|(_, _, s)| matches!(s, Shape::Path(_) | Shape::Component(_))).count();
    if !(2..=MAX_MATCHED_CONTOURS).contains(&count) || shapes.iter().any(|(_, _, s)| matches!(s, Shape::Path(p) if !p.closed)) {
        return None;
    }
    let paths = shapes.iter().filter_map(|&(outline, raw, s)| match s {
        Shape::Path(p) => Some(Matched { outline, raw, moments: contour(&p.resolved().node_points()).moments() }),
        _ => None,
    });
    let components = shapes.iter().filter_map(|&(outline, raw, s)| match s {
        Shape::Component(c) => Some(Matched { outline, raw, moments: outline_moments(font.component_outline(c, &layer.master).ok().as_ref()) }),
        _ => None,
    });
    Some(paths.chain(components).collect())
}

/// Whether the two layers have shapes that match one by one in their stored order.
fn same_structure(a: &Layer, b: &Layer) -> bool {
    let (sa, sb) = (outline_shapes(a), outline_shapes(b));
    sa.len() == sb.len() && sa.iter().zip(&sb).enumerate().all(|(i, (x, y))| shape_difference(i, x, y).is_none())
}

/// The crossing `b` has against `a`, layers of the same structure. `None` when the stored order is
/// as good as any, or a better one would make the layers incompatible.
fn crossing(a: &Layer, b: &Layer, items_a: &[Matched], items_b: &[Matched]) -> Option<Crossing> {
    let moments = |items: &[Matched]| -> Vec<Moments> { items.iter().map(|x| x.moments).collect() };
    let (ma, mb) = (moments(items_a), moments(items_b));
    let (score, matching) = better_order(&ma, &mb);
    let (score, matching) = matching.map(|m| (score, m)).filter(|_| score < CROSSING_SCORE).or_else(|| changed_places(&ma, &mb))?;
    let (sa, sb) = (outline_shapes(a), outline_shapes(b));
    let mut order: Vec<usize> = (0..b.shapes.len()).collect();
    let mut first: Option<(usize, usize)> = None;
    for (k, &j) in matching.iter().enumerate() {
        let (at, from) = (items_b.get(k)?, items_b.get(j)?);
        let x = items_a.get(k)?;
        if shape_difference(x.outline, sa.get(x.outline)?, sb.get(from.outline)?).is_some() {
            return None;
        }
        *order.get_mut(at.raw)? = from.raw;
        if j != k && first.is_none_or(|(shape, _)| x.outline < shape) {
            first = Some((x.outline, from.outline));
        }
    }
    let (shape_a, shape_b) = first?;
    Some(Crossing { layer_a: a.id.clone(), layer_b: b.id.clone(), shape_a, shape_b, order, score })
}

/// A better order that [`better_order`] leaves to the start point test: an outline and its counter that changed places look
/// like two paths that run the other way. It is the order when it explains the difference better than reversing does.
fn changed_places(a: &[Moments], b: &[Moments]) -> Option<(f64, Vec<usize>)> {
    let squared = |x: &[f64; 6], y: &[f64; 6]| x.iter().zip(y).map(|(x, y)| (y - x) * (y - x)).sum::<f64>();
    let costs: Vec<Vec<f64>> = a.iter().map(|x| b.iter().map(|y| squared(&x.green, &y.green)).collect()).collect();
    let matching = min_cost_matching(&costs)?;
    let cost: f64 = costs.iter().zip(&matching).filter_map(|(row, &j)| row.get(j)).sum();
    let stored: f64 = a.iter().zip(b).map(|(x, y)| squared(&x.green, &y.green)).sum();
    // The first of the six is the signed size: its sign is the direction.
    let reversed: f64 = a
        .iter()
        .zip(b)
        .map(|(x, y)| {
            let mut y = y.green;
            y[0] = -y[0];
            squared(&x.green, &y)
        })
        .sum();
    (cost < CROSSING_SCORE * stored.min(reversed)).then(|| (cost / stored, matching))
}

/// The shapes of `sources` (one glyph's) within `scope` that would interpolate better in another
/// order. `Err` holds why the glyph is not looked at to the end.
pub fn crossings(font: &Font, sources: &GlyphSources, scope: &MasterPairs) -> Result<Vec<Crossing>, String> {
    let Some(glyph) = font.glyph(&sources.glyph) else { return Ok(Vec::new()) };
    let mut out: Vec<Crossing> = Vec::new();
    let mut work = 0u64;
    for (layers, _) in layer_groups(font, glyph, sources, scope) {
        // The layers others are compared with, each with its shapes.
        let mut settled: Vec<(&Layer, Vec<Matched>)> = Vec::new();
        for layer in layers {
            let Some(items) = matched_shapes(font, layer) else { continue };
            let found = match settled.iter().rev().find(|(r, _)| same_structure(r, layer)) {
                Some((reference, of_reference)) => {
                    let n = items.len() as u64;
                    work = work.saturating_add(n.saturating_pow(3).saturating_mul(4));
                    if work > MAX_CROSSING_WORK {
                        return Err(format!("matching the glyph's shapes would take more than {MAX_CROSSING_WORK} steps"));
                    }
                    crossing(reference, layer, of_reference, &items)
                }
                None => None,
            };
            match found {
                // An alternate set borrows main layers, whose pairs were reported already.
                Some(c) => {
                    if !out.iter().any(|o| o.layer_a == c.layer_a && o.layer_b == c.layer_b) {
                        out.push(c);
                    }
                }
                None => settled.push((layer, items)),
            }
        }
    }
    Ok(out)
}

/// The paths, components and unread shapes of a layer, in order.
pub(crate) fn outline_shapes(layer: &Layer) -> Vec<&Shape> {
    layer.shapes.iter().filter(|s| !matches!(s, Shape::Image(_))).collect()
}

fn check_group(font: &Font, glyph: &str, layers: &[&Layer], fitted: &Fitted, anchors: bool, out: &mut Compat) {
    if layers.len() < 2 {
        return;
    }
    let shapes: Vec<Vec<&Shape>> = layers.iter().map(|l| outline_shapes(l)).collect();
    let item = |i: usize| layers.get(i).copied().zip(shapes.get(i));
    let differ = |i: usize, j: usize| match (item(i), item(j)) {
        (Some((a, sa)), Some((b, sb))) => shapes_difference(sa, sb)
            .or_else(|| if anchors { anchors_difference(a, b) } else { None })
            .or_else(|| attachment_difference(a, b, fitted)),
        _ => None,
    };
    let mut classes: Vec<Vec<usize>> = Vec::new();
    let mut strays = Vec::new();
    for i in 0..layers.len() {
        let fits = classes.iter().position(|c| c.first().is_some_and(|&r| differ(r, i).is_none()));
        if let Some(c) = fits.and_then(|n| classes.get_mut(n)) {
            c.push(i);
        } else if classes.len() < MAX_CLASSES {
            classes.push(vec![i]);
        } else {
            strays.push(i);
        }
    }
    let mut main = 0;
    for (n, c) in classes.iter().enumerate() {
        if c.len() > classes.get(main).map_or(0, Vec::len) {
            main = n;
        }
    }
    let reference = classes.get(main).and_then(|c| c.first()).copied().unwrap_or(0);
    let others = classes.iter().enumerate().filter(|(n, _)| *n != main).flat_map(|(_, c)| c.iter()).chain(&strays);
    for &i in others {
        let (Some(kind), Some((a, _)), Some((b, _))) = (differ(reference, i), item(reference), item(i)) else { continue };
        out.ok = false;
        let names = [layer_title(font, a), layer_title(font, b)];
        out.first_mismatch.push(Mismatch { glyph: glyph.to_string(), layer_a: a.id.clone(), layer_b: b.id.clone(), names, kind });
    }
    for c in &classes {
        for pair in c.windows(2) {
            if let [i, j] = *pair
                && let (Some((a, sa)), Some((b, sb))) = (item(i), item(j))
            {
                angle_warnings(a, sa, b, sb, &mut out.warnings);
            }
        }
    }
}

/// The first difference between two layers' outline shapes.
fn shapes_difference(sa: &[&Shape], sb: &[&Shape]) -> Option<MismatchKind> {
    if sa.len() != sb.len() {
        return Some(MismatchKind::ShapeCount { a: sa.len(), b: sb.len() });
    }
    sa.iter().zip(sb).enumerate().find_map(|(shape, (x, y))| shape_difference(shape, x, y))
}

/// The first difference between the anchors of layers `a` and `b`.
fn anchors_difference(a: &Layer, b: &Layer) -> Option<MismatchKind> {
    if a.anchors.len() != b.anchors.len() {
        return Some(MismatchKind::AnchorCount { a: a.anchors.len(), b: b.anchors.len() });
    }
    let names_a: HashSet<&str> = a.anchors.iter().map(|x| x.name.as_str()).collect();
    let names_b: HashSet<&str> = b.anchors.iter().map(|x| x.name.as_str()).collect();
    let lone =
        a.anchors.iter().find(|x| !names_b.contains(x.name.as_str())).or_else(|| b.anchors.iter().find(|x| !names_a.contains(x.name.as_str())));
    lone.map(|x| MismatchKind::AnchorName { name: x.name.clone() })
}

/// One way in which two paths at the same place of two layers differ, so that they do not interpolate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathDifference {
    /// Different numbers of nodes.
    NodeCount { a: usize, b: usize },
    /// Another kind of node at the same place from the start node on; `node` is its index in the first path.
    NodeKind { node: usize, a: NodeKind, b: NodeKind },
    /// One is open and the other closed; `a` is whether the first is closed.
    Closed { a: bool },
}

/// Every difference between two paths at the same place of two layers, none when they interpolate. Nodes are compared
/// from the start nodes on, wherever the lists have them, and only when both paths have the same number of them.
pub fn path_differences<'a>(p: &'a Path, q: &'a Path) -> impl Iterator<Item = PathDifference> + 'a {
    let (a, b) = (p.nodes.len(), q.nodes.len());
    let kinds = (a == b).then(|| p.indices_from_start().zip(p.from_start().zip(q.from_start()))).into_iter().flatten();
    let kinds = kinds.filter(|(_, (m, n))| m.kind != n.kind).map(|(node, (m, n))| PathDifference::NodeKind { node, a: m.kind, b: n.kind });
    let count = (a != b).then_some(PathDifference::NodeCount { a, b });
    count.into_iter().chain(kinds).chain((p.closed != q.closed).then_some(PathDifference::Closed { a: p.closed }))
}

/// The difference between the shapes at outline index `shape` of two layers.
fn shape_difference(shape: usize, x: &Shape, y: &Shape) -> Option<MismatchKind> {
    match (x, y) {
        (Shape::Path(p), Shape::Path(q)) => path_differences(p, q).next().map(|d| match d {
            PathDifference::NodeCount { a, b } => MismatchKind::NodeCount { shape, a, b },
            PathDifference::NodeKind { node, .. } => MismatchKind::SegmentType { shape, node },
            PathDifference::Closed { .. } => MismatchKind::SegmentType { shape, node: 0 },
        }),
        (Shape::Component(c), Shape::Component(d)) => {
            (c.glyph != d.glyph).then(|| MismatchKind::ComponentGlyph { shape, a: c.glyph.clone(), b: d.glyph.clone() })
        }
        (Shape::Raw(_), Shape::Raw(_)) => None,
        _ => Some(MismatchKind::ShapeKind { shape }),
    }
}

/// How layers `a` and `b`, whose stored shapes match, differ once fitted; `None` when they do not.
pub(crate) fn attachment_difference(a: &Layer, b: &Layer, fitted: &Fitted) -> Option<MismatchKind> {
    if !fitted.contains_key(&a.id) && !fitted.contains_key(&b.id) {
        return None;
    }
    let shapes =
        |l: &Layer| -> Vec<Shape> { fitted.get(&l.id).unwrap_or(&l.shapes).iter().filter(|s| !matches!(s, Shape::Image(_))).cloned().collect() };
    let (sa, sb) = (shapes(a), shapes(b));
    let difference = if sa.len() != sb.len() {
        MismatchKind::ShapeCount { a: sa.len(), b: sb.len() }
    } else {
        sa.iter().zip(&sb).enumerate().find_map(|(i, (x, y))| shape_difference(i, x, y))?
    };
    Some(match responsible(a, b, &difference) {
        Some(Placed { kind, glyph, shape, node, .. }) => MismatchKind::Attachment { kind, glyph, shape, node, difference: Box::new(difference) },
        None => difference,
    })
}

/// A corner or attachment of a layer: the outline index of its host path, the node there, and that
/// node's place counted from the path's start node.
struct Placed {
    kind: &'static str,
    glyph: String,
    shape: usize,
    node: usize,
    place: usize,
}

fn placed(layer: &Layer) -> Vec<Placed> {
    layer
        .info
        .hints
        .iter()
        .filter(|h| used_glyph(h).is_some())
        .filter_map(|h| {
            let (kind, glyph, raw, node) = hint_origin(h)?;
            let Some(Shape::Path(path)) = layer.shapes.get(raw) else { return None };
            let shape = layer.shapes.iter().take(raw).filter(|s| !matches!(s, Shape::Image(_))).count();
            // The file counts a closed path's start node last.
            let node = if path.closed && node < path.nodes.len() { (node + 1) % path.nodes.len() } else { node };
            let place = path.indices_from_start().position(|i| i == node).unwrap_or(node);
            Some(Placed { kind, glyph: glyph.to_string(), shape, node, place })
        })
        .collect()
}

/// The corner or attachment behind `difference`: one that only one of the layers has at its place,
/// else one on the shape that differs, else any.
fn responsible(a: &Layer, b: &Layer, difference: &MismatchKind) -> Option<Placed> {
    let differing = match *difference {
        MismatchKind::ShapeKind { shape }
        | MismatchKind::NodeCount { shape, .. }
        | MismatchKind::SegmentType { shape, .. }
        | MismatchKind::ComponentGlyph { shape, .. } => Some(shape),
        _ => None,
    };
    let (mut pa, mut pb) = (placed(a), placed(b));
    let place = |p: &Placed| (p.kind, p.shape, p.place);
    let places_a: HashSet<_> = pa.iter().map(place).collect();
    let places_b: HashSet<_> = pb.iter().map(place).collect();
    if let Some(i) = pa.iter().position(|p| !places_b.contains(&place(p))) {
        return Some(pa.swap_remove(i));
    }
    if let Some(i) = pb.iter().position(|p| !places_a.contains(&place(p))) {
        return Some(pb.swap_remove(i));
    }
    let mut all = pa;
    all.append(&mut pb);
    let at = all.iter().position(|p| Some(p.shape) == differing).unwrap_or(0);
    (at < all.len()).then(|| all.swap_remove(at))
}

/// Warnings for the segments of compatible layers `a` and `b` whose direction (first on-curve
/// node to last) turns by more than the threshold.
fn angle_warnings(a: &Layer, sa: &[&Shape], b: &Layer, sb: &[&Shape], out: &mut Vec<AngleWarning>) {
    for (shape, (x, y)) in sa.iter().zip(sb).enumerate() {
        let (Shape::Path(p), Shape::Path(q)) = (x, y) else { continue };
        let (p, q) = (p.resolved(), q.resolved());
        let (of_p, of_q): (Vec<&Node>, Vec<&Node>) = (p.from_start().collect(), q.from_start().collect());
        // The on-curve nodes, by their place from the start, each with its index in `p`.
        let on: Vec<(usize, usize)> =
            p.indices_from_start().enumerate().filter(|(place, _)| of_p.get(*place).is_some_and(|n| n.on_curve())).collect();
        for (k, &(end, node)) in on.iter().enumerate() {
            let start = match k.checked_sub(1) {
                Some(prev) => on.get(prev),
                None if p.closed && on.len() > 1 => on.last(),
                None => None,
            };
            let Some(&(start, _)) = start else { continue };
            let (Some(p0), Some(p1), Some(q0), Some(q1)) = (of_p.get(start), of_p.get(end), of_q.get(start), of_q.get(end)) else {
                continue;
            };
            let Some(degrees) = turn((p1.x - p0.x, p1.y - p0.y), (q1.x - q0.x, q1.y - q0.y)) else { continue };
            if degrees > ANGLE_WARNING_DEGREES {
                out.push(AngleWarning { layer_a: a.id.clone(), layer_b: b.id.clone(), shape, node, degrees });
            }
        }
    }
}

/// The angle in degrees (0 to 180) between two directions; `None` when either has no length or
/// is not finite.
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

/// The masters the variable font settings of a font need, the same for every sub-space of its designspace.
#[derive(Default)]
struct SettingMasters {
    needed: HashSet<String>,
    /// A setting whose designspace cannot be built needs them all.
    all: bool,
}

impl SettingMasters {
    fn of(font: &Font) -> Self {
        let mut out = Self::default();
        let settings = variable_settings(font);
        if settings.is_empty() {
            // The sources of a designspace are there for one variable font, which needs them all.
            out.all = font.source.format == SourceFormat::Designspace;
            return out;
        }
        let document = regions::kept_document(font);
        let limits = SettingLimits::new(font, document.as_ref());
        // Settings that disable the same masters, carry the same Axis Mappings and take the same of each axis have the
        // same masters: each such designspace is built once.
        let mut built: HashSet<(Vec<String>, Option<String>, String)> = HashSet::new();
        for i in settings.into_iter().filter(|i| *i < MAX_INSTANCES) {
            let Some(inst) = font.instances.get(i) else { continue };
            let Ok(taken) = limits.of(i) else {
                out.all = true;
                continue;
            };
            let mut disabled = params::disabled_masters(inst);
            disabled.sort();
            disabled.dedup();
            let mappings = inst.params.get(params::AXIS_MAPPINGS).map(|v| format!("{v:?}"));
            if !built.insert((disabled, mappings, format!("{taken:?}"))) {
                continue;
            }
            match Designspace::for_setting_within(font, i, || Ok(taken)) {
                Ok(ds) if ds.masters().len() >= 2 => out.needed.extend(ds.masters().iter().map(|m| m.id.clone())),
                Ok(_) => {}
                Err(_) => out.all = true,
            }
        }
        out
    }
}

/// The compatibility scope of `font` in `designspace`.
pub fn scope(font: &Font, designspace: &Designspace) -> MasterPairs {
    scope_with(font, designspace, &OnceCell::new())
}

/// [`scope`], with the masters of the settings worked out when they are first needed.
fn scope_with(font: &Font, designspace: &Designspace, settings: &OnceCell<SettingMasters>) -> MasterPairs {
    // The whole designspace of a font with discrete axes: each sub-space has its own scope.
    if regions::has_discrete_axes(font)
        && designspace.pinned().is_empty()
        && let Ok(spaces) = regions::sub_space_locations(font)
    {
        let mut needed: HashSet<String> = HashSet::new();
        let mut indicators = true;
        for at in spaces {
            let Ok(ds) = Designspace::for_discrete(font, &at) else { continue };
            let part = scope_with(font, &ds, settings);
            indicators = part.indicators;
            needed.extend(part.masters);
        }
        let masters = designspace.masters().iter().filter(|m| needed.contains(&m.id)).map(|m| m.id.clone()).collect();
        return MasterPairs { masters, indicators };
    }
    let ids: Vec<&str> = designspace.masters().iter().map(|m| m.id.as_str()).collect();
    let enforce = enforce_compatibility(font);
    let indicators = enforce != Some(false);
    if enforce == Some(true) {
        return MasterPairs { masters: ids.iter().map(|s| s.to_string()).collect(), indicators };
    }
    let mut needed = vec![false; ids.len()];
    let index: HashMap<&str, usize> = ids.iter().enumerate().rev().map(|(k, id)| (*id, k)).collect();
    let mut mark = |id: &str| {
        if let Some(n) = index.get(id).and_then(|i| needed.get_mut(*i)) {
            *n = true;
        }
    };
    let settings = settings.get_or_init(|| SettingMasters::of(font));
    for id in &settings.needed {
        mark(id);
    }
    if settings.all && ids.len() >= 2 {
        for id in &ids {
            mark(id);
        }
    }
    let model = master_model(designspace);
    for i in 0..font.instances.len().min(MAX_INSTANCES) {
        if font.instances.get(i).is_some_and(|inst| inst.kind.as_deref() == Some("variable")) {
            continue;
        }
        if font.instances.get(i).is_some_and(|inst| !designspace.admits_location(&inst.location.in_order(&font.axes))) {
            continue;
        }
        let weights = model.as_ref().and_then(|m| {
            let location = designspace.instance_location(font, i).ok()?;
            let normalized = designspace.to_normalized(&location).ok()?;
            Some(m.master_scalars(&normalized.0))
        });
        let used: Vec<&str> = match &weights {
            Some(w) => ids.iter().zip(w).filter(|(_, x)| x.abs() > ZERO_WEIGHT).map(|(id, _)| *id).collect(),
            None => ids.clone(),
        };
        if used.len() >= 2 {
            for m in used {
                mark(m);
            }
        }
    }
    // Without any instance or setting a variable font is built of all masters.
    if font.instances.is_empty() && ids.len() >= 2 {
        needed.fill(true);
    }
    let masters = ids.iter().zip(&needed).filter(|(_, n)| **n).map(|(id, _)| id.to_string()).collect();
    MasterPairs { masters, indicators }
}

/// The variation model of the designspace's masters, extrapolating.
fn master_model(designspace: &Designspace) -> Option<VariationModel> {
    let locations: Vec<Vec<f64>> =
        designspace.masters().iter().map(|m| designspace.to_normalized(&m.location).map(|n| n.0)).collect::<Result<_, _>>().ok()?;
    VariationModel::new(&locations, true).ok()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use glyphcraft_model::attach::{CapHint, insert_all};
    use glyphcraft_model::corner::CornerHint;
    use glyphcraft_model::plist::Value;
    use glyphcraft_model::{Anchor, Component, Family, Instance, Layer, Node, NodeKind, Path, PerAxis, Shape};

    use super::*;
    use crate::designspace::Location;
    use crate::params::ENFORCE_COMPATIBILITY_CHECK;
    use crate::sources::AlternateSet;
    use crate::sources::tests::{font_with, glyph, layer, master, rect, two_masters};

    fn source(layer_id: &str, master: &str, at: f64, is_master: bool) -> Source {
        Source { layer_id: layer_id.into(), master: master.into(), location: Location(vec![at]), is_master }
    }

    fn both() -> MasterPairs {
        MasterPairs { masters: vec!["thin".into(), "black".into()], indicators: true }
    }

    /// A rectangle, a component of `b` and the anchors `top` and `bottom`.
    fn base(master: &str, id: &str) -> Layer {
        let mut l = layer(master, id, vec![rect(100.0), Shape::Component(Component::new("b", 0.0, 0.0))]);
        l.anchors = vec![Anchor::new("top", 50.0, 700.0), Anchor::new("bottom", 50.0, 0.0)];
        l
    }

    fn pair(black: Layer) -> (Font, GlyphSources) {
        let font = two_masters(vec![glyph("a", vec![base("thin", "thin"), black])]);
        let sources = GlyphSources {
            glyph: "a".into(),
            main: vec![source("thin", "thin", 100.0, true), source("black", "black", 900.0, true)],
            ..GlyphSources::default()
        };
        (font, sources)
    }

    fn check_pair(black: Layer) -> Compat {
        let (font, sources) = pair(black);
        check_glyph(&font, &sources, &both())
    }

    fn outlines_match(black: &Layer) -> bool {
        let (font, sources) = pair(black.clone());
        check_outlines(&font, &sources, &both()).ok
    }

    fn line(x: f64, y: f64) -> Node {
        Node::new(x, y, NodeKind::Line)
    }

    #[test]
    #[allow(clippy::type_complexity)]
    fn each_compatibility_rule_broken_once_is_reported() {
        assert_eq!(check_pair(base("black", "black")), Compat { ok: true, ..Compat::default() });
        let broken: Vec<(Box<dyn Fn(&mut Layer)>, MismatchKind)> = vec![
            (Box::new(|l| l.shapes.push(rect(10.0))), MismatchKind::ShapeCount { a: 2, b: 3 }),
            (Box::new(|l| l.shapes.reverse()), MismatchKind::ShapeKind { shape: 0 }),
            (
                Box::new(|l| {
                    if let Some(Shape::Path(p)) = l.shapes.first_mut() {
                        p.nodes.push(line(0.0, 350.0));
                    }
                }),
                MismatchKind::NodeCount { shape: 0, a: 4, b: 5 },
            ),
            (
                Box::new(|l| {
                    if let Some(Shape::Path(p)) = l.shapes.first_mut() {
                        p.nodes = vec![
                            line(0.0, 0.0),
                            Node::new(100.0, 0.0, NodeKind::OffCurve),
                            Node::new(100.0, 700.0, NodeKind::OffCurve),
                            Node::new(0.0, 700.0, NodeKind::Curve),
                        ];
                    }
                }),
                MismatchKind::SegmentType { shape: 0, node: 1 },
            ),
            (
                Box::new(|l| {
                    if let Some(Shape::Component(c)) = l.shapes.get_mut(1) {
                        c.glyph = "c".into();
                    }
                }),
                MismatchKind::ComponentGlyph { shape: 1, a: "b".into(), b: "c".into() },
            ),
            (Box::new(|l| l.anchors.push(Anchor::new("ogonek", 0.0, 0.0))), MismatchKind::AnchorCount { a: 2, b: 3 }),
            (
                Box::new(|l| {
                    if let Some(a) = l.anchors.first_mut() {
                        a.name = "center".into();
                    }
                }),
                MismatchKind::AnchorName { name: "top".into() },
            ),
        ];
        for (change, kind) in broken {
            let mut black = base("black", "black");
            change(&mut black);
            let c = check_pair(black.clone());
            assert!(!c.ok, "{kind:?}");
            let m = c.first_mismatch.first().unwrap();
            assert_eq!((m.layer_a.as_str(), m.layer_b.as_str(), &m.kind), ("thin", "black", &kind));
            assert!(m.to_string().starts_with("Thin and Black differ: "), "{m}");
            let anchors = matches!(kind, MismatchKind::AnchorCount { .. } | MismatchKind::AnchorName { .. });
            assert_eq!(outlines_match(&black), anchors, "{kind:?}");
        }
        // Moving points, anchors and components keeps layers compatible; an image is no shape.
        let mut moved = base("black", "black");
        if let Some(Shape::Path(p)) = moved.shapes.first_mut() {
            *p = Path::rect(0.0, 0.0, 300.0, 700.0);
        }
        moved.anchors.reverse();
        moved.shapes.push(Shape::Image(Box::default()));
        assert!(check_pair(moved).ok);
    }

    #[test]
    fn the_layer_at_odds_with_the_rest_is_the_one_reported() {
        let odd = layer("bold", "bold", vec![rect(100.0), rect(10.0)]);
        let g = glyph("o", vec![layer("thin", "thin", vec![rect(100.0)]), odd, layer("black", "black", vec![rect(300.0)])]);
        let font = two_masters(vec![g]);
        let sources = GlyphSources {
            glyph: "o".into(),
            main: vec![source("thin", "thin", 100.0, true), source("bold", "bold", 600.0, true), source("black", "black", 900.0, true)],
            ..GlyphSources::default()
        };
        let scope = MasterPairs { masters: vec!["thin".into(), "bold".into(), "black".into()], indicators: true };
        let c = check_glyph(&font, &sources, &scope);
        assert!(!c.ok);
        assert_eq!(c.first_mismatch.len(), 1);
        let m = c.first_mismatch.first().unwrap();
        assert_eq!((m.layer_a.as_str(), m.layer_b.as_str()), ("thin", "bold"));
        // Out of scope, the odd master is not checked.
        let narrow = MasterPairs { masters: vec!["thin".into(), "black".into()], indicators: true };
        assert!(check_glyph(&font, &sources, &narrow).ok);
    }

    #[test]
    fn alternate_layers_need_only_match_each_other_and_intermediates_every_master() {
        let two = || vec![rect(100.0), Shape::Path(Path::rect(200.0, 0.0, 250.0, 700.0))];
        let g = glyph(
            "dollar",
            vec![
                layer("thin", "thin", vec![rect(100.0)]),
                layer("black", "black", vec![rect(300.0)]),
                layer("thin", "alt-thin", two()),
                layer("black", "alt-black", two()),
                layer("thin", "brace", vec![rect(100.0), rect(5.0)]),
            ],
        );
        let font = two_masters(vec![g]);
        let alternates = |second: &str| {
            vec![AlternateSet {
                ranges: Default::default(),
                coverage: 0.0,
                sources: vec![source("alt-thin", "thin", 100.0, true), source(second, "black", 900.0, true)],
            }]
        };
        let mut sources = GlyphSources {
            glyph: "dollar".into(),
            main: vec![source("thin", "thin", 100.0, true), source("black", "black", 900.0, true)],
            alternates: alternates("alt-black"),
            ..GlyphSources::default()
        };
        assert!(check_glyph(&font, &sources, &both()).ok, "alternates differ from the masters, which is allowed");

        sources.alternates = alternates("black");
        let c = check_glyph(&font, &sources, &both());
        assert_eq!(c.first_mismatch.iter().map(|m| (m.layer_a.as_str(), m.layer_b.as_str())).collect::<Vec<_>>(), [("alt-thin", "black")]);

        sources.alternates = alternates("alt-black");
        sources.main.push(source("brace", "thin", 400.0, false));
        let c = check_glyph(&font, &sources, &both());
        assert_eq!(c.first_mismatch.iter().map(|m| m.layer_b.as_str()).collect::<Vec<_>>(), ["brace"]);
        assert!(check_glyph(&font, &sources, &MasterPairs::default()).ok, "no master in scope: nothing to check");
    }

    #[test]
    fn segments_turning_by_more_than_twenty_degrees_warn() {
        let stroke = |degrees: f64| {
            let (s, c) = degrees.to_radians().sin_cos();
            Shape::Path(Path::new(false, vec![line(0.0, 0.0), line(100.0 * c, 100.0 * s)]))
        };
        let warnings = |degrees: f64| {
            let g = glyph("l", vec![layer("thin", "thin", vec![stroke(0.0)]), layer("black", "black", vec![stroke(degrees)])]);
            let font = two_masters(vec![g]);
            let sources = GlyphSources {
                glyph: "l".into(),
                main: vec![source("thin", "thin", 100.0, true), source("black", "black", 900.0, true)],
                ..GlyphSources::default()
            };
            check_glyph(&font, &sources, &both())
        };
        let c = warnings(21.0);
        assert!(c.ok, "a warning does not make the glyph incompatible");
        assert_eq!(c.warnings.len(), 1);
        let w = c.warnings.first().unwrap();
        assert_eq!((w.shape, w.node), (0, 1));
        assert!((w.degrees - 21.0).abs() < 1e-6, "{}", w.degrees);
        assert!(warnings(19.0).warnings.is_empty());
        assert_eq!(warnings(-21.0).warnings.len(), 1, "either direction");
    }

    /// An `i` of a stem and a dot, the dot `size` square.
    fn i_layer(master: &str, size: f64, dot_first: bool) -> Layer {
        let stem = Shape::Path(Path::rect(40.0, 0.0, 40.0 + size, 500.0));
        let dot = Shape::Path(Path::rect(40.0, 600.0, 40.0 + size, 600.0 + size));
        let shapes = if dot_first { vec![dot, stem] } else { vec![stem, dot] };
        layer(master, master, shapes)
    }

    fn crossings_of(layers: Vec<Layer>, ids: &[&str]) -> Vec<Crossing> {
        let font = two_masters(vec![glyph("i", layers)]);
        let main = ids.iter().map(|id| source(id, "thin", 100.0, false)).collect::<Vec<_>>();
        let mut sources = GlyphSources { glyph: "i".into(), main, ..GlyphSources::default() };
        if let Some(first) = sources.main.first_mut() {
            first.is_master = true;
        }
        crossings(&font, &sources, &both()).unwrap()
    }

    #[test]
    fn a_swapped_dot_and_stem_are_reported_once_with_the_order_that_fixes_them() {
        let found = crossings_of(vec![i_layer("thin", 30.0, false), i_layer("black", 90.0, true)], &["thin", "black"]);
        assert_eq!(found.len(), 1, "{found:?}");
        let c = found.first().unwrap();
        assert_eq!((c.layer_a.as_str(), c.layer_b.as_str(), c.shape_a, c.shape_b), ("thin", "black", 0, 1));
        assert_eq!(c.order, [1, 0]);
        assert!(c.score < 0.95, "{}", c.score);
        assert!(crossings_of(vec![i_layer("thin", 30.0, false), i_layer("black", 90.0, false)], &["thin", "black"]).is_empty());
    }

    #[test]
    fn the_swapped_layer_between_two_others_is_the_only_one_reported() {
        let mut middle = i_layer("black", 60.0, true);
        middle.id = "middle".into();
        middle.shapes.insert(0, Shape::Image(Box::default()));
        let found = crossings_of(vec![i_layer("thin", 30.0, false), middle, i_layer("black", 90.0, false)], &["thin", "middle", "black"]);
        assert_eq!(found.len(), 1, "{found:?}");
        // The image keeps its place; the shape indices leave it out.
        let c = found.first().unwrap();
        assert_eq!((c.layer_b.as_str(), c.shape_b, c.order.as_slice()), ("middle", 1, [0, 2, 1].as_slice()));
    }

    #[test]
    fn a_swapped_outline_and_counter_are_reported_and_a_layer_that_is_only_reversed_is_not() {
        let ring = |master: &str, counter: f64, swapped: bool, reversed: bool| {
            let square = |from: f64, to: f64, turned: bool| {
                let mut at = [(from, from), (to, from), (to, to), (from, to)];
                if turned != reversed {
                    at.reverse();
                }
                Shape::Path(Path::new(true, at.iter().map(|&(x, y)| line(x, y)).collect()))
            };
            let mut shapes = vec![square(0.0, 500.0, false), square(250.0 - counter / 2.0, 250.0 + counter / 2.0, true)];
            if swapped {
                shapes.reverse();
            }
            layer(master, master, shapes)
        };
        let of = |black: Layer| crossings_of(vec![ring("thin", 420.0, false, false), black], &["thin", "black"]);
        let found = of(ring("black", 200.0, true, false));
        assert_eq!(found.iter().map(|c| c.order.clone()).collect::<Vec<_>>(), [[1, 0]]);
        assert!(of(ring("black", 200.0, false, true)).is_empty());
        assert!(of(ring("black", 200.0, false, false)).is_empty());
    }

    #[test]
    fn two_equal_dots_are_not_reported() {
        let dots = |master: &str| {
            let dot = |x: f64| Shape::Path(Path::rect(x, 600.0, x + 60.0, 660.0));
            layer(master, master, vec![dot(0.0), dot(200.0)])
        };
        assert!(crossings_of(vec![dots("thin"), dots("black")], &["thin", "black"]).is_empty());
    }

    #[test]
    fn an_order_that_would_break_compatibility_is_not_suggested() {
        // The swapped dot has a node more than the stem, so the stored order is the only compatible one.
        let with_extra = |mut l: Layer, shape: usize| {
            if let Some(Shape::Path(p)) = l.shapes.get_mut(shape) {
                p.nodes.push(line(40.0, 620.0));
            }
            l
        };
        let thin = with_extra(i_layer("thin", 30.0, false), 1);
        let black = with_extra(i_layer("black", 90.0, true), 1);
        assert!(crossings_of(vec![thin, black], &["thin", "black"]).is_empty());
    }

    /// An `l` whose layers are rectangles, with the corner or cap named for each master on its
    /// node 0, two corner glyphs and two cap glyphs of different shapes but the same structure,
    /// and a corner with a node more. The check must agree with the export's: the stored check of
    /// the font [`insert_all`] writes.
    fn cornered(thin: Option<&str>, black: Option<&str>) -> Compat {
        let corner = |name: &str, points: &[(f64, f64)]| {
            let path = || Shape::Path(Path::new(false, points.iter().map(|&(x, y)| line(x, y)).collect()));
            glyph(name, vec![layer("thin", "thin", vec![path()]), layer("black", "black", vec![path()])])
        };
        let host = |master: &str, width: f64, name: Option<&str>| {
            let mut l = layer(master, master, vec![rect(width)]);
            // Node 0 of the closed path is the last in file order.
            l.info
                .hints
                .extend(name.map(|n| if n.starts_with("_cap.") { CapHint::new(n, 0, 3).to_hint() } else { CornerHint::new(n, 0, 3).to_hint() }));
            l
        };
        let font = two_masters(vec![
            glyph("l", vec![host("thin", 100.0, thin), host("black", 300.0, black)]),
            corner("_corner.one", &[(0.0, 50.0), (-50.0, 50.0), (-50.0, 0.0), (25.0, 0.0)]),
            corner("_corner.two", &[(0.0, 30.0), (-30.0, 30.0), (-30.0, 0.0), (15.0, 0.0)]),
            corner("_corner.more", &[(0.0, 50.0), (-50.0, 50.0), (-60.0, 25.0), (-50.0, 0.0), (25.0, 0.0)]),
            corner("_cap.a", &[(0.0, 20.0), (0.0, -30.0), (80.0, -30.0), (80.0, 20.0)]),
            corner("_cap.b", &[(0.0, 30.0), (0.0, -20.0), (90.0, -20.0), (90.0, 30.0)]),
        ]);
        let sources = GlyphSources {
            glyph: "l".into(),
            main: vec![source("thin", "thin", 100.0, true), source("black", "black", 900.0, true)],
            ..GlyphSources::default()
        };
        assert!(check_stored(&font, &sources, &both()).ok, "the stored shapes are compatible");
        let result = check_glyph(&font, &sources, &both());
        let (exported, _) = insert_all(&font);
        assert_eq!(check_stored(&exported, &sources, &both()).ok, result.ok, "{thin:?} {black:?}");
        result
    }

    #[test]
    fn a_corner_that_leaves_the_fitted_outlines_different_is_named_with_its_node() {
        for (thin, black, name) in [
            (Some("_corner.one"), None, "_corner.one"),
            (None, Some("_corner.one"), "_corner.one"),
            (Some("_corner.one"), Some("_corner.more"), "_corner.one"),
        ] {
            let c = cornered(thin, black);
            assert!(!c.ok, "{thin:?} {black:?}");
            let m = c.first_mismatch.first().unwrap();
            let MismatchKind::Attachment { kind, glyph, shape, node, .. } = &m.kind else { panic!("{m}") };
            assert_eq!((*kind, glyph.as_str(), *shape, *node), ("corner", name, 0, 0));
        }
        assert!(cornered(Some("_corner.one"), Some("_corner.one")).ok);
        assert!(cornered(Some("_corner.one"), Some("_corner.two")).ok, "different glyphs of equal structure");
        assert!(cornered(Some("_cap.a"), Some("_cap.b")).ok, "different caps of equal structure");
        assert!(!cornered(Some("_cap.a"), None).ok);
        assert!(cornered(None, None).ok);
        assert!(cornered(Some("_corner.gone"), None).ok, "a missing glyph is left out, as in the export");
        assert!(cornered(Some("_corner.gone"), Some("_corner.one")).ok, "and the other master's corner in its place with it");
        assert!(cornered(Some("_cap.a"), Some("_cap.gone")).ok);
    }

    #[test]
    fn scope_with_three_masters_and_one_instance() {
        let masters = vec![master("thin", "Thin", &[100.0]), master("regular", "Regular", &[400.0]), master("black", "Black", &[900.0])];
        let between = Instance { name: "Light".into(), location: PerAxis::as_read(vec![250.0]), ..Instance::default() };
        let on_black = Instance { name: "Black".into(), location: PerAxis::as_read(vec![900.0]), ..Instance::default() };
        let mut font = font_with(&[("Weight", "wght")], masters, vec![between, on_black], Vec::new());
        let ds = Designspace::new(&font).unwrap();
        assert_eq!(scope(&font, &ds), MasterPairs { masters: vec!["thin".into(), "regular".into()], indicators: true });

        font.source.format = SourceFormat::Designspace;
        assert_eq!(scope(&font, &ds).masters, ["thin", "regular", "black"], "the variable font of a designspace needs every source");
        font.source.format = SourceFormat::default();

        Arc::make_mut(&mut font.info).params.set(ENFORCE_COMPATIBILITY_CHECK, Value::Bool(true));
        assert_eq!(scope(&font, &ds).masters, ["thin", "regular", "black"]);
        Arc::make_mut(&mut font.info).params.set(ENFORCE_COMPATIBILITY_CHECK, Value::Bool(false));
        assert_eq!(scope(&font, &ds), MasterPairs { masters: vec!["thin".into(), "regular".into()], indicators: false });

        Arc::make_mut(&mut font.info).params.remove(ENFORCE_COMPATIBILITY_CHECK);
        Arc::make_mut(&mut font.instances).push(Instance { name: "VF".into(), kind: Some("variable".into()), ..Instance::default() });
        assert_eq!(scope(&font, &ds).masters, ["thin", "regular", "black"], "a variable font needs every master");
        let setting = Arc::make_mut(&mut font.instances).last_mut().unwrap();
        setting.params.set(crate::params::DISABLE_MASTERS, Value::String(glyphcraft_model::plist::Str::new("black")));
        assert_eq!(scope(&font, &ds).masters, ["thin", "regular"], "a master disabled by its id is not needed");
    }

    /// Two settings without parameters, one for each value of a discrete axis, need the masters of both.
    #[test]
    fn settings_at_other_values_of_a_discrete_axis_have_masters_of_their_own() {
        let at = |id: &str, weight: f64, italic: f64| master(id, id, &[weight, italic]);
        let masters = vec![at("thin", 100.0, 0.0), at("bold", 700.0, 0.0), at("thin italic", 100.0, 1.0), at("bold italic", 700.0, 1.0)];
        let setting = |italic: f64| Instance {
            name: format!("VF {italic}"),
            kind: Some("variable".into()),
            location: PerAxis::as_read(vec![100.0, italic]),
            ..Instance::default()
        };
        let all = ["thin", "bold", "thin italic", "bold italic"];
        for (settings, needed) in [(vec![0.0, 1.0], &all[..]), (vec![1.0, 0.0], &all[..]), (vec![0.0], &all[..2]), (vec![1.0], &all[2..])] {
            let instances = settings.iter().map(|italic| setting(*italic)).collect();
            let mut font = font_with(&[("Weight", "wght"), ("Italic", "ital")], masters.clone(), instances, Vec::new());
            font.axes.edit()[1].values = vec![0.0, 1.0];
            let ds = Designspace::new(&font).unwrap();
            assert_eq!(scope(&font, &ds).masters, needed, "{settings:?}");
        }
    }

    #[test]
    fn many_settings_and_instances_finish_quickly() {
        // Thousands of settings over thousands of instances: building every setting's
        // designspace, each mapping its axis from every instance pair by pair, would not finish.
        let masters = vec![master("thin", "Thin", &[100.0]), master("regular", "Regular", &[400.0]), master("black", "Black", &[900.0])];
        let mut instances: Vec<Instance> =
            (0..2_000).map(|k| Instance { name: format!("Light {k}"), location: PerAxis::as_read(vec![250.0]), ..Instance::default() }).collect();
        for k in 0..2_000 {
            let mut setting = Instance { name: format!("VF {k}"), kind: Some("variable".into()), ..Instance::default() };
            if k % 2 == 0 {
                setting.params.set(crate::params::DISABLE_MASTERS, Value::String(glyphcraft_model::plist::Str::new("Black")));
            }
            instances.push(setting);
        }
        let font = font_with(&[("Weight", "wght")], masters, instances, Vec::new());
        let ds = Designspace::new(&font).unwrap();
        assert_eq!(scope(&font, &ds).masters, ["thin", "regular", "black"]);
    }

    /// Thousands of settings that differ in what the designspace document takes of the axes: reading the document, or mapping
    /// an axis from every instance, once for each would not finish.
    #[test]
    fn many_settings_of_a_document_finish_quickly() {
        let at = |id: &str, weight: f64, italic: f64| master(id, id, &[weight, italic]);
        let masters = vec![
            at("thin", 100.0, 0.0),
            at("bold", 700.0, 0.0),
            at("thin italic", 100.0, 1.0),
            at("bold italic", 700.0, 1.0),
            at("thin steep", 100.0, 2.0),
            at("bold steep", 700.0, 2.0),
        ];
        let mut elements = String::new();
        // The upright instances alone need no italic master, and nothing needs the steep ones.
        let mut instances: Vec<Instance> = (0..2_000)
            .map(|k| Instance { name: format!("Light {k}"), location: PerAxis::as_read(vec![250.0, 0.0]), ..Instance::default() })
            .collect();
        for k in 0..2_000 {
            instances.push(Instance { name: format!("VF {k}"), kind: Some("variable".into()), ..Instance::default() });
            elements += &format!(
                r#"<variable-font name="VF {k}"><axis-subsets><axis-subset name="Weight"/><axis-subset name="Italic" uservalue="{}"/></axis-subsets></variable-font>"#,
                k % 2
            );
        }
        let mut font = font_with(&[("Weight", "wght"), ("Italic", "ital")], masters, instances, Vec::new());
        font.axes.edit()[1].values = vec![0.0, 1.0, 2.0];
        let document = format!(r#"<designspace format="5.0"><variable-fonts>{elements}</variable-fonts></designspace>"#);
        Arc::make_mut(&mut font.extra).push(Family::Designspace, "document", Value::String(document.as_str().into()));
        let ds = Designspace::new(&font).unwrap();
        assert_eq!(scope(&font, &ds).masters, ["thin", "bold", "thin italic", "bold italic"]);
    }
}
