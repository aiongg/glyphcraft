//! Cap components, segment components and brushes fitted into outlines. Behaviour:
//! `docs/spec/09-reusing-shapes.md` § 8 to § 10 and the `cap.*`, `capComponent.*`,
//! `segmentComponent.*` and `brush.*` rows; the fitting follows the rows' guesses until the
//! reference app's exports are in (`docs/plans/M13.md` § 3 and § 8).
//!
//! Each is a hint on the layer, as a corner component is ([`crate::corner`]):
//! - a **cap** (`_cap.<name>`) sits on two neighbouring nodes of one path, the end of a stroke,
//!   with a scale, an alignment and a Fit flag that sizes it to the stroke's width. Its glyph
//!   carries an `origin` anchor, or `node1` and `node2` anchors for both stem nodes;
//! - a **segment component** (`_segment.<name>`, one open path from anchor `start` to `end`)
//!   replaces one segment of a host path, bent along it without adding nodes;
//! - a **brush** (`_brush.<name>`, one closed path, anchors `start` and `end`) is drawn along one
//!   segment: the outline between the anchors stretches and bends, the rest keeps its shape.
//!
//! Outline resolution calls [`fit_layer`]: the caps are fitted first, the other
//! attachment and corner hints of the layer are moved to the nodes they sat on, and the corners
//! are fitted into the result. One that cannot be fitted is left out on its own. Inserted nodes are
//! rounded to whole units, as corner components are.
//!
//! ## How a cap is fitted
//! The cap glyph's first path is open. It is placed in the cap glyph's own frame, with its
//! reference point (`node1`, else `origin`, else the layer origin) at (0, 0) and the `node1` to
//! `node2` line along x; it is scaled there, turned by the alignment and moved so the reference
//! point lands on the first host node. The path then takes the place of the straight segment
//! between the two host nodes: the side before the first node is cut at its point nearest the
//! cap's start node and ends there, and the side after the second node starts at the cap's end
//! node, cut likewise. The cap glyph's other paths are added to the layer, placed the same way.
//!
//! The cap glyph is drawn as for the bottom end of a stem whose path runs counter-clockwise, so
//! on the top end the centre alignment turns it 180 degrees. Alignments: centre (`Both`) lays the
//! cap's x axis on the line from the first to the second host node; left turns the cap's y axis
//! onto the side before the first node, right onto the side after the second, with its x axis
//! always on the second node's side of the first, whichever way the path runs; none does not turn
//! it. With Fit on, the horizontal scale is the host nodes' distance over the cap's reference
//! width: the `node1` to `node2` distance, or for an origin-only cap the distance between the two
//! ends of its path along x (its drawn width when they lie over each other, its advance width
//! when that is 0 too).
//!
//! A cap can sit further out or in than the two nodes: before it is fitted they move by its place,
//! in font units, each along its own side of the stem. Out goes straight on in the direction the
//! side ends with; in follows the side, and is refused past the side's other end.
//!
//! ## How segment components and brushes are bent
//! Both read their glyph in a frame whose x axis runs from the `start` anchor to the `end`
//! anchor (a segment glyph without them uses its path's end nodes; a brush glyph uses (0, 0) and
//! (advance width, 0), where Set Anchors puts them). A point's x is its fraction of the
//! start-to-end length, its y its distance from that line, positive on the left. The host segment
//! is measured by its arc length, sampled at most [`MAX_ARC_SAMPLES`] times; each point goes to
//! the host point at the same fraction of that length, moved by its distance along the host's
//! left normal there. Only existing points move: a straight host scales the shape along its
//! length and not across it, a curved host bends it without new nodes, and a line between two
//! on-curve nodes stays a line.
//!
//! A segment component's open path takes the place of the host segment, its end nodes taking the
//! host's end nodes' places. A brush's closed path is added to the layer and the host path stays;
//! the brush outline before `start` and after `end` does not stretch: it moves rigidly with the
//! host's direction at that end. A brush that repeats divides the host's length into as many equal
//! parts as it has copies and draws the closed path along each, so every copy is whole. The number of
//! copies is stored, not worked out from the host at each fitting: the masters of a glyph have hosts of
//! different lengths and need as many paths each to interpolate. Fitting order: caps, then segment components, then brushes.

use std::collections::{BTreeMap, BTreeSet};

use glyphcraft_geom::{Affine, CubicBez, ParamCurve, ParamCurveNearest, Point, QuadBez, Shape as _, Vec2};
use glyphcraft_plist::{Array, Dict, Layout, Num, Number, Str, Value};

use crate::corner::{ADDED_NODE_COST, CORNER_HINT, CornerAlignment, reading_cost};
use crate::fitted_marks::Marks;
use crate::super_smooth::resolved_shapes;
use crate::{Family, Font, Glyph, Hint, Layer, MAX_OUTLINE_ELEMENTS, Node, NodeKind, Path, Shape, in_range};

/// The hint type of a cap component.
pub const CAP_HINT: &str = "Cap";
/// The hint type of a segment component.
pub const SEGMENT_HINT: &str = "Segment";
/// The hint type of a brush.
pub const BRUSH_HINT: &str = "Brush";
/// What a cap glyph's name starts with.
pub const CAP_PREFIX: &str = "_cap.";
/// What a segment glyph's name starts with.
pub const SEGMENT_PREFIX: &str = "_segment.";
/// What a brush glyph's name starts with.
pub const BRUSH_PREFIX: &str = "_brush.";
/// Most points sampled along one host segment to measure its arc length.
pub const MAX_ARC_SAMPLES: usize = 4096;
/// Samples per curve piece of a host segment, while [`MAX_ARC_SAMPLES`] allows.
const SAMPLES_PER_PIECE: usize = 64;
/// Largest cap scale, in either direction, as a factor (100 is 10,000 %), stored or computed by
/// Fit.
pub const MAX_CAP_SCALE: f64 = 100.0;
/// Most node moves fitting the attachments of one layer may cost: each fit rebuilds its host path, and
/// an added node counts as many moves (as for [`crate::corner::MAX_CORNER_WORK`]).
pub const MAX_ATTACH_WORK: usize = 50_000_000;
/// The `options` bit that turns Fit on; the low bits hold the alignment.
pub const CAP_FIT_BIT: i64 = 8;
/// The key in a cap hint's `settings` of its place along the stem ([`CapHint::place`]).
pub const CAP_PLACE_KEY: &str = "com.glyphcraft.capPlace";
/// The key in a brush hint's `settings` of how many copies it repeats ([`SegmentHint::copies`]).
pub const BRUSH_COPIES_KEY: &str = "com.glyphcraft.brushCopies";
/// Most copies one brush repeats along its segment.
pub const MAX_BRUSH_COPIES: usize = 1_000;
/// Shortest stem end, in font units, a cap can sit on: below it the stem's direction is lost.
const MIN_STEM: f64 = 1e-6;

/// A cap component as its hint stores it.
#[derive(Clone, Debug, PartialEq)]
pub struct CapHint {
    /// The cap glyph (`_cap.<name>`).
    pub name: String,
    /// The path (shape index) and its first stem node; the second is the next node. `node`
    /// counts in file order, as [`crate::corner::CornerHint::new`] explains: on a closed path the
    /// start node is last.
    pub shape: usize,
    pub node: usize,
    /// Horizontal and vertical scale as factors; with Fit on the horizontal one is not used.
    pub scale: Vec2,
    pub alignment: CornerAlignment,
    /// Sized to the stroke's width (`capComponent.setFit`).
    pub fit: bool,
    /// How far along the stem it sits from the two nodes, in font units: out of the stem, or into it
    /// when negative (`capComponent.setPlace`).
    pub place: f64,
}

impl CapHint {
    /// A cap of `name` on file-order node `node` of path `shape` and the node after it, unscaled,
    /// aligned left, Fit off.
    pub fn new(name: impl Into<String>, shape: usize, node: usize) -> Self {
        Self { name: name.into(), shape, node, scale: Vec2::new(1.0, 1.0), alignment: CornerAlignment::Left, fit: false, place: 0.0 }
    }

    /// The cap `name` as it is hung on a stroke end: as wide as the end and along it, so that both of its ends meet the stroke.
    pub fn fitted(name: impl Into<String>, shape: usize, node: usize) -> Self {
        Self { alignment: CornerAlignment::Both, fit: true, ..Self::new(name, shape, node) }
    }

    /// The stored `options`: the alignment, plus [`CAP_FIT_BIT`] with Fit on.
    pub fn options(&self) -> i64 {
        self.alignment.option() + if self.fit { CAP_FIT_BIT } else { 0 }
    }

    /// The hint that stores this cap, with the keys a version 3 `.glyphs` file writes.
    pub fn to_hint(&self) -> Hint {
        let int = |v: usize| Value::Number(Number::int(i64::try_from(v).unwrap_or(i64::MAX)));
        let float = |v: f64| Number::float(v).map_or_else(|| Value::Number(Number::int(1)), Value::Number);
        let pair = |items: Vec<Value>| Value::Array(Array { items, layout: Layout::Compact, ..Default::default() });
        let mut d = Dict::new();
        d.insert("name", Value::String(Str::new(self.name.clone())));
        if self.options() != 0 {
            d.insert("options", Value::Number(Number::int(self.options())));
        }
        d.insert("origin", pair(vec![int(self.shape), int(self.node)]));
        if self.scale != Vec2::new(1.0, 1.0) {
            d.insert("scale", pair(vec![float(self.scale.x), float(self.scale.y)]));
        }
        set_cap_place(&mut d, self.place);
        d.insert("type", Value::String(Str::new(CAP_HINT)));
        Hint::new(Family::Glyphs, Value::Dict(d))
    }
}

/// A segment component or a brush as its hint stores it.
#[derive(Clone, Debug, PartialEq)]
pub struct SegmentHint {
    /// The segment or brush glyph.
    pub name: String,
    /// The path (shape index) and the on-curve node the host segment ends at, in file order (on
    /// a closed path the start node is last).
    pub shape: usize,
    pub node: usize,
    /// How many copies of a brush follow each other along the segment, 1 to [`MAX_BRUSH_COPIES`]
    /// (`brush.setRepeat`); `None` for a brush stretched along it, and for a segment component.
    pub copies: Option<usize>,
}

impl SegmentHint {
    /// A segment component or brush of `name` on the segment ending at file-order node `node` of
    /// path `shape`, stretched along it.
    pub fn new(name: impl Into<String>, shape: usize, node: usize) -> Self {
        Self { name: name.into(), shape, node, copies: None }
    }

    /// The hint of type `kind` that stores it: `type`, `name` and `origin`, and the copies of a
    /// brush that repeats.
    fn to_hint(&self, kind: &str) -> Hint {
        let int = |v: usize| Value::Number(Number::int(i64::try_from(v).unwrap_or(i64::MAX)));
        let mut d = Dict::new();
        d.insert("name", Value::String(Str::new(self.name.clone())));
        d.insert("origin", Value::Array(Array { items: vec![int(self.shape), int(self.node)], layout: Layout::Compact, ..Default::default() }));
        d.insert("type", Value::String(Str::new(kind)));
        if kind == BRUSH_HINT {
            set_brush_copies(&mut d, self.copies);
        }
        Hint::new(Family::Glyphs, Value::Dict(d))
    }
}

/// One attachment on a layer.
#[derive(Clone, Debug, PartialEq)]
pub enum Attachment {
    Cap(CapHint),
    Segment(SegmentHint),
    Brush(SegmentHint),
}

