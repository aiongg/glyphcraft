//! What the Info box and the Smart Component controls show for components and attachments, as plain data: the
//! component part (`infoBox.component`), the corner, cap, segment component and brush parts
//! (`infoBox.cornerComponent`, `infoBox.capComponent`, `infoBox.segmentComponent`, `infoBox.brush`), the smart
//! property rows, the smart handles (`smart.handlesFromPropertyAnchors`) and the Width and Height sizes the bounding
//! box knobs set (`smart.widthHeightFollowBoundingBox`).
//!
//! Every function takes its targets explicitly (shape indices, hint indices, nodes as `(shape, node)` in model order)
//! and reads no selection or view state. The engine's `component.describe`, `corner.describe` and `smart.describe`
//! queries return these values; the window builds its boxes from them.
//!
//! Each box describes every targeted object of its kind: a field holds the value they share, or `None` where they
//! differ. The smallest and the largest of numbers that differ stand in `ranges`, by the names of their fields.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use glyphcraft_geom::{Point, Several};
use glyphcraft_model::attach::{Attachment, CapHint, SegmentHint, attachment};
use glyphcraft_model::corner::{CornerAlignment, CornerHint, CornerTarget, corner_hint, is_corner};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::smart::{component_anchors, component_shapes, pole_layers};
use glyphcraft_model::{Component, Font, Glyph, Hint, Layer, LayerSide, MAX_PART_PROPERTIES, PartProperty, Path, Shape, SmartValue, Transform};
use serde::Serialize;

use crate::align::{AlignMode, aligned_components_with, placed_anchor_name, plain_side};
use crate::propagate::{base_layer, effective_anchors_with};

/// Most components before the described one whose anchors the anchor menu reads.
const MAX_ANCHOR_SOURCES: usize = 64;
/// Most components whose shared anchors the anchor menu works out; with more it is not shown.
const MAX_ANCHOR_COMPONENTS: usize = 64;
/// Below this a matrix entry counts as zero.
const TINY: f64 = 1e-12;
/// Most components the Smart Component controls describe at once.
pub const MAX_SMART_COMPONENTS: usize = 1024;
/// Most smart components whose handles are resolved; each takes three interpolations per property.
pub const MAX_HANDLE_COMPONENTS: usize = 64;
/// Most properties of one smart component that handles and sizes are resolved for.
const MAX_SMART_PARTS: usize = 32;
/// Two handle positions closer than this, in font units, are the same one: the anchor does not move with the property.
const SAME_POSITION: f64 = 1e-6;

/// The alignment modes of corner and cap components, as `cornerComponent.setAlignment` and
/// `capComponent.setAlignment` name them, in button order.
pub const MODES: [&str; 4] = ["left", "both", "right", "none"];

/// The smallest and the largest of the numbers that differ, by the names of their fields.
pub type Ranges = BTreeMap<&'static str, Several>;

/// A component's transform as the Info box shows it: position, scale in percent, slant and rotation in degrees.
#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ComponentValues {
    pub x: f64,
    pub y: f64,
    pub scale_x: f64,
    pub scale_y: f64,
    pub slant: f64,
    pub rotation: f64,
}

/// The component part of the Info box.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ComponentBox {
    pub glyph: String,
    pub layer: String,
    /// The described components' shape indices on the layer, ascending.
    pub components: Vec<usize>,
    pub base: Option<String>,
    pub x: Option<f64>,
    pub y: Option<f64>,
    /// Scales in percent, slant and rotation in degrees: also `None` for a matrix the box cannot split into its fields.
    pub scale_x: Option<f64>,
    pub scale_y: Option<f64>,
    pub slant: Option<f64>,
    pub rotation: Option<f64>,
    /// X and Y can be edited on at least one of them: not while a component is aligned automatically (only Y while it
    /// is aligned horizontally), and neither while it is locked.
    pub x_free: bool,
    pub y_free: bool,
    /// Scale, slant and rotation can be edited on at least one of them.
    pub editable: bool,
    /// The components whose base glyph is a smart glyph: the Smart badge shows.
    pub smart: Vec<usize>,
    /// The anchors every one of them can attach to; the menu shows when there are two or more.
    pub anchors: Vec<String>,
    /// The anchor they attach to as the menu shows it: the stored choice, else the first plain name offered.
    pub anchor: Option<String>,
    pub ranges: Ranges,
}