impl Attachment {
    /// The hint that stores this attachment.
    pub fn to_hint(&self) -> Hint {
        match self {
            Attachment::Cap(c) => c.to_hint(),
            Attachment::Segment(s) => s.to_hint(SEGMENT_HINT),
            Attachment::Brush(b) => b.to_hint(BRUSH_HINT),
        }
    }

    /// The cap, segment or brush glyph.
    pub fn name(&self) -> &str {
        match self {
            Attachment::Cap(c) => &c.name,
            Attachment::Segment(s) | Attachment::Brush(s) => &s.name,
        }
    }

    /// The host path (shape index) and the stored file-order node.
    pub fn origin(&self) -> (usize, usize) {
        match self {
            Attachment::Cap(c) => (c.shape, c.node),
            Attachment::Segment(s) | Attachment::Brush(s) => (s.shape, s.node),
        }
    }

    /// The kind's name in messages: cap, segment or brush.
    pub fn noun(&self) -> &'static str {
        match self {
            Attachment::Cap(_) => "cap",
            Attachment::Segment(_) => "segment",
            Attachment::Brush(_) => "brush",
        }
    }

    /// The order in which a layer's attachments are fitted.
    fn rank(&self) -> u8 {
        match self {
            Attachment::Cap(_) => 0,
            Attachment::Segment(_) => 1,
            Attachment::Brush(_) => 2,
        }
    }
}

/// Why an attachment could not be fitted.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[error("`{glyph}`: {message}")]
pub struct AttachError {
    /// The cap, segment or brush glyph.
    pub glyph: String,
    pub message: String,
}

/// Whether `hint` is a cap component.
pub fn is_cap(hint: &Hint) -> bool {
    hint.kind() == Some(CAP_HINT)
}

/// Whether `hint` is a segment component.
pub fn is_segment(hint: &Hint) -> bool {
    hint.kind() == Some(SEGMENT_HINT)
}

/// Whether `hint` is a brush.
pub fn is_brush(hint: &Hint) -> bool {
    hint.kind() == Some(BRUSH_HINT)
}

/// Whether `hint` is a cap component, a segment component or a brush.
pub fn is_attachment(hint: &Hint) -> bool {
    matches!(hint.kind(), Some(CAP_HINT | SEGMENT_HINT | BRUSH_HINT))
}

/// What a corner, cap, segment component or brush hint uses: its kind in messages and replies
/// (`corner`, `cap`, `segment` or `brush`) and the glyph it names. `None` for a hint of another kind
/// and for one that names no glyph; the hint's other keys are not read.
pub fn used_glyph(hint: &Hint) -> Option<(&'static str, &str)> {
    let kind = match hint.kind()? {
        CORNER_HINT => "corner",
        CAP_HINT => "cap",
        SEGMENT_HINT => "segment",
        BRUSH_HINT => "brush",
        _ => return None,
    };
    let name = hint.value.as_dict()?.get("name")?.as_str().filter(|n| !n.is_empty())?;
    Some((kind, name))
}

/// Whether `name` is a cap glyph's name: `_cap.` and at least one more character.
pub fn is_cap_name(name: &str) -> bool {
    name.len() > CAP_PREFIX.len() && name.starts_with(CAP_PREFIX)
}

/// Whether `name` is a segment glyph's name: `_segment.` and at least one more character.
pub fn is_segment_name(name: &str) -> bool {
    name.len() > SEGMENT_PREFIX.len() && name.starts_with(SEGMENT_PREFIX)
}

/// Whether `name` is a brush glyph's name: `_brush.` and at least one more character.
pub fn is_brush_name(name: &str) -> bool {
    name.len() > BRUSH_PREFIX.len() && name.starts_with(BRUSH_PREFIX)
}

/// The attachment `hint` stores; `Ok(None)` for a hint of another kind, `Err` for an attachment
/// whose keys cannot be read.
pub fn attachment(hint: &Hint) -> Result<Option<Attachment>, String> {
    if is_segment(hint) {
        return Ok(segment_hint(hint)?.map(Attachment::Segment));
    }
    if is_brush(hint) {
        return Ok(segment_hint(hint)?.map(Attachment::Brush));
    }
    Ok(cap_hint(hint)?.map(Attachment::Cap))
}

/// The segment component or brush `hint` stores; `Ok(None)` when it is another kind of hint.
pub fn segment_hint(hint: &Hint) -> Result<Option<SegmentHint>, String> {
    let noun = match hint.kind() {
        Some(SEGMENT_HINT) => "segment",
        Some(BRUSH_HINT) => "brush",
        _ => return Ok(None),
    };
    let Some(d) = hint.value.as_dict() else { return Ok(None) };
    let name = d.get("name").and_then(Value::as_str).filter(|s| !s.is_empty()).ok_or_else(|| format!("the hint names no {noun} glyph"))?;
    let (shape, node) = origin(d)?;
    let copies = if is_brush(hint) { brush_copies(d)? } else { None };
    Ok(Some(SegmentHint { name: name.to_string(), shape, node, copies }))
}

/// The path index and node index of a hint's `origin`.
fn origin(d: &Dict) -> Result<(usize, usize), String> {
    let origin = numbers(d.get("origin").ok_or("the hint has no origin")?).ok_or("the hint's origin is not a list of numbers")?;
    let index = |v: f64| (v.is_finite() && v >= 0.0 && v.fract() == 0.0 && v <= f64::from(u32::MAX)).then_some(v as usize);
    let (shape, node) = match origin.as_slice() {
        &[s, n] => (index(s), index(n)),
        _ => (None, None),
    };
    let (Some(shape), Some(node)) = (shape, node) else { return Err("the hint's origin is not a path index and a node index".into()) };
    Ok((shape, node))
}

/// The cap `hint` stores; `Ok(None)` when it is another kind of hint.
pub fn cap_hint(hint: &Hint) -> Result<Option<CapHint>, String> {
    if !is_cap(hint) {
        return Ok(None);
    }
    let Some(d) = hint.value.as_dict() else { return Ok(None) };
    let name = d.get("name").and_then(Value::as_str).filter(|s| !s.is_empty()).ok_or("the hint names no cap glyph")?;
    let (shape, node) = origin(d)?;
    let scale = match d.get("scale") {
        None => Vec2::new(1.0, 1.0),
        Some(v) => match numbers(v).as_deref() {
            Some(&[x, y]) => Vec2::new(x, y),
            _ => return Err("the hint's scale is not two numbers".into()),
        },
    };
    check_scale(scale)?;
    let options = d.get("options").and_then(number).filter(|v| v.is_finite() && v.fract() == 0.0 && v.abs() <= 1024.0).unwrap_or(0.0) as i64;
    let alignment = CornerAlignment::from_option((options & (CAP_FIT_BIT - 1)) as f64);
    Ok(Some(CapHint { name: name.to_string(), shape, node, scale, alignment, fit: options & CAP_FIT_BIT != 0, place: cap_place(d)? }))
}

/// The entry `key` of a hint's `settings`, the dictionary every format keeps as it is.
fn setting<'a>(d: &'a Dict, key: &str) -> Option<&'a Value> {
    d.get("settings")?.as_dict()?.get(key)
}

/// Writes the entry `key` of a hint's `settings`, or takes it out; `settings` goes with its last entry.
fn put_setting(d: &mut Dict, key: &str, value: Option<Value>) {
    if value.is_none() && setting(d, key).is_none() {
        return;
    }
    let mut settings = d.get("settings").and_then(Value::as_dict).cloned().unwrap_or_default();
    settings.retain(|k, _| k != key);
    if let Some(value) = value {
        settings.insert(key, value);
    }
    let at = d.entries.iter().position(|(k, _)| k.as_str() == "settings");
    match at {
        Some(i) if settings.is_empty() => {
            d.remove_at(i);
        }
        Some(_) => d.insert("settings", Value::Dict(settings)),
        None => {
            let at = d.entries.iter().position(|(k, _)| k.as_str() > "settings").unwrap_or(d.entries.len());
            d.insert_at(at, "settings", Value::Dict(settings));
        }
    }
}

/// The place along the stem that a cap's hint stores; 0 when it stores none.
fn cap_place(d: &Dict) -> Result<f64, String> {
    let Some(v) = setting(d, CAP_PLACE_KEY) else { return Ok(0.0) };
    number(v).filter(|v| in_range(*v)).ok_or_else(|| "the hint's place along the stem is not a number or lies beyond the coordinate limit".into())
}

/// Writes a cap's place along the stem into its hint's dictionary; 0 is written without the key.
pub fn set_cap_place(d: &mut Dict, place: f64) {
    let whole = place.fract() == 0.0 && in_range(place);
    let value = if whole { Some(Number::int(place as i64)) } else { Number::float(place) };
    put_setting(d, CAP_PLACE_KEY, value.filter(|_| place != 0.0).map(Value::Number));
}

/// How many copies a brush's hint stores; `None` when it does not repeat.
fn brush_copies(d: &Dict) -> Result<Option<usize>, String> {
    let Some(v) = setting(d, BRUSH_COPIES_KEY) else { return Ok(None) };
    let count = number(v).filter(|v| v.fract() == 0.0 && (1.0..=MAX_BRUSH_COPIES as f64).contains(v));
    count.map(|v| Some(v as usize)).ok_or_else(|| format!("the hint's number of copies is not a whole number from 1 to {MAX_BRUSH_COPIES}"))
}

/// Writes how many copies a brush repeats into its hint's dictionary; `None`, for a brush that is
/// stretched, is written without the key.
pub fn set_brush_copies(d: &mut Dict, copies: Option<usize>) {
    let value = copies.map(|n| Value::Number(Number::int(i64::try_from(n.clamp(1, MAX_BRUSH_COPIES)).unwrap_or(1))));
    put_setting(d, BRUSH_COPIES_KEY, value);
}

/// How many whole copies of the brush at `hint` in `layer`'s hints come nearest to its segment's
/// length at the size they are drawn: at least one, at most [`MAX_BRUSH_COPIES`]. `work` counts what
/// that reads, over several calls; past [`MAX_ATTACH_WORK`] it is refused.
pub fn whole_copies(font: &Font, layer: &Layer, hint: usize, work: &mut usize) -> Result<usize, AttachError> {
    let stored = layer.info.hints.get(hint);
    let fail = |message: String| AttachError { glyph: stored.map(hint_name).unwrap_or_default(), message };
    let brush = match stored.map(attachment) {
        Some(Ok(Some(Attachment::Brush(b)))) => b,
        Some(Err(message)) => return Err(fail(message)),
        _ => return Err(fail(format!("hint {hint} is not a brush"))),
    };
    let glyph = font.glyph(&brush.name).ok_or_else(|| fail("there is no such brush glyph".into()))?;
    let Some(Shape::Path(path)) = layer.shapes.get(brush.shape) else {
        return Err(fail(format!("shape {} is not a path", brush.shape)));
    };
    let len = path.nodes.len();
    if brush.node >= len {
        return Err(fail(format!("path {} has {len} nodes; the brush sits on node {}", brush.shape, brush.node)));
    }
    charge(work, reading_cost(glyph).saturating_add(len)).map_err(fail)?;
    let drawn = StrokeGlyph::new(glyph, &layer.master, true).map_err(fail)?;
    let ids: Vec<Option<usize>> = (0..len).map(Some).collect();
    let (_, _, host) = host_segment(&path.resolved(), &ids, to_model(path.closed, len, brush.node), "brush").map_err(fail)?;
    // The cast saturates, and neither length is zero.
    Ok(((host.length / drawn.length).round() as usize).clamp(1, MAX_BRUSH_COPIES))
}

/// Maps the place along the stem that `hint` stores, if it is a cap that stores one: a length that
/// goes with the size of the drawing.
pub fn map_cap_place<E>(hint: &mut Hint, map: impl FnOnce(f64) -> Result<f64, E>) -> Result<(), E> {
    if !is_cap(hint) {
        return Ok(());
    }
    let Value::Dict(d) = &mut hint.value else { return Ok(()) };
    if let Ok(place) = cap_place(d)
        && place != 0.0
    {
        set_cap_place(d, map(place)?);
    }
    Ok(())
}

/// Refuses a scale that is not a number or lies beyond ±[`MAX_CAP_SCALE`].
fn check_scale(scale: Vec2) -> Result<(), String> {
    if scale.x.is_finite() && scale.y.is_finite() && scale.x.abs() <= MAX_CAP_SCALE && scale.y.abs() <= MAX_CAP_SCALE {
        return Ok(());
    }
    Err(format!("the scale ({}, {}) is not a number or is beyond ±{MAX_CAP_SCALE}", scale.x, scale.y))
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

// ── Layers ──────────────────────────────────────────────────────────────────────────────────────

/// The shapes of `layer` with every attachment fitted in, then its corner components;
/// `Ok(None)` when the layer has no attachment whose glyph exists, `Err` naming the first that
/// cannot be fitted ([`fit_layer`] fits the others all the same). A cap whose glyph does not
/// exist is left out, as a corner's is.
pub fn insert_attachments(font: &Font, layer: &Layer) -> Result<Option<Vec<Shape>>, AttachError> {
    let used = |h: &Hint| is_attachment(h) && !matches!(attachment(h), Ok(Some(a)) if font.glyph(a.name()).is_none());
    if !layer.info.hints.iter().any(used) {
        return Ok(None);
    }
    let Some(fit) = fit_layer(font, layer)? else { return Ok(None) };
    match fit.failed.into_iter().next() {
        Some(f) => Err(AttachError { glyph: f.glyph, message: f.message }),
        None => Ok(Some(fit.shapes)),
    }
}

/// An attachment or corner component that was left out of a fitting.
#[derive(Clone, Debug, PartialEq)]
pub struct Unfitted {
    /// Its position in the layer's hints.
    pub hint: usize,
    /// `corner`, `cap`, `segment` or `brush`.
    pub kind: &'static str,
    /// The glyph the hint names; empty when it names none.
    pub glyph: String,
    pub message: String,
}

impl std::fmt::Display for Unfitted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} `{}` (hint {}): {}", self.kind, self.glyph, self.hint, self.message)
    }
}

/// What [`fit_layer`] made of a layer.
#[derive(Clone, Debug, PartialEq)]
pub struct LayerFit {
    /// The layer's shapes with everything that could be fitted.
    pub shapes: Vec<Shape>,
    /// What was left out, in the order of the hints.
    pub failed: Vec<Unfitted>,
    /// Corners not drawn because an earlier one is on their node.
    pub repeated: Vec<Unfitted>,
}

/// The place an attachment or corner component was fitted to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// Its position in the layer's hints.
    pub hint: usize,
    /// From the units of its glyph to the layer's.
    pub by: Affine,
    /// How far, in units of the layer, the farthest node of the copy lies from where `by` puts it: the rounding to whole units, and
    /// what the fitting bent, cut or moved. What is fitted later onto a node of the copy is not in it.
    pub off: f64,
}

impl Placed {
    /// Notes the place `by` of a copy; `nodes` are the nodes as drawn, each with its copy.
    fn note<'a>(&mut self, by: Affine, nodes: impl Iterator<Item = (&'a Node, &'a Node)>) {
        (self.by, self.off) = (by, farthest(by, nodes));
    }
}

/// How far `by` misses the copy of a node by at most; `nodes` are the nodes as drawn, each with its copy.
pub(crate) fn farthest<'a>(by: Affine, nodes: impl Iterator<Item = (&'a Node, &'a Node)>) -> f64 {
    nodes.map(|(drawn, copy)| (by * drawn.point() - copy.point()).hypot()).fold(0.0, f64::max)
}

/// The places of the attachments and corner components of `layer` as [`fit_layer`] fits them all together, in the order of the
/// hints. One that is left out has none, and there are none when the layer passes a limit.
pub fn placed(font: &Font, layer: &Layer) -> Vec<Placed> {
    let mut notes = Vec::new();
    if !matches!(fit_noting(font, layer, Some(&mut notes)), Ok(Some(_))) {
        return Vec::new();
    }
    notes.sort_by_key(|p| p.hint);
    notes
}

/// The attachments, then the corner components, of `layer` fitted into its paths, each on its
/// own: one that cannot be fitted is left out and listed, and the nodes under it stay as they
/// were. `Ok(None)` when the layer has neither a corner hint nor an attachment to fit or list,
/// `Err` when the layer as a whole passes a work or node limit, so that nothing is fitted. The
/// shapes are as the outline has them ([`Layer::resolved`]).
pub fn fit_layer(font: &Font, layer: &Layer) -> Result<Option<LayerFit>, AttachError> {
    fit_noting(font, layer, None)
}

/// [`fit_layer`]; `notes` gets the place of everything that was fitted, in no order.
fn fit_noting(font: &Font, layer: &Layer, mut notes: Option<&mut Vec<Placed>>) -> Result<Option<LayerFit>, AttachError> {
    let mut indices = Vec::new();
    let mut failed = Vec::new();
    for (i, h) in layer.info.hints.iter().enumerate() {
        match attachment(h) {
            Ok(Some(a)) if font.glyph(a.name()).is_some() => indices.push(i),
            Ok(_) => {}
            Err(message) => {
                let kind = used_glyph(h).map_or("attachment", |(kind, _)| kind);
                failed.push(Unfitted { hint: i, kind, glyph: hint_name(h), message });
            }
        }
    }
    // Most layers have nothing to fit: they are not copied.
    if indices.is_empty() && failed.is_empty() && !layer.info.hints.iter().any(crate::corner::is_corner) {
        return Ok(None);
    }
    let resolved = layer.resolved();
    let layer = &*resolved;
    let attached = !indices.is_empty();
    let (fitted, unfitted) = fit_attachments(font, layer, &indices, notes.as_deref_mut())?;
    // The positions in `layer` of the hints `fitted` still holds.
    let gone: Vec<usize> = indices.iter().copied().filter(|i| !unfitted.iter().any(|f| f.hint == *i)).collect();
    let kept: Vec<usize> = (0..layer.info.hints.len()).filter(|i| !gone.contains(i)).collect();
    failed.extend(unfitted);
    let own = |i: usize| kept.get(i).copied().unwrap_or(i);
    let in_layer = |f: Unfitted| Unfitted { hint: own(f.hint), ..f };
    let mut repeated = Vec::new();
    let mut corner_notes: Option<Vec<Placed>> = notes.is_some().then(Vec::new);
    let with_corners = crate::corner::fit_corners(font, &fitted, corner_notes.as_mut());
    let shapes = match with_corners {
        Ok(Some(corners)) => {
            failed.extend(corners.failed.into_iter().map(in_layer));
            repeated.extend(corners.repeated.into_iter().map(in_layer));
            if let (Some(notes), Some(placed)) = (notes, corner_notes) {
                notes.extend(placed.into_iter().map(|p| Placed { hint: own(p.hint), ..p }));
            }
            corners.shapes
        }
        Ok(None) if attached || !failed.is_empty() => fitted.shapes,
        Ok(None) => return Ok(None),
        Err(e) => return Err(AttachError { glyph: e.corner, message: e.message }),
    };
    failed.sort_by_key(|f| f.hint);
    Ok(Some(LayerFit { shapes, failed, repeated }))
}

/// An estimate of what [`fit_layer`] takes for `layer`, in nodes read and moved: each attachment and corner reads every layer
/// of its glyph and goes over its path, which the others may have made longer, and over the positions of the hints. Not in it are
/// the search for the extra nodes that corners sit on, and the rounds that start again where such a corner fails; the copies of
/// the layer; and what an outline of its own takes to be bent or measured.
pub fn fitting_cost(font: &Font, layer: &Layer) -> usize {
    // Past these limits one round of the fitting stops, and so does the reading here.
    let most = MAX_ATTACH_WORK.saturating_add(crate::corner::MAX_CORNER_WORK);
    let nodes = |l: &Layer| l.shapes.iter().fold(0usize, |n, s| n.saturating_add(if let Shape::Path(p) = s { p.nodes.len() } else { 0 }));
    let (mut count, mut read, mut added) = (0usize, 0usize, 0usize);
    for (h, glyph) in layer.info.hints.iter().filter_map(|h| Some((h, font.glyph(used_glyph(h)?.1)?))) {
        let own = crate::corner::corner_layer(glyph, &layer.master).map_or(0, nodes);
        // The copies of a brush are paths of their own, which no other fit goes over.
        let copies = segment_hint(h).ok().flatten().and_then(|b| b.copies).unwrap_or(1);
        count = count.saturating_add(1);
        read = read.saturating_add(reading_cost(glyph)).saturating_add(own.saturating_mul(copies.saturating_sub(1)));
        added = added.saturating_add(own);
        if read >= most {
            return most;
        }
    }
    if count == 0 {
        return 0;
    }
    // To compare a position takes a small part of what it takes to move a node.
    let length = nodes(layer).saturating_add(added).saturating_add(layer.info.hints.len() / 64);
    count.saturating_mul(length).saturating_add(read).min(most)
}

/// `layer` with the attachments at `indices` (positions in the layer's hints) fitted into its
/// paths and their hints removed (Decompose Cap, Decompose Segment Component, Decompose Brush).
/// The other corner and attachment hints keep pointing at the nodes they sat on; a hint on a
/// cap's first node moves to the cap's start node, one on its second node to the cap's end node.
/// A super-smooth node of a path that changes stays one where the fit left its two curves alone; a
/// path that only carries brushes stays as it was drawn.
pub fn decompose_attachments(font: &Font, layer: &Layer, indices: &[usize]) -> Result<Layer, AttachError> {
    let changes = |i: &usize| match attachment(layer.info.hints.get(*i)?) {
        Ok(Some(a @ (Attachment::Cap(_) | Attachment::Segment(_)))) => Some(a.origin().0),
        _ => None,
    };
    let mut host = layer.clone();
    let marks = Marks::take(&mut host, indices.iter().filter_map(changes).collect());
    let (mut out, failed) = fit_attachments(font, &host, indices, None)?;
    if let Some(f) = failed.into_iter().next() {
        return Err(AttachError { glyph: f.glyph, message: f.message });
    }
    let own: Vec<usize> = (0..layer.shapes.len()).collect();
    marks.put_back(&mut out.shapes, &own);
    Ok(out)
}