/// Whether component `c` of `layer` is nested: the layer of its base glyph that it reads holds components and no paths,
/// so `component.flatten` replaces it.
pub fn is_nested(font: &Font, layer: &Layer, c: &Component) -> bool {
    font.glyph(&c.glyph)
        .and_then(|g| base_layer(font, g, layer, c))
        .is_some_and(|l| l.shapes.iter().any(|s| matches!(s, Shape::Component(_))) && !l.shapes.iter().any(|s| matches!(s, Shape::Path(_))))
}

/// The corner component part of the Info box.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CornerBox {
    pub glyph: String,
    pub layer: String,
    /// The corners' indices in the layer's hint list.
    pub corners: Vec<usize>,
    /// The corner glyph.
    pub name: Option<String>,
    /// Horizontal and vertical scale in percent.
    pub scale: [Option<f64>; 2],
    /// The mode of [`MODES`] the corners have; `None` also for the stored value that fits a corner unturned.
    pub mode: Option<String>,
    /// Every corner's glyph exists.
    pub exists: bool,
    pub ranges: Ranges,
}

/// The cap component part of the Info box.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CapBox {
    pub glyph: String,
    pub layer: String,
    /// The caps' indices in the layer's hint list.
    pub caps: Vec<usize>,
    /// The cap glyph.
    pub name: Option<String>,
    /// Horizontal and vertical scale in percent; with Fit on every cap the horizontal one is computed and greyed out.
    pub scale: [Option<f64>; 2],
    pub mode: Option<String>,
    /// Sized to the stroke's width.
    pub fit: Option<bool>,
    pub exists: bool,
    pub ranges: Ranges,
}

/// The segment component or brush part of the Info box: the glyph's name and the arrow button that edits it.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SegmentBox {
    pub glyph: String,
    pub layer: String,
    /// The attachments' indices in the layer's hint list.
    pub hints: Vec<usize>,
    /// The segment or brush glyph.
    pub name: Option<String>,
    pub exists: bool,
    /// Brushes rather than segment components.
    pub brush: bool,
}

/// One property of the described smart components, as the Smart Component controls show it.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SmartRow {
    pub name: String,
    pub min: f64,
    pub max: f64,
    /// The range is 0 to 1: a checkbox instead of a slider.
    pub toggle: bool,
    /// The components' common value; `None` when they differ.
    pub value: Option<f64>,
    /// How far apart they are when they differ.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<Several>,
    /// The components whose glyph has the property.
    pub components: Vec<usize>,
    /// Why one of them cannot be drawn along its axes, so that the slider changes nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fault: Option<String>,
}

/// The Smart Component controls: the components they act on and one row per property.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SmartModel {
    pub glyph: String,
    pub layer: String,
    /// The components are on the layer's background.
    pub background: bool,
    /// Shape indices on the layer, ascending.
    pub components: Vec<usize>,
    pub rows: Vec<SmartRow>,
}

/// A smart handle (`smart.handlesFromPropertyAnchors`): the anchor named after a property of a smart component, where
/// it lies now and at the property's two ends, in the layer's coordinates.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SmartHandle {
    /// The component's index among the layer's shapes.
    pub shape: usize,
    pub property: String,
    pub at: Point,
    pub at_min: Point,
    pub at_max: Point,
    pub min: f64,
    pub max: f64,
}

/// A smart component whose bounding box knobs set its Width and Height properties instead of scaling it, and do
/// nothing on an axis without such a property.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SmartSize {
    /// The component's index among the layer's shapes.
    pub shape: usize,
    pub width: Option<SmartAxis>,
    pub height: Option<SmartAxis>,
}

/// One size property of a smart component: its range and the component's extent at each end.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SmartAxis {
    pub property: String,
    pub min: f64,
    pub max: f64,
    pub size_at_min: f64,
    pub size_at_max: f64,
}

impl SmartAxis {
    /// The value at which the component's extent is `size`, read off the line through the two
    /// ends, not clamped to the range.
    pub fn value_for(&self, size: f64) -> Option<f64> {
        let span = self.size_at_max - self.size_at_min;
        if span.is_nan() || span.abs() <= 1e-9 {
            return None;
        }
        let v = self.min + (size - self.size_at_min) / span * (self.max - self.min);
        v.is_finite().then_some(v)
    }
}