/// [`decompose_attachments`], each attachment fitted on its own: one that cannot be fitted keeps
/// its hint, leaves its path as it was and is listed. `Err` for an index that holds no readable
/// attachment, and when the layer passes a work or node limit. `notes` gets the place of every one that was fitted.
fn fit_attachments(
    font: &Font,
    layer: &Layer,
    indices: &[usize],
    mut notes: Option<&mut Vec<Placed>>,
) -> Result<(Layer, Vec<Unfitted>), AttachError> {
    let bad = |glyph: &str, message: String| AttachError { glyph: glyph.to_string(), message };
    let mut items: Vec<(usize, Attachment)> = Vec::new();
    for &i in indices {
        let hint = layer.info.hints.get(i).ok_or_else(|| bad("", format!("the layer has no hint {i}")))?;
        let item = attachment(hint)
            .map_err(|m| bad(&hint_name(hint), m))?
            .ok_or_else(|| bad("", format!("hint {i} is not a cap component, a segment component or a brush")))?;
        if !items.iter().any(|(j, _)| *j == i) {
            items.push((i, item));
        }
    }
    items.sort_by_key(|(_, a)| a.rank());
    let mut shapes = layer.shapes.clone();
    let mut ids: Vec<Vec<Option<usize>>> =
        shapes.iter().map(|s| if let Shape::Path(p) = s { (0..p.nodes.len()).map(Some).collect() } else { Vec::new() }).collect();
    let old: Vec<(bool, usize)> = shapes.iter().map(|s| if let Shape::Path(p) = s { (p.closed, p.nodes.len()) } else { (false, 0) }).collect();
    let mut extra = Vec::new();
    let mut work = 0usize;
    let mut failed = Vec::new();
    for (i, item) in &items {
        let (shape, node) = item.origin();
        // A fit changes its path as it goes: a copy puts it back when the attachment is left out.
        let before = match (shapes.get(shape), ids.get(shape)) {
            (Some(Shape::Path(p)), Some(path_ids)) => {
                charge(&mut work, p.nodes.len()).map_err(|m| bad(item.name(), m))?;
                Some((p.clone(), path_ids.clone()))
            }
            _ => None,
        };
        let added = extra.len();
        let mut note = notes.is_some().then_some(Placed { hint: *i, by: Affine::IDENTITY, off: 0.0 });
        let result = (|| -> Result<(), Stop> {
            let glyph = font.glyph(item.name()).ok_or_else(|| format!("there is no such {} glyph", item.noun()))?;
            charge(&mut work, reading_cost(glyph)).map_err(Stop::Layer)?;
            let Some(&(closed, len)) = old.get(shape) else { return Err(format!("there is no path at shape index {shape}").into()) };
            let (Some(Shape::Path(path)), Some(path_ids)) = (shapes.get_mut(shape), ids.get_mut(shape)) else {
                return Err(format!("shape {shape} is not a path").into());
            };
            if node >= len {
                return Err(format!("path {shape} has {len} nodes; the {} sits on node {node}", item.noun()).into());
            }
            let target = to_model(closed, len, node);
            match item {
                Attachment::Cap(cap) => {
                    let geometry = CapGlyph::new(glyph, &layer.master)?;
                    let second = if closed { (target + 1) % len } else { target + 1 };
                    let placed = fit_cap_into(path, path_ids, &geometry, cap, (target, second), &mut work, note.as_mut())?;
                    extra.extend(placed.into_iter().map(Shape::Path));
                }
                Attachment::Segment(_) => {
                    let geometry = StrokeGlyph::new(glyph, &layer.master, false)?;
                    fit_segment_into(path, path_ids, &geometry, target, &mut work, note.as_mut())?;
                }
                Attachment::Brush(brush) => {
                    let geometry = StrokeGlyph::new(glyph, &layer.master, true)?;
                    let copies = brush.copies.unwrap_or(1);
                    let drawn = brush_paths(&path.resolved(), path_ids, &geometry, (target, copies), &mut work, note.as_mut())?;
                    extra.extend(drawn.into_iter().map(Shape::Path));
                }
            }
            Ok(())
        })();
        match result {
            Ok(()) => {
                if let (Some(notes), Some(note)) = (notes.as_deref_mut(), note) {
                    notes.push(note);
                }
            }
            Err(Stop::Layer(message)) => return Err(bad(item.name(), message)),
            Err(Stop::One(message)) => {
                extra.truncate(added);
                if let (Some((path, path_ids)), Some(Shape::Path(p)), Some(slot)) = (before, shapes.get_mut(shape), ids.get_mut(shape)) {
                    (*p, *slot) = (path, path_ids);
                }
                failed.push(Unfitted { hint: *i, kind: item.noun(), glyph: item.name().to_string(), message });
            }
        }
    }
    shapes.extend(extra);
    let mut out = layer.clone();
    let maps: Vec<Option<PathMap>> = old
        .iter()
        .zip(&ids)
        .zip(&shapes)
        .map(|(((closed, len), ids), shape)| {
            let Shape::Path(p) = shape else { return None };
            if ids.len() == *len && ids.iter().enumerate().all(|(i, id)| *id == Some(i)) {
                return None;
            }
            let mut new_of_old = vec![None; *len];
            for (new, id) in ids.iter().enumerate() {
                if let Some(slot) = id.and_then(|o| new_of_old.get_mut(o)) {
                    *slot = Some(new);
                }
            }
            Some(PathMap { closed: *closed, old_len: *len, new_len: p.nodes.len(), new_of_old })
        })
        .collect();
    let removed: Vec<usize> = items.iter().map(|(i, _)| *i).filter(|i| !failed.iter().any(|f| f.hint == *i)).collect();
    out.info.hints = layer.info.hints.iter().enumerate().filter(|(i, _)| !removed.contains(i)).map(|(_, h)| remap_hint(h, &maps)).collect();
    out.shapes = shapes;
    Ok((out, failed))
}

/// `shapes` (a layer's shapes in master `master`) with `cap` fitted onto its two nodes.
pub fn fit_cap(font: &Font, master: &str, shapes: &[Shape], cap: &CapHint) -> Result<Vec<Shape>, AttachError> {
    fit_one(font, master, shapes, cap.to_hint())
}

/// `shapes` (a layer's shapes in master `master`) with the segment that `segment` names
/// replaced by the segment glyph's path, bent along it.
pub fn fit_segment(font: &Font, master: &str, shapes: &[Shape], segment: &SegmentHint) -> Result<Vec<Shape>, AttachError> {
    fit_one(font, master, shapes, segment.to_hint(SEGMENT_HINT))
}

/// `shapes` (a layer's shapes in master `master`) with the brush's outline drawn along the
/// segment that `brush` names, added after them.
pub fn fit_brush(font: &Font, master: &str, shapes: &[Shape], brush: &SegmentHint) -> Result<Vec<Shape>, AttachError> {
    fit_one(font, master, shapes, brush.to_hint(BRUSH_HINT))
}

/// `shapes`, as the outline has them, with the one attachment `hint` fitted in.
fn fit_one(font: &Font, master: &str, shapes: &[Shape], hint: Hint) -> Result<Vec<Shape>, AttachError> {
    let mut layer = Layer::new(master, 0.0);
    layer.shapes = resolved_shapes(shapes).into_owned();
    layer.info.hints.push(hint);
    Ok(decompose_attachments(font, &layer, &[0])?.shapes)
}

/// What [`insert_all`] did.
#[derive(Debug, Default)]
pub struct AttachOutlines {
    /// Layers whose attachments or corners were fitted.
    pub layers: usize,
    /// The hints fitted into those layers, by kind ([`used_glyph`]).
    pub fitted: BTreeMap<&'static str, usize>,
    /// Hints taken off those layers, and not drawn, because their glyph does not exist.
    pub missing: usize,
    /// What was left out, and why.
    pub failed: Vec<String>,
    /// Brush glyphs that hold more than the one closed path drawn, and corners on a node that already
    /// has one.
    pub notes: Vec<String>,
}

/// An attachment as the layers of one glyph share it: kind, glyph and `origin`.
type Shared = (&'static str, String, String);

/// Most times the layers of a glyph are fitted again because leaving one attachment out made
/// another fail.
const MAX_MASTER_ROUNDS: usize = 4;

/// `font` with the attachments and corner components of every layer (not the backgrounds)
/// fitted into its paths and those hints removed, as the compile reads a source. One that cannot
/// be fitted on one layer is left out on every layer that interpolates with it (the master and
/// intermediate layers, and the alternate layers of the same axis rules), also where such a layer
/// names another glyph of the kind at that place, so the masters stay compatible; its nodes stay as
/// they were. So is what the other layers hold in the place of one whose glyph does not exist. A
/// layer that passes a work or node limit is left as it was with its hints, and so are the layers
/// that interpolate with it.
pub fn insert_all(font: &Font) -> (Font, AttachOutlines) {
    let mut report = AttachOutlines::default();
    let mut brushes: BTreeSet<String> = BTreeSet::new();
    let mut changes: Vec<(usize, usize, Vec<Shape>)> = Vec::new();
    for (gi, glyph) in font.glyphs.iter().enumerate() {
        if !has_fitted_hints(glyph) {
            continue;
        }
        for layer in &glyph.layers {
            for (kind, name) in layer.info.hints.iter().filter_map(used_glyph) {
                if kind == "brush" {
                    brushes.insert(name.to_string());
                }
            }
        }
        fit_glyph(font, glyph, gi, &mut changes, &mut report);
    }
    for name in brushes {
        let extra = font.glyph(&name).is_some_and(|g| g.layers.iter().any(|l| l.is_master_layer() && l.shapes.len() > 1));
        if extra {
            report.notes.push(format!("the brush glyph `{name}` holds more than one shape: its first closed path is drawn, the rest is ignored"));
        }
    }
    if changes.is_empty() {
        return (font.clone(), report);
    }
    let mut out = font.clone();
    for (gi, li, shapes) in changes {
        if let Some(mut g) = out.glyphs.get_mut_at(gi)
            && let Some(l) = g.layers.get_mut(li)
        {
            l.shapes = shapes;
            l.info.hints.retain(|h| !is_attachment(h) && h.kind() != Some(CORNER_HINT));
            report.layers += 1;
        }
    }
    (out, report)
}

fn has_fitted_hints(glyph: &Glyph) -> bool {
    glyph.layers.iter().any(|l| l.info.hints.iter().any(|h| is_attachment(h) || h.kind() == Some(CORNER_HINT)))
}

/// The layers of `glyph` whose outlines [`insert_all`] changes, each as its index in the glyph's
/// layers with the shapes it gets.
pub fn fitted_glyph(font: &Font, glyph: &Glyph) -> Vec<(usize, Vec<Shape>)> {
    let mut changes = Vec::new();
    if has_fitted_hints(glyph) {
        fit_glyph(font, glyph, 0, &mut changes, &mut AttachOutlines::default());
    }
    changes.into_iter().map(|(_, layer, shapes)| (layer, shapes)).collect()
}

/// [`insert_all`] for `glyph` (number `gi`), one group of interpolating layers at a time.
fn fit_glyph(font: &Font, glyph: &Glyph, gi: usize, changes: &mut Vec<(usize, usize, Vec<Shape>)>, report: &mut AttachOutlines) {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (li, layer) in glyph.layers.iter().enumerate() {
        // Backups, colour layers and the like interpolate with nothing.
        let interpolates = |l: &Layer| (l.is_master_layer() || !l.info.attrs.is_empty()) && crate::pinned::is_outline_layer(l);
        let found = groups.iter().position(|g| {
            let first = g.first().and_then(|&i| glyph.layers.get(i));
            interpolates(layer) && first.is_some_and(|l| interpolates(l) && l.info.attrs.axis_rules == layer.info.attrs.axis_rules)
        });
        match found.and_then(|i| groups.get_mut(i)) {
            Some(g) => g.push(li),
            None => groups.push(vec![li]),
        }
    }
    for group in groups {
        fit_group(font, glyph, gi, &group, changes, report);
    }
}

/// The corner or attachment `hint` places: its kind, its glyph and `origin` as stored (the index of
/// the host shape in the layer's shapes, and the node in file order, a closed path's start node last).
pub fn hint_origin(hint: &Hint) -> Option<(&'static str, &str, usize, usize)> {
    let (kind, name) = used_glyph(hint)?;
    let origin = hint.value.as_dict()?.get("origin").and_then(numbers)?;
    let index = |v: &f64| (v.is_finite() && *v >= 0.0 && v.fract() == 0.0 && *v <= f64::from(u32::MAX)).then_some(*v as usize);
    Some((kind, name, index(origin.first()?)?, index(origin.get(1)?)?))
}

/// [`insert_all`] for the layers of `glyph` (number `gi`) that interpolate with one another.
fn fit_group(font: &Font, glyph: &Glyph, gi: usize, group: &[usize], changes: &mut Vec<(usize, usize, Vec<Shape>)>, report: &mut AttachOutlines) {
    let label = |l: &Layer| l.info.name.clone().unwrap_or_else(|| l.id.clone());
    // Per layer and shape, a closed path's node count and start node.
    let closed: BTreeMap<usize, Vec<Option<(usize, usize)>>> = group
        .iter()
        .filter_map(|&li| {
            let of = |s: &Shape| if let Shape::Path(p) = s { p.closed.then(|| (p.nodes.len(), p.start())) } else { None };
            Some((li, glyph.layers.get(li)?.shapes.iter().map(of).collect()))
        })
        .collect();
    // What a hint of layer `li` holds and where: on a closed path the place counted from the start
    // node, which is the same on every layer, wherever each lists that node.
    let shared = |li: usize, h: &Hint| {
        let (kind, name) = used_glyph(h)?;
        let mut origin = h.value.as_dict()?.get("origin").and_then(numbers)?;
        for pair in origin.chunks_mut(2) {
            if let [shape, node] = pair
                && let Some(Some((len, start))) = closed.get(&li).and_then(|shapes| shapes.get(*shape as usize))
                && (0.0..*len as f64).contains(&*node)
            {
                *node = ((*node as usize + len - start) % len) as f64;
            }
        }
        Some((kind, name.to_string(), format!("{origin:?}")))
    };
    let place = |key: &Shared| (key.0, key.2.clone());
    // Where a layer holds several of a kind, the glyph's name tells which of them is left out.
    let mut crowded = BTreeSet::new();
    for (li, layer) in group.iter().filter_map(|&li| Some((li, glyph.layers.get(li)?))) {
        let mut seen = BTreeSet::new();
        for key in layer.info.hints.iter().filter_map(|h| shared(li, h)) {
            if !seen.insert(place(&key)) {
                crowded.insert(place(&key));
            }
        }
    }
    let reported = report.failed.len();
    let mut left_out: BTreeSet<Shared> = BTreeSet::new();
    // A glyph that does not exist draws nothing. What another layer holds in its place, a glyph this
    // layer does not hold there, goes with it.
    let mut existing: BTreeMap<(&'static str, String), BTreeSet<Shared>> = BTreeMap::new();
    for (li, layer) in group.iter().filter_map(|&li| Some((li, glyph.layers.get(li)?))) {
        for key in layer.info.hints.iter().filter_map(|h| shared(li, h)) {
            if font.glyph(&key.1).is_some() {
                existing.entry(place(&key)).or_default().insert(key);
            }
        }
    }
    for (li, layer) in group.iter().filter_map(|&li| Some((li, glyph.layers.get(li)?))) {
        let held: BTreeSet<Shared> = layer.info.hints.iter().filter_map(|h| shared(li, h)).collect();
        // Whether each place of a missing glyph has a counterpart, so that a place is searched once.
        let mut places: BTreeMap<(&'static str, String), bool> = BTreeMap::new();
        for (i, hint) in layer.info.hints.iter().enumerate() {
            let Some(key) = shared(li, hint).filter(|key| font.glyph(&key.1).is_none()) else { continue };
            let counterpart = *places.entry(place(&key)).or_insert_with_key(|at| {
                let others: Vec<&Shared> = existing.get(at).into_iter().flatten().filter(|k| !held.contains(*k)).collect();
                left_out.extend(others.iter().map(|k| (*k).clone()));
                !others.is_empty()
            });
            if counterpart {
                report.failed.push(format!(
                    "glyph `{}` layer `{}`: {} `{}` (hint {i}): there is no such glyph; what the layers that interpolate with this one hold in its place is left out too",
                    glyph.name,
                    label(layer),
                    key.0,
                    key.1
                ));
                left_out.insert(key);
            }
        }
    }
    for _ in 0..MAX_MASTER_ROUNDS {
        let mut fitted = Vec::new();
        let mut found: Vec<String> = Vec::new();
        let mut kinds: Vec<&'static str> = Vec::new();
        let mut notes: Vec<String> = Vec::new();
        let mut missing = 0;
        let before = left_out.len();
        // The masters may use different glyphs at one place.
        let bare: BTreeSet<(&'static str, String)> = left_out.iter().map(place).filter(|p| !crowded.contains(p)).collect();
        for &li in group {
            let Some(layer) = glyph.layers.get(li) else { continue };
            // The layer without what is left out, and where each of its hints sits in the layer.
            let stays = |h: &Hint| shared(li, h).is_none_or(|key| !left_out.contains(&key) && !bare.contains(&place(&key)));
            let (positions, hints): (Vec<usize>, Vec<&Hint>) = layer.info.hints.iter().enumerate().filter(|(_, h)| stays(h)).unzip();
            let mut trimmed = layer.clone();
            trimmed.info.hints = hints.into_iter().cloned().collect();
            match fit_layer(font, &trimmed) {
                Ok(Some(fit)) => {
                    for (i, (kind, name)) in trimmed.info.hints.iter().enumerate().filter_map(|(i, h)| Some((i, used_glyph(h)?))) {
                        if font.glyph(name).is_none() {
                            missing += 1;
                        } else if !fit.failed.iter().chain(&fit.repeated).any(|f| f.hint == i) {
                            kinds.push(kind);
                        }
                    }
                    for f in fit.repeated {
                        let f = Unfitted { hint: positions.get(f.hint).copied().unwrap_or(f.hint), ..f };
                        notes.push(format!("glyph `{}` layer `{}`: {f}, so it is not drawn", glyph.name, label(layer)));
                    }
                    for f in fit.failed {
                        left_out.extend(trimmed.info.hints.get(f.hint).and_then(|h| shared(li, h)));
                        let f = Unfitted { hint: positions.get(f.hint).copied().unwrap_or(f.hint), ..f };
                        found.push(format!(
                            "glyph `{}` layer `{}`: {f}; it is left out of every layer that interpolates with this one",
                            glyph.name,
                            label(layer)
                        ));
                    }
                    fitted.push((gi, li, fit.shapes));
                }
                // Everything it had is left out: its hints go all the same.
                Ok(None) if trimmed.info.hints.len() < layer.info.hints.len() => {
                    missing += trimmed.info.hints.iter().filter_map(used_glyph).filter(|(_, name)| font.glyph(name).is_none()).count();
                    fitted.push((gi, li, trimmed.shapes));
                }
                Ok(None) => {}
                Err(e) => {
                    report.failed.push(format!(
                        "glyph `{}` layer `{}`: nothing was fitted on the glyph's masters, so their paths were written without attachments: {e}",
                        glyph.name,
                        label(layer)
                    ));
                    return;
                }
            }
        }
        found.retain(|m| !report.failed.iter().skip(reported).any(|r| r == m));
        report.failed.append(&mut found);
        // Every failure is now left out of every layer, unless this round found a new one.
        if left_out.len() == before {
            changes.append(&mut fitted);
            for kind in kinds {
                *report.fitted.entry(kind).or_default() += 1;
            }
            report.missing += missing;
            report.notes.append(&mut notes);
            return;
        }
    }
    report.failed.push(format!("glyph `{}`: leaving attachments out keeps making others fail, so none was fitted", glyph.name));
}

/// Why one fit stopped: this attachment cannot be fitted, or the layer passes a limit.
enum Stop {
    One(String),
    Layer(String),
}

impl From<String> for Stop {
    fn from(message: String) -> Self {
        Stop::One(message)
    }
}

impl From<&str> for Stop {
    fn from(message: &str) -> Self {
        Stop::One(message.to_string())
    }
}

/// The name a hint gives, for messages.
fn hint_name(hint: &Hint) -> String {
    hint.value.as_dict().and_then(|d| d.get("name")).and_then(Value::as_str).unwrap_or("").to_string()
}

// ── Node numbering ──────────────────────────────────────────────────────────────────────────────

/// The model's index of file-order node `node`: on a closed path the file's start node is last.
fn to_model(closed: bool, len: usize, node: usize) -> usize {
    if closed && len > 0 { (node + 1) % len } else { node }
}

/// The file-order index of the model's node `node`.
fn to_file(closed: bool, len: usize, node: usize) -> usize {
    if closed && len > 0 { (node + len - 1) % len } else { node }
}

/// Where the nodes of one path went when attachments were fitted into it, in the model's order.
struct PathMap {
    closed: bool,
    old_len: usize,
    new_len: usize,
    new_of_old: Vec<Option<usize>>,
}

impl PathMap {
    /// The new file-order index of old file-order node `node`; `None` when it is gone.
    fn file(&self, node: usize) -> Option<usize> {
        if node >= self.old_len {
            return None;
        }
        let new = (*self.new_of_old.get(to_model(self.closed, self.old_len, node))?)?;
        Some(to_file(self.closed, self.new_len, new))
    }
}

/// `hint` with its `origin` node indices moved by `maps`, kept as spelled; hints of other kinds,
/// and nodes that are gone, stay as they are.
fn remap_hint(hint: &Hint, maps: &[Option<PathMap>]) -> Hint {
    if !matches!(hint.kind(), Some(CORNER_HINT | CAP_HINT | SEGMENT_HINT | BRUSH_HINT)) {
        return hint.clone();
    }
    let mut out = hint.clone();
    let Value::Dict(d) = &mut out.value else { return out };
    let Some(origin) = d.get_mut("origin") else { return out };
    let Some(mut nums) = numbers(origin) else { return out };
    let mut changed = false;
    for pair in [0usize, 2] {
        let (Some(&shape), Some(&node)) = (nums.get(pair), nums.get(pair + 1)) else { continue };
        let index = |v: f64| (v.is_finite() && v >= 0.0 && v.fract() == 0.0 && v <= f64::from(u32::MAX)).then_some(v as usize);
        let (Some(shape), Some(node)) = (index(shape), index(node)) else { continue };
        let Some(Some(map)) = maps.get(shape) else { continue };
        if let (Some(new), Some(slot)) = (map.file(node), nums.get_mut(pair + 1)) {
            *slot = new as f64;
            changed = true;
        }
    }
    if !changed {
        return out;
    }
    match origin {
        Value::String(s) => {
            let parts: Vec<String> = nums.iter().map(|v| format!("{v}")).collect();
            *s = Str::new(format!("{{{}}}", parts.join(", ")));
        }
        Value::Array(a) => a.items = nums.iter().map(|&v| Value::Number(Number::int(v as i64))).collect(),
        _ => {}
    }
    out
}

// ── Cap fitting ─────────────────────────────────────────────────────────────────────────────────

/// A cap glyph's layer for one master, as the fitting reads it.
struct CapGlyph {
    /// The first path, open.
    path: Path,
    /// The other paths, added to the layer.
    others: Vec<Path>,
    /// The point that lands on the first host node: `node1`, else `origin`, else (0, 0).
    reference: Point,
    /// The angle of the `node1` to `node2` line, 0 for an origin-only cap.
    angle: f64,
    /// What Fit sizes to the stem: the `node1` to `node2` distance, or [`own_width`].
    width: f64,
}

impl CapGlyph {
    fn new(glyph: &Glyph, master: &str) -> Result<Self, String> {
        let layer = glyph.layer(master).ok_or_else(|| format!("the cap glyph has no layer for master `{master}`"))?;
        let anchor = |name: &str| layer.anchors.iter().rfind(|a| a.name == name).map(|a| Point::new(a.x, a.y));
        let mut paths = layer.shapes.iter().filter_map(|s| if let Shape::Path(p) = s { Some(p.resolved().into_owned()) } else { None });
        let path = paths.next().ok_or("the cap glyph has no paths")?;
        if path.closed {
            return Err("the cap glyph's first path is closed; a cap is drawn with an open path".into());
        }
        if path.nodes.len() < 2 || !path.nodes.first().is_some_and(Node::on_curve) || !path.nodes.last().is_some_and(Node::on_curve) {
            return Err("the cap glyph's first path needs two on-curve end nodes".into());
        }
        let (reference, angle, width) = match (anchor("node1"), anchor("node2")) {
            (Some(n1), Some(n2)) => {
                let v = n2 - n1;
                (n1, v.y.atan2(v.x), v.hypot())
            }
            _ => (anchor("origin").unwrap_or(Point::ZERO), 0.0, own_width(&path, layer.width)),
        };
        if !(in_range(reference.x) && in_range(reference.y) && width.is_finite() && angle.is_finite()) {
            return Err("the cap glyph's anchors or width are not numbers".into());
        }
        Ok(Self { path, others: paths.collect(), reference, angle, width })
    }
}

/// The width of a cap without `node1` and `node2`, along the x axis Fit scales: from one end of
/// its path to the other; when the ends lie over each other the width of the drawn path, and the
/// advance width when the path has none.
fn own_width(path: &Path, advance: f64) -> f64 {
    let usable = |w: &f64| w.is_finite() && w.abs() > MIN_STEM;
    let ends = path.nodes.first().zip(path.nodes.last()).map(|(a, b)| b.x - a.x).filter(usable);
    ends.or_else(|| path.to_bez().ok().map(|b| b.bounding_box().width()).filter(usable)).unwrap_or(advance)
}

/// The two ends of a stem end, and from each the direction of its side into the stem.
struct StemEnd {
    p1: Point,
    p2: Point,
    before: Option<Vec2>,
    after: Option<Vec2>,
}

impl StemEnd {
    /// The end between the nodes `a` and `b` of `path`, moved along the stem by `place`.
    fn new(path: &Path, (a, p1): (usize, Point), (b, p2): (usize, Point), place: f64) -> Result<Self, String> {
        if place == 0.0 {
            let before = neighbour(&path.nodes, path.closed, a, false, p1).map(|p| p - p1);
            let after = neighbour(&path.nodes, path.closed, b, true, p2).map(|p| p - p2);
            return Ok(Self { p1, p2, before, after });
        }
        let moved = |node: usize, forward: bool| side(path, node, forward).map(|s| slide(&s, place)).transpose();
        let (before, after) = (moved(a, false)?, moved(b, true)?);
        // The other end of an open path has no side: it goes along with the end that has one.
        let along = |from: Point, own: Option<(Point, Vec2)>, other: Option<(Point, Vec2)>, at: Point| {
            own.map(|(p, _)| p).or_else(|| other.map(|(p, _)| from + (p - at)))
        };
        // A lone segment has no stem: out is on the right of it, as at the end of a stem that runs counter-clockwise.
        let v = p2 - p1;
        let out = if v.hypot() > MIN_STEM { Vec2::new(v.y, -v.x) * (place / v.hypot()) } else { Vec2::ZERO };
        Ok(Self {
            p1: along(p1, before, after, p2).unwrap_or(p1 + out),
            p2: along(p2, after, before, p1).unwrap_or(p2 + out),
            before: before.map(|(_, into)| into),
            after: after.map(|(_, into)| into),
        })
    }
}

/// The segment of `path` beside the on-curve node `node`, after (`forward`) or before it, measured from that node;
/// `None` when there is none or it has no length.
fn side(path: &Path, node: usize, forward: bool) -> Option<HostCurve> {
    let len = path.nodes.len();
    let mut points = vec![path.nodes.get(node)?.point()];
    let mut i = node;
    for _ in 1..len {
        i = match (forward, path.closed) {
            (true, true) => (i + 1) % len,
            (true, false) => i + 1,
            (false, true) => (i + len - 1) % len,
            (false, false) => i.checked_sub(1)?,
        };
        let next = path.nodes.get(i)?;
        points.push(next.point());
        if next.on_curve() {
            // The node that ends the segment says what kind it is.
            let end = path.nodes.get(if forward { i } else { node })?;
            return HostCurve::new(&points, end.kind == NodeKind::Curve).ok();
        }
    }
    None
}

/// The point `place` out of the stem from the start of its side `side`, or into it along the side when negative, and the
/// direction into the stem there.
fn slide(side: &HostCurve, place: f64) -> Result<(Point, Vec2), String> {
    if place > 0.0 {
        let (end, into) = side.at(0.0);
        return Ok((end - into * place, into));
    }
    if -place >= side.length {
        return Err(format!("its place, {} units into the stem, lies past the end of a side that is {:.0} units long", -place, side.length));
    }
    Ok(side.at(-place / side.length))
}

/// The transform that places the cap on the stem end `end`.
fn cap_transform(cap: &CapGlyph, hint: &CapHint, end: &StemEnd) -> Result<Affine, String> {
    let &StemEnd { p1, p2, before, after } = end;
    let stem = p2 - p1;
    let distance = stem.hypot();
    if !distance.is_finite() || distance <= MIN_STEM {
        return Err("the stem end between the cap's two nodes has zero length".into());
    }
    let sx = if hint.fit {
        if !cap.width.is_finite() || cap.width.abs() <= MIN_STEM {
            return Err("the cap glyph has no width to fit: its node1 and node2 anchors coincide, or its path and its advance width have none".into());
        }
        distance / cap.width.abs()
    } else {
        hint.scale.x
    };
    let scale = Vec2::new(sx, hint.scale.y);
    check_scale(scale).map_err(|m| format!("{m} (the cap glyph is too narrow for the stem)"))?;
    let along = stem.y.atan2(stem.x);
    let quarter = std::f64::consts::FRAC_PI_2;
    // The cap's y axis lies along the side. Where the path runs clockwise the side lies on the
    // other hand of the stem end, so the axis points away from it and x still runs to `p2`.
    let onto = |side: Vec2| {
        let turn = side.atan2() - quarter;
        let toward = turn.cos() * stem.x + turn.sin() * stem.y;
        if toward < 0.0 { turn + 2.0 * quarter } else { turn }
    };
    let turn = match hint.alignment {
        CornerAlignment::Both => along,
        CornerAlignment::Left => before.map_or(along, onto),
        CornerAlignment::Right => after.map_or(along, onto),
        CornerAlignment::Unaligned | CornerAlignment::Unused => 0.0,
    };
    Ok(Affine::translate(p1.to_vec2())
        * Affine::rotate(turn)
        * Affine::scale_non_uniform(scale.x, scale.y)
        * Affine::rotate(-cap.angle)
        * Affine::translate(-cap.reference.to_vec2()))
}

/// Rounds half up, as the corner fitting does.
fn ot_round(v: f64) -> f64 {
    (v + 0.5).floor()
}

/// `node`, one of another glyph, moved by `affine` and rounded to whole units.
fn place(affine: Affine, node: &Node) -> Node {
    let p = affine * node.point();
    let mut out = node.clone().anew();
    (out.x, out.y) = (ot_round(p.x), ot_round(p.y));
    out
}

/// A new node at `p`, rounded.
fn new_node(p: Point, kind: NodeKind) -> Node {
    Node::new(ot_round(p.x), ot_round(p.y), kind)
}

/// The first node position after (`forward`) or before node `from` that differs from `at`.
fn neighbour(nodes: &[Node], closed: bool, from: usize, forward: bool, at: Point) -> Option<Point> {
    let len = nodes.len();
    let mut i = from;
    for _ in 1..len {
        i = match (forward, closed) {
            (true, true) => (i + 1) % len,
            (true, false) if i + 1 < len => i + 1,
            (false, true) => (i + len - 1) % len,
            (false, false) if i > 0 => i - 1,
            _ => return None,
        };
        let p = nodes.get(i)?.point();
        if p != at {
            return Some(p);
        }
    }
    None
}

/// The off-curve points of the segment through `pts` (start, off-curves, end) cut at its point
/// nearest `to`, keeping the part from the start, with its end moved to `to`.
fn cut_keep_start(pts: &[Point], to: Point) -> Vec<Point> {
    let shifted = |mut offs: Vec<Point>, end: Point| {
        if let Some(last) = offs.last_mut() {
            *last += to - end;
        }
        offs
    };
    match *pts {
        [_, _] => Vec::new(),
        [p0, p1, p2] => {
            let q = QuadBez::new(p0, p1, p2);
            let s = q.subsegment(0.0..q.nearest(to, 1e-6).t);
            shifted(vec![s.p1], s.p2)
        }
        [p0, p1, p2, p3] => {
            let c = CubicBez::new(p0, p1, p2, p3);
            let s = c.subsegment(0.0..c.nearest(to, 1e-6).t);
            shifted(vec![s.p1, s.p2], s.p3)
        }
        // A quadratic spline with several off-curve nodes keeps them; only its end moves.
        _ => {
            let end = pts.last().copied().unwrap_or(to);
            shifted(pts.get(1..pts.len().saturating_sub(1)).unwrap_or_default().to_vec(), end)
        }
    }
}

/// As [`cut_keep_start`], keeping the part up to the end, with its start moved to `to`.
fn cut_keep_end(pts: &[Point], to: Point) -> Vec<Point> {
    let reversed: Vec<Point> = pts.iter().rev().copied().collect();
    let mut offs = cut_keep_start(&reversed, to);
    offs.reverse();
    offs
}

/// The positions of `nodes`.
fn points(nodes: &[(Node, Option<usize>)]) -> Vec<Point> {
    nodes.iter().map(|(n, _)| n.point()).collect()
}

/// New off-curve nodes at `points`, rounded.
fn offs(points: Vec<Point>) -> impl Iterator<Item = (Node, Option<usize>)> {
    points.into_iter().map(|p| (new_node(p, NodeKind::OffCurve), None))
}

/// Fits one cap into `path` on its model-order nodes `pair` (original numbering, found through
/// `ids`, which follow the nodes). Returns the cap glyph's other paths, placed.
fn fit_cap_into(
    path: &mut Path,
    ids: &mut Vec<Option<usize>>,
    cap: &CapGlyph,
    hint: &CapHint,
    pair: (usize, usize),
    work: &mut usize,
    note: Option<&mut Placed>,
) -> Result<Vec<Path>, Stop> {
    let len = path.nodes.len();
    let a = ids.iter().position(|i| *i == Some(pair.0)).ok_or("the cap's first node is no longer on the path")?;
    let b = if path.closed { (a + 1) % len } else { a + 1 };
    if b >= len {
        return Err("the cap's first node ends the open path; a cap needs the node after it".into());
    }
    if b == a || ids.get(b).copied().flatten() != Some(pair.1) {
        return Err("the cap's two nodes are not neighbors on the path (or another cap sits on them)".into());
    }
    let (Some(n1), Some(n2)) = (path.nodes.get(a), path.nodes.get(b)) else {
        return Err("the cap's nodes are not on the path".into());
    };
    if !n1.on_curve() || !n2.on_curve() {
        return Err("a cap sits on two on-curve nodes".into());
    }
    let (p1, p2) = (n1.point(), n2.point());
    let affine = cap_transform(cap, hint, &StemEnd::new(path, (a, p1), (b, p2), hint.place)?)?;
    let placed: Vec<Node> = cap.path.nodes.iter().map(|n| place(affine, n)).collect();
    let (Some(start), Some(end)) = (placed.first().cloned(), placed.last().cloned()) else { return Err("the cap glyph's path is empty".into()) };
    let middle = placed.get(1..placed.len() - 1).unwrap_or_default();
    let added = placed.len();
    let others: usize = cap.others.iter().map(|p| p.nodes.len()).sum();
    charge(work, len.saturating_add(added.saturating_add(others).saturating_mul(ADDED_NODE_COST))).map_err(Stop::Layer)?;
    if len.saturating_add(added) > MAX_OUTLINE_ELEMENTS {
        return Err(Stop::Layer(format!("the path with its caps has more than {MAX_OUTLINE_ELEMENTS} nodes")));
    }
    let (s, e) = (start.point(), end.point());
    let first_kind = n1.kind;
    let (first_id, second_id) = (n1.id, n2.id);
    let mut nodes: Vec<(Node, Option<usize>)> = path.nodes.drain(..).zip(ids.drain(..)).collect();
    let mut out: Vec<(Node, Option<usize>)> = Vec::with_capacity(len + added);
    let cap_start = |kind: NodeKind| (Node { kind, id: first_id, ..start.clone() }, Some(pair.0));
    let cap_end = (Node { id: second_id, ..end.clone() }, Some(pair.1));
    let on = |k: &usize, nodes: &[(Node, Option<usize>)]| nodes.get(*k).is_some_and(|(n, _)| n.on_curve());
    if path.closed {
        let start_id = nodes.first().and_then(|(_, id)| *id);
        nodes.rotate_left(b);
        // The second node is first now and the first node last.
        let last = len - 1;
        let j = (1..len).find(|k| on(k, &nodes)).unwrap_or(last);
        let p = (0..last).rev().find(|k| on(k, &nodes)).unwrap_or(0);
        if j >= last || p < j {
            return Err("a cap on a closed path needs at least three on-curve nodes".into());
        }
        let outgoing = cut_keep_end(&points(nodes.get(0..=j).unwrap_or_default()), e);
        let incoming = cut_keep_start(&points(nodes.get(p..=last).unwrap_or_default()), s);
        out.push(cap_end);
        out.extend(offs(outgoing));
        out.extend(nodes.get(j..=p).unwrap_or_default().iter().cloned());
        out.extend(offs(incoming));
        out.push(cap_start(first_kind));
        out.extend(middle.iter().cloned().map(|n| (n, None)));
        if let Some(at) = start_id.and_then(|id| out.iter().position(|(_, i)| *i == Some(id))) {
            out.rotate_left(at);
        }
    } else {
        let p = (0..a).rev().find(|k| on(k, &nodes));
        let j = (b + 1..len).find(|k| on(k, &nodes));
        if (p.is_none() && a > 0) || (j.is_none() && b + 1 < len) {
            return Err("the open path starts or ends with an off-curve node".into());
        }
        match p {
            Some(p) => {
                out.extend(nodes.get(..=p).unwrap_or_default().iter().cloned());
                out.extend(offs(cut_keep_start(&points(nodes.get(p..=a).unwrap_or_default()), s)));
                out.push(cap_start(first_kind));
            }
            None => out.push(cap_start(NodeKind::Line)),
        }
        out.extend(middle.iter().cloned().map(|n| (n, None)));
        out.push(cap_end);
        if let Some(j) = j {
            out.extend(offs(cut_keep_end(&points(nodes.get(b..=j).unwrap_or_default()), e)));
            out.extend(nodes.get(j..).unwrap_or_default().iter().cloned());
        }
    }
    if !out.iter().all(|(n, _)| in_range(n.x) && in_range(n.y)) {
        return Err("the fitted cap is not a number or lies beyond the coordinate limit".into());
    }
    (path.nodes, *ids) = out.into_iter().unzip();
    let mut others = Vec::with_capacity(cap.others.len());
    for other in &cap.others {
        let mut placed = other.clone();
        placed.nodes = other.nodes.iter().map(|n| place(affine, n)).collect();
        if !placed.nodes.iter().all(|n| in_range(n.x) && in_range(n.y)) {
            return Err("a path of the cap glyph lies beyond the coordinate limit".into());
        }
        others.push(placed);
    }
    if let Some(note) = note {
        let closed = cap.others.iter().zip(&others).flat_map(|(drawn, copy)| drawn.nodes.iter().zip(&copy.nodes));
        note.note(affine, cap.path.nodes.iter().zip(&placed).chain(closed));
    }
    Ok(others)
}

// ── Segment components and brushes ──────────────────────────────────────────────────────────────

/// A segment or brush glyph's layer for one master, as the bending reads it.
struct StrokeGlyph {
    /// A segment glyph's open path, or a brush glyph's closed path.
    path: Path,
    /// The `start` anchor, the unit direction to the `end` anchor, and their distance.
    start: Point,
    dir: Vec2,
    length: f64,
}

impl StrokeGlyph {
    fn new(glyph: &Glyph, master: &str, brush: bool) -> Result<Self, String> {
        let noun = if brush { "brush" } else { "segment" };
        let layer = glyph.layer(master).ok_or_else(|| format!("the {noun} glyph has no layer for master `{master}`"))?;
        let anchor = |name: &str| layer.anchors.iter().rfind(|a| a.name == name).map(|a| Point::new(a.x, a.y));
        let paths: Vec<&Path> = layer.shapes.iter().filter_map(|s| if let Shape::Path(p) = s { Some(p) } else { None }).collect();
        // A brush is its first closed path; a segment component its first path.
        let drawn = if brush { paths.iter().find(|p| p.closed).or_else(|| paths.first()) } else { paths.first() };
        let path = *drawn.ok_or_else(|| format!("the {noun} glyph has no paths"))?;
        if path.nodes.len() > MAX_OUTLINE_ELEMENTS {
            return Err(format!("the {noun} glyph's path has {} nodes, more than {MAX_OUTLINE_ELEMENTS}", path.nodes.len()));
        }
        if !path.nodes.iter().all(|n| in_range(n.x) && in_range(n.y)) {
            return Err(format!("the {noun} glyph's path is not a number or lies beyond the coordinate limit"));
        }
        let (start, end) = if brush {
            if !path.closed {
                return Err("the brush glyph has no closed path; a brush is drawn with one".into());
            }
            (anchor("start").unwrap_or(Point::ZERO), anchor("end").unwrap_or(Point::new(layer.width, 0.0)))
        } else {
            if path.closed {
                return Err("the segment glyph's first path is closed; a segment component is drawn with one open path".into());
            }
            let (Some(first), Some(last)) = (path.nodes.first(), path.nodes.last()) else {
                return Err("the segment glyph's path needs two on-curve end nodes".into());
            };
            if path.nodes.len() < 2 || !first.on_curve() || !last.on_curve() {
                return Err("the segment glyph's path needs two on-curve end nodes".into());
            }
            (anchor("start").unwrap_or(first.point()), anchor("end").unwrap_or(last.point()))
        };
        if !(in_range(start.x) && in_range(start.y) && in_range(end.x) && in_range(end.y)) {
            return Err(format!("the {noun} glyph's start or end anchor is not a number or lies beyond the coordinate limit"));
        }
        let axis = end - start;
        let length = axis.hypot();
        if !length.is_finite() || length <= MIN_STEM {
            return Err(format!("the {noun} glyph's start and end lie on one point: it has zero length"));
        }
        Ok(Self { path: path.resolved().into_owned(), start, dir: axis * (1.0 / length), length })
    }

    /// `p` as (distance along the start-to-end line from start, distance to its left).
    fn frame(&self, p: Point) -> (f64, f64) {
        let v = p - self.start;
        (v.dot(self.dir), self.dir.cross(v))
    }
}

/// One curve piece of a host segment.
#[derive(Clone, Copy, Debug)]
enum HostPiece {
    Line(Point, Point),
    Quad(Point, Point, Point),
    Cubic(Point, Point, Point, Point),
}

impl HostPiece {
    fn eval(self, t: f64) -> Point {
        match self {
            HostPiece::Line(a, b) => a.lerp(b, t),
            HostPiece::Quad(a, b, c) => a.lerp(b, t).lerp(b.lerp(c, t), t),
            HostPiece::Cubic(a, b, c, d) => {
                let (ab, bc, cd) = (a.lerp(b, t), b.lerp(c, t), c.lerp(d, t));
                ab.lerp(bc, t).lerp(bc.lerp(cd, t), t)
            }
        }
    }

    fn deriv(self, t: f64) -> Vec2 {
        let mt = 1.0 - t;
        match self {
            HostPiece::Line(a, b) => b - a,
            HostPiece::Quad(a, b, c) => ((b - a) * mt + (c - b) * t) * 2.0,
            HostPiece::Cubic(a, b, c, d) => ((b - a) * (mt * mt) + (c - b) * (2.0 * mt * t) + (d - c) * (t * t)) * 3.0,
        }
    }
}

/// A host segment measured by arc length.
struct HostCurve {
    pieces: Vec<HostPiece>,
    /// (piece, parameter in it, arc length from the segment's start), from (0, 0, 0) on.
    samples: Vec<(usize, f64, f64)>,
    length: f64,
}

impl HostCurve {
    /// The segment through `pts` (start node, off-curve nodes, end node); `cubic` when its end
    /// node ends a cubic segment. Two off-curve nodes of a cubic segment make a cubic; other
    /// off-curve runs make a quadratic spline with implied on-curve points between them.
    fn new(pts: &[Point], cubic: bool) -> Result<Self, String> {
        let pieces = match *pts {
            [a, b] => vec![HostPiece::Line(a, b)],
            [a, b, c] => vec![HostPiece::Quad(a, b, c)],
            [a, b, c, d] if cubic => vec![HostPiece::Cubic(a, b, c, d)],
            _ => {
                let (Some(&first), Some(&last)) = (pts.first(), pts.last()) else { return Err("the host segment has no nodes".into()) };
                let offs = pts.get(1..pts.len().saturating_sub(1)).unwrap_or_default();
                let mut out = Vec::with_capacity(offs.len());
                let mut from = first;
                for (k, &o) in offs.iter().enumerate() {
                    let to = offs.get(k + 1).map_or(last, |&next| o.midpoint(next));
                    out.push(HostPiece::Quad(from, o, to));
                    from = to;
                }
                out
            }
        };
        let per = (MAX_ARC_SAMPLES / pieces.len().max(1)).clamp(1, SAMPLES_PER_PIECE);
        let mut samples = Vec::with_capacity(pieces.len().saturating_mul(per).saturating_add(1));
        samples.push((0, 0.0, 0.0));
        let mut length = 0.0;
        let mut prev = pieces.first().map_or(Point::ZERO, |p| p.eval(0.0));
        for (i, piece) in pieces.iter().enumerate() {
            for k in 1..=per {
                let t = k as f64 / per as f64;
                let p = piece.eval(t);
                length += (p - prev).hypot();
                prev = p;
                samples.push((i, t, length));
            }
        }
        if !length.is_finite() || length <= MIN_STEM {
            return Err("the host segment has zero length".into());
        }
        Ok(Self { pieces, samples, length })
    }

    /// The point at fraction `f` (0 to 1) of the arc length and the unit tangent there.
    fn at(&self, f: f64) -> (Point, Vec2) {
        let s = f.clamp(0.0, 1.0) * self.length;
        let k = self.samples.partition_point(|(_, _, l)| *l < s).max(1);
        let (Some(&lo), Some(&hi)) = (self.samples.get(k - 1), self.samples.get(k).or(self.samples.last())) else {
            return (Point::ZERO, Vec2::new(1.0, 0.0));
        };
        // A sample that ends the previous piece is where the next one starts.
        let t0 = if lo.0 == hi.0 { lo.1 } else { 0.0 };
        let span = hi.2 - lo.2;
        let w = if span > 0.0 { ((s - lo.2) / span).clamp(0.0, 1.0) } else { 0.0 };
        let t = t0 + (hi.1 - t0) * w;
        let Some(&piece) = self.pieces.get(hi.0) else { return (Point::ZERO, Vec2::new(1.0, 0.0)) };
        (piece.eval(t), self.tangent(piece, t))
    }

    /// The unit tangent of `piece` at `t`; where the derivative vanishes (a handle on its node),
    /// the direction a little further along, else the chord.
    fn tangent(&self, piece: HostPiece, t: f64) -> Vec2 {
        let nudged = if t < 0.5 { t + 1e-3 } else { t - 1e-3 };
        let chord = match (self.pieces.first(), self.pieces.last()) {
            (Some(a), Some(b)) => b.eval(1.0) - a.eval(0.0),
            _ => Vec2::new(1.0, 0.0),
        };
        let nudge = if t < 0.5 { piece.eval(nudged) - piece.eval(t) } else { piece.eval(t) - piece.eval(nudged) };
        for v in [piece.deriv(t), nudge, chord] {
            let h = v.hypot();
            if h.is_finite() && h > 1e-9 {
                return v * (1.0 / h);
            }
        }
        Vec2::new(1.0, 0.0)
    }
}

/// The part of a host segment that a shape is drawn along, as fractions of its length.
#[derive(Clone, Copy)]
struct Span {
    from: f64,
    to: f64,
}

impl Span {
    const WHOLE: Self = Self { from: 0.0, to: 1.0 };

    /// Part `k` of `count` equal ones; each ends on the very number the next one starts with.
    fn part(k: usize, count: usize) -> Self {
        let count = count.max(1) as f64;
        Self { from: k as f64 / count, to: (k as f64 + 1.0) / count }
    }

    /// The fraction of the host's length at the fraction `f` of the part.
    fn at(self, f: f64) -> f64 {
        if f >= 1.0 { self.to } else { self.from + (self.to - self.from) * f }
    }
}

/// Where the bending puts glyph point `p` on the part `span` of `host`. Outside the start-to-end span a
/// brush's point moves rigidly with the host's direction at that end of the part (`rigid`); a segment
/// glyph's keeps scaling.
fn bend(host: &HostCurve, glyph: &StrokeGlyph, p: Point, rigid: bool, span: Span) -> Point {
    let (u, d) = glyph.frame(p);
    let left = |t: Vec2| Vec2::new(-t.y, t.x);
    let scale = host.length * (span.to - span.from) / glyph.length;
    if u < 0.0 {
        let (a, t) = host.at(span.from);
        let along = if rigid { u } else { u * scale };
        return a + t * along + left(t) * d;
    }
    if u > glyph.length {
        let (b, t) = host.at(span.to);
        let along = if rigid { u - glyph.length } else { (u - glyph.length) * scale };
        return b + t * along + left(t) * d;
    }
    let (c, t) = host.at(span.at(u / glyph.length));
    c + left(t) * d
}

/// The affine that draws `glyph` along the chord of the part `span` of `host`: what [`bend`] does between the anchors on a
/// straight one.
fn along_chord(host: &HostCurve, glyph: &StrokeGlyph, span: Span) -> Affine {
    let (from, to) = (host.at(span.from).0, host.at(span.to).0);
    let chord = to - from;
    Affine::translate(from.to_vec2())
        * Affine::rotate(chord.atan2())
        * Affine::scale_non_uniform(chord.hypot() / glyph.length, 1.0)
        * Affine::rotate(-glyph.dir.atan2())
        * Affine::translate(-glyph.start.to_vec2())
}

/// The model index of the on-curve node before `node` on the path, if a segment ends at `node`.
fn segment_start(nodes: &[Node], closed: bool, node: usize) -> Option<usize> {
    let len = nodes.len();
    let mut i = node;
    for _ in 1..len {
        i = if closed { (i + len - 1) % len } else { i.checked_sub(1)? };
        if nodes.get(i).is_some_and(Node::on_curve) {
            return Some(i);
        }
    }
    None
}

/// The host segment that ends at the node whose original model index is `end`: its start and
/// end positions in `path` now, and the curve.
fn host_segment(path: &Path, ids: &[Option<usize>], end: usize, noun: &str) -> Result<(usize, usize, HostCurve), String> {
    let len = path.nodes.len();
    let b = ids.iter().position(|i| *i == Some(end)).ok_or_else(|| format!("the {noun}'s node is no longer on the path"))?;
    let end_node = path.nodes.get(b).ok_or_else(|| format!("the {noun}'s node is not on the path"))?;
    if !end_node.on_curve() {
        return Err(format!("a {noun} sits on the on-curve node that ends a segment; this node is off-curve"));
    }
    let a = segment_start(&path.nodes, path.closed, b).ok_or_else(|| format!("no segment ends at the {noun}'s node: it starts the open path"))?;
    if a == b {
        return Err("the path has one on-curve node, so its only segment has zero length".into());
    }
    let count = if b > a { b - a + 1 } else { len - a + b + 1 };
    let pts: Vec<Point> = (0..count).filter_map(|k| path.nodes.get((a + k) % len).map(Node::point)).collect();
    Ok((a, b, HostCurve::new(&pts, end_node.kind == NodeKind::Curve)?))
}

/// Adds the cost of `nodes` node moves to `work`; refuses past [`MAX_ATTACH_WORK`].
fn charge(work: &mut usize, nodes: usize) -> Result<(), String> {
    *work = work.saturating_add(nodes);
    if *work > MAX_ATTACH_WORK {
        return Err("the layer's caps, segment components and brushes would take too much work to fit".into());
    }
    Ok(())
}

/// `node` moved to `p` and rounded; refused beyond the coordinate limit.
fn moved(node: &Node, p: Point) -> Result<Node, String> {
    let mut out = node.clone().anew();
    (out.x, out.y) = (ot_round(p.x), ot_round(p.y));
    if !(in_range(out.x) && in_range(out.y)) {
        return Err("the bent outline is not a number or lies beyond the coordinate limit".into());
    }
    Ok(out)
}

/// Replaces the segment of `path` that ends at original model node `end` (found through `ids`,
/// which follow the nodes) with the segment glyph's path, bent along it. The glyph's end nodes
/// take the places of the segment's end nodes, which keep their kind on the start side and
/// take the glyph's on the end side.
fn fit_segment_into(
    path: &mut Path,
    ids: &mut Vec<Option<usize>>,
    glyph: &StrokeGlyph,
    end: usize,
    work: &mut usize,
    note: Option<&mut Placed>,
) -> Result<(), Stop> {
    let (a, b, host) = host_segment(path, ids, end, "segment component")?;
    let len = path.nodes.len();
    let added = glyph.path.nodes.len();
    charge(work, len.saturating_add(added.saturating_mul(ADDED_NODE_COST))).map_err(Stop::Layer)?;
    let removed = if b > a { b - a + 1 } else { len - a + b + 1 };
    if (len - removed).saturating_add(added) > MAX_OUTLINE_ELEMENTS {
        return Err(Stop::Layer(format!("the path with its segment components has more than {MAX_OUTLINE_ELEMENTS} nodes")));
    }
    let mut bent = Vec::with_capacity(added);
    for n in &glyph.path.nodes {
        bent.push(moved(n, bend(&host, glyph, n.point(), false, Span::WHOLE))?);
    }
    if let Some(note) = note {
        note.note(along_chord(&host, glyph, Span::WHOLE), glyph.path.nodes.iter().zip(&bent));
    }
    let (Some(first), Some(last)) = (bent.first(), bent.last()) else { return Err("the segment glyph's path is empty".into()) };
    let (Some(start_node), Some(end_node)) = (path.nodes.get(a), path.nodes.get(b)) else {
        return Err("the segment's nodes are not on the path".into());
    };
    let start = Node { x: first.x, y: first.y, ..start_node.clone() };
    let finish = Node { x: last.x, y: last.y, kind: last.kind, ..end_node.clone() };
    let middle = bent.get(1..added.saturating_sub(1)).unwrap_or_default();
    let mut nodes: Vec<(Node, Option<usize>)> = path.nodes.drain(..).zip(ids.drain(..)).collect();
    // Rotate so the segment starts at index 0 and ends at `to`.
    nodes.rotate_left(a);
    let to = (b + len - a) % len;
    let (Some(&(_, a_id)), Some(&(_, b_id))) = (nodes.first(), nodes.get(to)) else { return Err("the segment's nodes are not on the path".into()) };
    let mut out: Vec<(Node, Option<usize>)> = Vec::with_capacity(len - removed + added);
    out.push((start, a_id));
    out.extend(middle.iter().cloned().map(|n| (n, None)));
    out.push((finish, b_id));
    out.extend(nodes.get(to + 1..).unwrap_or_default().iter().cloned());
    // Back to the path's own start. A segment that wraps past the start of a closed path held
    // it: its end node starts the path again when it was the start, else the first bent node.
    let count = out.len();
    if a > b {
        let at = if b == 0 { 1 + middle.len() } else { 1 };
        out.rotate_left(at.min(count));
    } else {
        out.rotate_right(a.min(count));
    }
    (path.nodes, *ids) = out.into_iter().unzip();
    Ok(())
}

/// The brush's closed outline drawn along the segment of `path` that ends at original model node
/// `end`, as many times one after the other as `copies` says; the path itself does not change.
/// `note` gets the place of the first copy.
fn brush_paths(
    path: &Path,
    ids: &[Option<usize>],
    glyph: &StrokeGlyph,
    (end, copies): (usize, usize),
    work: &mut usize,
    note: Option<&mut Placed>,
) -> Result<Vec<Path>, Stop> {
    let copies = copies.clamp(1, MAX_BRUSH_COPIES);
    let (_, _, host) = host_segment(path, ids, end, "brush")?;
    let count = glyph.path.nodes.len();
    charge(work, count.saturating_mul(copies).saturating_mul(ADDED_NODE_COST)).map_err(Stop::Layer)?;
    let mut out = Vec::with_capacity(copies);
    for k in 0..copies {
        let mut nodes = Vec::with_capacity(count);
        for n in &glyph.path.nodes {
            nodes.push(moved(n, bend(&host, glyph, n.point(), true, Span::part(k, copies)))?);
        }
        let mut copy = glyph.path.clone();
        copy.nodes = nodes;
        out.push(copy);
    }
    if let (Some(note), Some(first)) = (note, out.first()) {
        note.note(along_chord(&host, glyph, Span::part(0, copies)), glyph.path.nodes.iter().zip(&first.nodes));
    }
    Ok(out)
}

#[cfg(test)]
#[path = "attach_tests.rs"]
mod tests;