impl SmartHandle {
    /// The value whose handle position is nearest `p`: `p` projected on the line from the
    /// minimum's position to the maximum's, not clamped to the range. `None` when the two
    /// positions coincide or the result is not finite.
    pub fn value_at(&self, p: Point) -> Option<f64> {
        let (d, q) = (self.at_max - self.at_min, p - self.at_min);
        let len = d.hypot2();
        if len.is_nan() || len <= 1e-12 {
            return None;
        }
        let v = self.min + (q.dot(d) / len) * (self.max - self.min);
        v.is_finite().then_some(v)
    }
}

/// Whether a smart property is an on/off switch: its range is 0 to 1.
pub fn is_toggle(p: &PartProperty) -> bool {
    p.bottom_value == 0.0 && p.top_value == 1.0
}

/// The Info box fields of a transform; `None` for a matrix that is not a rotation and scale (a slanted matrix), or
/// that is singular.
pub fn values(t: &Transform) -> Option<ComponentValues> {
    match *t {
        Transform::Decomposed { pos, scale, angle, slant } => {
            Some(ComponentValues { x: pos.0, y: pos.1, scale_x: scale.0 * 100.0, scale_y: scale.1 * 100.0, slant: slant.0, rotation: angle })
        }
        Transform::Matrix([a, b, c, d, dx, dy]) => {
            if ![a, b, c, d, dx, dy].iter().all(|v| v.is_finite()) {
                return None;
            }
            // Orthogonal columns: a rotation times a scale, with no slant.
            if (a * c + b * d).abs() > TINY * (1.0 + a.abs() + b.abs() + c.abs() + d.abs()) {
                return None;
            }
            let sx = a.hypot(b);
            if sx < TINY {
                return None;
            }
            let mut angle = b.atan2(a).to_degrees();
            let mut sy = (a * d - b * c) / sx;
            let mut sx = sx;
            // A mirror reads as a negative horizontal scale rather than a turn by 180°.
            if (angle.abs() - 180.0).abs() < 1e-9 && sy < 0.0 {
                (angle, sx, sy) = (0.0, -sx, -sy);
            }
            if sy.abs() < TINY {
                return None;
            }
            Some(ComponentValues { x: dx, y: dy, scale_x: sx * 100.0, scale_y: sy * 100.0, slant: 0.0, rotation: angle })
        }
    }
}

/// The names of the anchors the component `c` of `layer` has, its own and propagated ones, as its flips name them;
/// none when they cannot be read.
fn placed_names(font: &Font, data: Option<&GlyphData>, layer: &Layer, c: &Component) -> Vec<String> {
    let from = font.glyph(&c.glyph).and_then(|g| base_layer(font, g, layer, c));
    let anchors = from.and_then(|l| effective_anchors_with(font, data, &c.glyph, &l.id).ok()).unwrap_or_default();
    let mut names: Vec<String> = anchors.iter().map(|a| placed_anchor_name(c, &a.name)).collect();
    if c.affine().as_coeffs()[3] < 0.0 {
        let plain: Vec<String> = names.iter().filter_map(|name| plain_side(name).map(str::to_string)).collect();
        names.extend(plain);
    }
    names
}

/// The anchors the component at `index` of `layer` can attach to: the anchors of the components before it named `X`
/// or `X_suffix`, where `_X` is one of its own attaching anchors, in the order the components offer them. Names are
/// read with each component's flips applied, as alignment reads them: a mark with `_bottom` flipped vertically
/// attaches to `top`.
pub fn anchor_choices(font: &Font, data: Option<&GlyphData>, layer: &Layer, index: usize) -> Vec<String> {
    let Some(Shape::Component(c)) = layer.shapes.get(index) else { return Vec::new() };
    let own = placed_names(font, data, layer, c);
    let plain: Vec<&str> = own.iter().filter_map(|n| n.strip_prefix('_')).filter(|n| !n.is_empty()).collect();
    if plain.is_empty() {
        return Vec::new();
    }
    let fits = |name: &str| plain.iter().any(|p| name == *p || name.strip_prefix(p).is_some_and(|rest| rest.len() > 1 && rest.starts_with('_')));
    let mut offered: Vec<String> = Vec::new();
    let before = layer.shapes.iter().take(index).filter_map(|s| if let Shape::Component(p) = s { Some(p) } else { None });
    for prev in before.take(MAX_ANCHOR_SOURCES) {
        for name in placed_names(font, data, layer, prev) {
            if !name.starts_with('_') && fits(&name) && !offered.contains(&name) {
                offered.push(name);
            }
        }
    }
    offered
}

/// The value every item has; `None` where they differ, and for no item.
fn shared<T: PartialEq>(mut values: impl Iterator<Item = T>) -> Option<T> {
    let first = values.next()?;
    values.all(|v| v == first).then_some(first)
}

/// The ranges of the fields whose numbers differ.
fn ranges<const N: usize>(fields: [(&'static str, Option<Several>); N]) -> Ranges {
    fields.into_iter().filter_map(|(name, range)| Some((name, range?))).collect()
}

/// The components among the shapes `shapes` of `layer`'s foreground, in the order given.
pub fn components_among(layer: &Layer, shapes: impl IntoIterator<Item = usize>) -> Vec<usize> {
    shapes.into_iter().filter(|&i| matches!(layer.shapes.get(i), Some(Shape::Component(_)))).collect()
}

/// The anchors every component of `picked` can attach to, and the one they share now.
fn shared_anchors(font: &Font, data: Option<&GlyphData>, layer: &Layer, picked: &[(usize, &Component)]) -> (Vec<String>, Option<String>) {
    if picked.len() > MAX_ANCHOR_COMPONENTS {
        return (Vec::new(), None);
    }
    let mut common: Option<Vec<String>> = None;
    let mut chosen: Vec<Option<String>> = Vec::new();
    for &(i, c) in picked {
        let offered = anchor_choices(font, data, layer, i);
        chosen.push(c.info.anchor.clone().or_else(|| {
            let own = placed_names(font, data, layer, c);
            offered.iter().find(|a| own.iter().any(|n| n.strip_prefix('_') == Some(a.as_str()))).cloned()
        }));
        common = Some(match common {
            None => offered,
            Some(list) => list.into_iter().filter(|a| offered.contains(a)).collect(),
        });
        if common.as_ref().is_some_and(Vec::is_empty) {
            return (Vec::new(), shared(chosen.into_iter()).flatten().filter(|_| picked.len() == 1));
        }
    }
    (common.unwrap_or_default(), shared(chosen.into_iter()).flatten())
}

/// The component part for the components among `shapes` (ascending shape indices) of `layer`'s foreground; `None`
/// when none of them is a component.
pub fn component_box(font: &Font, data: Option<&GlyphData>, glyph: &str, layer: &Layer, shapes: &[usize]) -> Option<ComponentBox> {
    let components = components_among(layer, shapes.iter().copied());
    let picked: Vec<(usize, &Component)> = components
        .iter()
        .filter_map(|&i| match layer.shapes.get(i) {
            Some(Shape::Component(c)) => Some((i, c)),
            _ => None,
        })
        .collect();
    if picked.is_empty() {
        return None;
    }
    let aligned: HashMap<usize, AlignMode> = aligned_components_with(font, data, glyph, layer).into_iter().collect();
    let free = |i: usize, c: &Component| match (c.info.locked, aligned.get(&i)) {
        (true, _) | (false, Some(AlignMode::Full)) => (false, false),
        (false, Some(AlignMode::Horizontal)) => (false, true),
        (false, None) => (true, true),
    };
    let fields: Vec<Option<ComponentValues>> = picked.iter().map(|(_, c)| values(&c.transform)).collect();
    let field = |of: fn(&ComponentValues) -> f64| shared(fields.iter().map(|v| v.as_ref().map(of))).flatten();
    let apart = |of: fn(&ComponentValues) -> f64| Several::differing(fields.iter().map(|v| v.as_ref().map(of)));
    let places = |at: usize| picked.iter().filter_map(move |(_, c)| c.transform.affine().as_coeffs().get(at).copied());
    let place = |at: usize| shared(places(at));
    let ranges = ranges([
        ("x", Several::differing(places(4).map(Some))),
        ("y", Several::differing(places(5).map(Some))),
        ("scaleX", apart(|v| v.scale_x)),
        ("scaleY", apart(|v| v.scale_y)),
        ("slant", apart(|v| v.slant)),
        ("rotation", apart(|v| v.rotation)),
    ]);
    let (anchors, anchor) = shared_anchors(font, data, layer, &picked);
    Some(ComponentBox {
        glyph: glyph.to_string(),
        layer: layer.id.clone(),
        base: shared(picked.iter().map(|(_, c)| c.glyph.clone())),
        x: place(4),
        y: place(5),
        scale_x: field(|v| v.scale_x),
        scale_y: field(|v| v.scale_y),
        slant: field(|v| v.slant),
        rotation: field(|v| v.rotation),
        x_free: picked.iter().any(|&(i, c)| free(i, c).0),
        y_free: picked.iter().any(|&(i, c)| free(i, c).1),
        editable: picked.iter().zip(&fields).any(|((_, c), v)| !c.info.locked && v.is_some()),
        smart: picked.iter().filter(|(_, c)| font.glyph(&c.glyph).is_some_and(|g| !g.info.parts.is_empty())).map(|&(i, _)| i).collect(),
        anchors,
        anchor,
        ranges,
        components,
    })
}

/// The node of a path that the node index of a corner, cap, segment or brush hint names: the hint counts a closed path's nodes
/// with the start node last.
pub(crate) fn model_node(path: &Path, node: usize) -> usize {
    let len = path.nodes.len();
    if path.closed && len > 0 { (node + 1) % len } else { node }
}

/// The corner components (hint indices) of `layer` that sit on the nodes `points` (model order).
pub fn corners_on_nodes(layer: &Layer, points: &[(usize, usize)]) -> Vec<usize> {
    layer
        .info
        .hints
        .iter()
        .enumerate()
        .filter(|(_, h)| is_corner(h))
        .filter_map(|(i, h)| {
            let corner = corner_hint(h).ok().flatten()?;
            let CornerTarget::Node { shape, node } = corner.target else { return None };
            let Some(Shape::Path(path)) = layer.shapes.get(shape) else { return None };
            points.contains(&(shape, model_node(path, node))).then_some(i)
        })
        .collect()
}

/// The cap components (hint index and hint) of `layer` with one of their two nodes among `points` (model order).
pub fn caps_on_nodes(layer: &Layer, points: &[(usize, usize)]) -> Vec<(usize, CapHint)> {
    layer
        .info
        .hints
        .iter()
        .enumerate()
        .filter_map(|(i, h)| match attachment(h) {
            Ok(Some(Attachment::Cap(cap))) => Some((i, cap)),
            _ => None,
        })
        .filter(|(_, cap)| {
            let Some(Shape::Path(path)) = layer.shapes.get(cap.shape) else { return false };
            let first = model_node(path, cap.node);
            let len = path.nodes.len().max(1);
            points.contains(&(cap.shape, first)) || points.contains(&(cap.shape, (first + 1) % len))
        })
        .collect()
}

/// The segment components (`brush` false) or brushes of `layer`, by hint index, whose host segment ends at one of
/// `points` (model order).
pub fn segments_on_nodes(layer: &Layer, points: &[(usize, usize)], brush: bool) -> Vec<(usize, SegmentHint)> {
    layer
        .info
        .hints
        .iter()
        .enumerate()
        .filter_map(|(i, h)| segment_of(h, brush).map(|s| (i, s)))
        .filter(|(_, s)| {
            let Some(Shape::Path(path)) = layer.shapes.get(s.shape) else { return false };
            points.contains(&(s.shape, model_node(path, s.node)))
        })
        .collect()
}

fn mode_of(a: CornerAlignment) -> Option<String> {
    let mode = match a {
        CornerAlignment::Left => "left",
        CornerAlignment::Right => "right",
        CornerAlignment::Both => "both",
        CornerAlignment::Unaligned => "none",
        CornerAlignment::Unused => return None,
    };
    Some(mode.to_string())
}

fn cap_of(h: &Hint) -> Option<CapHint> {
    match attachment(h) {
        Ok(Some(Attachment::Cap(cap))) => Some(cap),
        _ => None,
    }
}

fn segment_of(h: &Hint, brush: bool) -> Option<SegmentHint> {
    match (attachment(h), brush) {
        (Ok(Some(Attachment::Segment(s))), false) | (Ok(Some(Attachment::Brush(s))), true) => Some(s),
        _ => None,
    }
}

/// The hints among `hints` of `layer` that `read` accepts, with what it read, in the order given.
fn hints_of<T>(layer: &Layer, hints: &[usize], read: impl Fn(&Hint) -> Option<T>) -> Vec<(usize, T)> {
    hints.iter().copied().filter_map(|i| layer.info.hints.get(i).and_then(&read).map(|v| (i, v))).collect()
}

/// The corner part for the corners among `hints` of `layer`, else for the corners on the nodes `points`.
pub fn corner_box(font: &Font, glyph: &str, layer: &Layer, hints: &[usize], points: &[(usize, usize)]) -> Option<CornerBox> {
    let read = |h: &Hint| corner_hint(h).ok().flatten();
    let mut picked: Vec<(usize, CornerHint)> = hints_of(layer, hints, read);
    if picked.is_empty() {
        let on = corners_on_nodes(layer, points);
        picked = on.into_iter().filter_map(|i| layer.info.hints.get(i).and_then(read).map(|c| (i, c))).collect();
    }
    if picked.is_empty() {
        return None;
    }
    Some(CornerBox {
        glyph: glyph.to_string(),
        layer: layer.id.clone(),
        exists: picked.iter().all(|(_, c)| font.glyph(&c.name).is_some()),
        scale: [shared(picked.iter().map(|(_, c)| c.scale.x * 100.0)), shared(picked.iter().map(|(_, c)| c.scale.y * 100.0))],
        mode: shared(picked.iter().map(|(_, c)| mode_of(c.alignment))).flatten(),
        name: shared(picked.iter().map(|(_, c)| c.name.clone())),
        ranges: ranges([
            ("scaleX", Several::differing(picked.iter().map(|(_, c)| Some(c.scale.x * 100.0)))),
            ("scaleY", Several::differing(picked.iter().map(|(_, c)| Some(c.scale.y * 100.0)))),
        ]),
        corners: picked.into_iter().map(|(i, _)| i).collect(),
    })
}

/// The cap part for the caps among `hints` of `layer`, else for the caps on the nodes `points`.
pub fn cap_box(font: &Font, glyph: &str, layer: &Layer, hints: &[usize], points: &[(usize, usize)]) -> Option<CapBox> {
    let mut picked: Vec<(usize, CapHint)> = hints_of(layer, hints, cap_of);
    if picked.is_empty() {
        picked = caps_on_nodes(layer, points);
    }
    if picked.is_empty() {
        return None;
    }
    Some(CapBox {
        glyph: glyph.to_string(),
        layer: layer.id.clone(),
        exists: picked.iter().all(|(_, c)| font.glyph(&c.name).is_some()),
        scale: [shared(picked.iter().map(|(_, c)| c.scale.x * 100.0)), shared(picked.iter().map(|(_, c)| c.scale.y * 100.0))],
        mode: shared(picked.iter().map(|(_, c)| mode_of(c.alignment))).flatten(),
        fit: shared(picked.iter().map(|(_, c)| c.fit)),
        name: shared(picked.iter().map(|(_, c)| c.name.clone())),
        ranges: ranges([
            ("scaleX", Several::differing(picked.iter().map(|(_, c)| Some(c.scale.x * 100.0)))),
            ("scaleY", Several::differing(picked.iter().map(|(_, c)| Some(c.scale.y * 100.0)))),
        ]),
        caps: picked.into_iter().map(|(i, _)| i).collect(),
    })
}

/// The segment component part (`brush` false) or the brush part for those among `hints` of `layer`, else for those
/// whose host segment ends at one of the nodes `points`.
pub fn segment_box(font: &Font, glyph: &str, layer: &Layer, hints: &[usize], points: &[(usize, usize)], brush: bool) -> Option<SegmentBox> {
    let mut picked: Vec<(usize, SegmentHint)> = hints_of(layer, hints, |h| segment_of(h, brush));
    if picked.is_empty() {
        picked = segments_on_nodes(layer, points, brush);
    }
    if picked.is_empty() {
        return None;
    }
    Some(SegmentBox {
        glyph: glyph.to_string(),
        layer: layer.id.clone(),
        exists: picked.iter().all(|(_, s)| font.glyph(&s.name).is_some()),
        name: shared(picked.iter().map(|(_, s)| s.name.clone())),
        hints: picked.into_iter().map(|(i, _)| i).collect(),
        brush,
    })
}

/// The component at shape `index` of `shapes` and its glyph, when that glyph has properties.
fn smart_component<'f>(font: &'f Font, shapes: &'f [Shape], index: usize) -> Option<(&'f Component, &'f Glyph)> {
    let Some(Shape::Component(c)) = shapes.get(index) else { return None };
    let base = font.glyph(&c.glyph)?;
    (!base.info.parts.is_empty()).then_some((c, base.as_ref()))
}

/// Whether one of the `selected` of `shapes` is a smart component.
pub fn any_smart(font: &Font, shapes: &[Shape], selected: &BTreeSet<usize>) -> bool {
    selected.iter().any(|&i| smart_component(font, shapes, i).is_some())
}

/// The value of `part` that component `c` of the smart glyph `base` draws in `master`: its stored value, else the end
/// of the range its glyph's default pole layer (the master layer when the master has pole layers, else the first)
/// draws, the top when that layer does not name one.
pub fn current_value(base: &Glyph, c: &Component, master: &str, part: &PartProperty) -> f64 {
    if let Some(v) = c.info.smart_values.iter().find(|v| v.property == part.name) {
        return v.value;
    }
    let mut poles = pole_layers(base, master);
    let first = poles.next();
    let default = if first.is_some_and(|l| l.is_master_layer()) { first } else { poles.find(|l| l.is_master_layer()).or(first) };
    match default.and_then(|l| l.info.attrs.smart_poles.iter().find(|p| p.property == part.name)) {
        Some(p) if !p.top => part.bottom_value,
        _ => part.top_value,
    }
}

/// Most masters besides the one edited that a smart component is tried in.
const MAX_SMART_MASTERS: usize = 32;

/// The smart components among `components` of `layer`'s `side` and one row per property, by name in order of first
/// appearance; the range comes from the first glyph that has the name. `None` when none of them is a smart component.
pub fn smart_model(font: &Font, glyph: &str, layer: &Layer, side: LayerSide, components: &[usize]) -> Option<SmartModel> {
    let shapes = layer.parts(side).shapes;
    let mut picked: Vec<usize> =
        components.iter().copied().filter(|&i| smart_component(font, shapes, i).is_some()).take(MAX_SMART_COMPONENTS).collect();
    picked.sort_unstable();
    picked.dedup();
    if picked.is_empty() {
        return None;
    }
    let mut rows: Vec<SmartRow> = Vec::new();
    for &i in &picked {
        let Some((c, base)) = smart_component(font, shapes, i) else { continue };
        for part in base.info.parts.iter().take(MAX_PART_PROPERTIES) {
            let value = current_value(base, c, &layer.master, part);
            if let Some(r) = rows.iter_mut().find(|r| r.name == part.name) {
                let now = r.range.map_or([r.value; 2], |range| [Some(range.least), Some(range.most)]);
                r.range = Several::differing(now.into_iter().chain([Some(value)]));
                if r.range.is_some() {
                    r.value = None;
                }
                r.components.push(i);
            } else if rows.len() < MAX_PART_PROPERTIES {
                rows.push(SmartRow {
                    name: part.name.clone(),
                    min: part.bottom_value,
                    max: part.top_value,
                    toggle: is_toggle(part),
                    value: Some(value),
                    range: None,
                    components: vec![i],
                    fault: None,
                });
            }
        }
    }
    for &i in &picked {
        let Some(fault) = smart_component(font, shapes, i).and_then(|(c, _)| smart_fault(font, c, &layer.master)) else { continue };
        for row in rows.iter_mut().filter(|row| row.components.contains(&i)) {
            row.fault.get_or_insert_with(|| fault.clone());
        }
    }
    Some(SmartModel { glyph: glyph.to_string(), layer: layer.id.clone(), background: !side.is_outline(), components: picked, rows })
}

/// Why the smart component `c` cannot be drawn in one of the masters, the one `here` first; another is named.
fn smart_fault(font: &Font, c: &Component, here: &str) -> Option<String> {
    let others = font.masters.iter().filter(|master| master.id != here).take(MAX_SMART_MASTERS);
    let here = std::iter::once((here, None)).chain(others.map(|master| (master.id.as_str(), Some(master.name.as_str()))));
    here.into_iter().find_map(|(master, named)| {
        let reason = component_shapes(font, c, master, &mut MAX_SMART_COMPONENTS.clone()).err()?;
        Some(match named {
            Some(name) => format!("{name}: {reason}"),
            None => reason,
        })
    })
}

/// `c` with its property `name` at `value`.
fn at_value(c: &Component, name: &str, value: f64) -> Component {
    let mut probe = c.clone();
    probe.info.smart_values.retain(|v| v.property != name);
    probe.info.smart_values.push(SmartValue { property: name.to_string(), value });
    probe
}

/// The smart handles of the smart components among `shapes` of `layer`'s foreground (smart values are set on the
/// foreground), at most [`MAX_HANDLE_COMPONENTS`] components. A locked component has none, and a property has one
/// only when the anchor of its exact name moves between the property's two ends.
pub fn smart_handles(font: &Font, layer: &Layer, shapes: &BTreeSet<usize>) -> Vec<SmartHandle> {
    let mut out = Vec::new();
    for &shape in shapes.iter().filter(|&&i| smart_component(font, &layer.shapes, i).is_some()).take(MAX_HANDLE_COMPONENTS) {
        let Some((c, base)) = smart_component(font, &layer.shapes, shape).filter(|(c, _)| !c.info.locked) else { continue };
        for part in base.info.parts.iter().take(MAX_SMART_PARTS) {
            let position = |probe: &Component| -> Option<Point> {
                let anchors = component_anchors(font, probe, &layer.master).ok()??;
                let a = anchors.iter().find(|a| a.name == part.name)?;
                let p = c.affine() * Point::new(a.x, a.y);
                (p.x.is_finite() && p.y.is_finite()).then_some(p)
            };
            let (min, max) = (part.bottom_value.min(part.top_value), part.bottom_value.max(part.top_value));
            let end = |value: f64| position(&at_value(c, &part.name, value));
            let (Some(at), Some(at_min), Some(at_max)) = (position(c), end(min), end(max)) else { continue };
            if (at_max - at_min).hypot() < SAME_POSITION {
                continue;
            }
            out.push(SmartHandle { shape, property: part.name.clone(), at, at_min, at_max, min, max });
        }
    }
    out
}

/// The `Width` and `Height` properties (the names matched exactly) of the first of `shapes` of `layer`'s foreground
/// that is a smart component, with its extent at each end of them, measured as the box of a component is: from its
/// nodes and handles.
pub fn smart_sizes(font: &Font, layer: &Layer, shapes: &BTreeSet<usize>) -> Vec<SmartSize> {
    let mut out = Vec::new();
    for &shape in shapes.iter().take(1) {
        let Some((c, base)) = smart_component(font, &layer.shapes, shape) else { continue };
        let axis = |name: &str, horizontal: bool| -> Option<SmartAxis> {
            let part = base.info.parts.iter().take(MAX_SMART_PARTS).find(|p| p.name == name)?;
            let (min, max) = (part.bottom_value.min(part.top_value), part.bottom_value.max(part.top_value));
            let size = |value: f64| -> Option<f64> {
                let b = font.component_outline(&at_value(c, name, value), &layer.master).ok()?.control_box();
                let size = if horizontal { b.width() } else { b.height() };
                size.is_finite().then_some(size)
            };
            Some(SmartAxis { property: name.to_string(), min, max, size_at_min: size(min)?, size_at_max: size(max)? })
        };
        out.push(SmartSize { shape, width: axis("Width", true), height: axis("Height", false) });
    }
    out
}

#[cfg(test)]
mod tests {
    use glyphcraft_model::Transform;

    use super::values;

    /// A mirrored matrix reads as a negative horizontal scale; a slanted one has no fields.
    #[test]
    fn matrices_split_into_scale_and_rotation() {
        let mirrored = values(&Transform::Matrix([-1.0, 0.0, 0.0, 1.0, 10.0, 20.0])).map(|v| (v.scale_x, v.scale_y, v.rotation, v.x));
        assert_eq!(mirrored, Some((-100.0, 100.0, 0.0, 10.0)));
        let turned = values(&Transform::Matrix([0.0, 2.0, -2.0, 0.0, 0.0, 0.0])).map(|v| (v.scale_x.round(), v.rotation.round()));
        assert_eq!(turned, Some((200.0, 90.0)));
        assert_eq!(values(&Transform::Matrix([1.0, 0.0, 0.5, 1.0, 0.0, 0.0])), None);
    }
}
