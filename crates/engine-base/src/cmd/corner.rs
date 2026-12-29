//! Part of `cmd::corner`: what more than one area uses of it.

use std::collections::{BTreeMap, HashMap, HashSet};

use glyphcraft_geom::{Point, Segment, Vec2};
use glyphcraft_model::corner::{self, CornerAlignment, CornerHint, CornerTarget, MAX_CORNER_SCALE, corner_layer};
use glyphcraft_model::plist::{Dict, Value as Plist};
use glyphcraft_model::{Font, Hint, Layer, LayerSide, MAX_LAYER_HINTS, MAX_NAME_LEN, Shape};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::node::{Plan, with_matched};
use super::*;
use crate::params::{Params, Targets};

/// What a corner glyph's name starts with.
pub const CORNER_PREFIX: &str = "_corner.";

/// The `format` value of copied corners on the clipboard.
pub const CORNERS_FORMAT: &str = "glyphcraft-corners";
/// The clipboard version this build writes, and the newest it reads.
const CORNERS_VERSION: u32 = 1;
/// Largest clipboard text of copied corners, in bytes.
const MAX_CORNERS_TEXT: usize = 1 << 20;
pub const NO_LISTS: &str = "addresses corners with `corners` and takes no target lists";

// ── Parameters ──────────────────────────────────────────────────────────────────────────────────

/// Refuses `name` unless it is a corner glyph of `font` other than `host`.
pub fn check_corner_glyph(p: &Params, font: &Font, name: &str, host: &str) -> Result<()> {
    if name.len() <= CORNER_PREFIX.len() || !name.starts_with(CORNER_PREFIX) || name.len() > MAX_NAME_LEN {
        return Err(p.bad(format!("`{name}` is not a corner glyph: a corner glyph's name starts with {CORNER_PREFIX}")));
    }
    if font.glyph(name).is_none() {
        return Err(p.bad(format!("there is no glyph `{name}`")));
    }
    if name == host {
        return Err(p.bad(format!("a corner of `{name}` cannot be attached to `{name}` itself")));
    }
    Ok(())
}

/// The target object, refused on the background and with target lists other than `points`
/// (and `points` too unless `points_allowed`); `why` says what the command takes instead.
pub fn foreground_targets(p: &Params, points_allowed: bool, why: &str) -> Result<Targets> {
    let t = Targets::parse(p)?;
    if t.side != LayerSide::Foreground {
        return Err(p.bad("corner components sit on the foreground only"));
    }
    let others = !(t.segments.is_empty() && t.shapes.is_empty() && t.anchors.is_empty() && t.guides.is_empty() && t.annotations.is_empty());
    if others || (!points_allowed && !t.points.is_empty()) {
        return Err(p.bad(why));
    }
    Ok(t)
}

/// `corners`: hint indices, at least one, each once.
pub fn corner_list(p: &Params) -> Result<Vec<usize>> {
    let list = p.array("corners")?;
    if list.is_empty() {
        return Err(p.bad("`corners` must not be empty"));
    }
    if list.len() > MAX_LAYER_HINTS {
        return Err(p.bad(format!("`corners` names {} corners; a layer holds at most {MAX_LAYER_HINTS} hints", list.len())));
    }
    let mut out = Vec::new();
    for v in list {
        let i = v.as_u64().and_then(|i| usize::try_from(i).ok()).ok_or_else(|| p.bad(format!("`corners` must hold hint indices, found {v}")))?;
        if !out.contains(&i) {
            out.push(i);
        }
    }
    Ok(out)
}

/// The alignment a mode name stands for; `unused` (stored as 3) only when `stored` allows it.
pub fn parse_mode(p: &Params, mode: &str, stored: bool) -> Result<CornerAlignment> {
    match mode {
        "left" => Ok(CornerAlignment::Left),
        "right" => Ok(CornerAlignment::Right),
        "both" => Ok(CornerAlignment::Both),
        "none" => Ok(CornerAlignment::Unaligned),
        "unused" if stored => Ok(CornerAlignment::Unused),
        other => Err(p.bad(format!("`mode` must be left, right, both or none, got \"{other}\""))),
    }
}

pub(super) fn mode_name(a: CornerAlignment) -> &'static str {
    match a {
        CornerAlignment::Left => "left",
        CornerAlignment::Right => "right",
        CornerAlignment::Both => "both",
        CornerAlignment::Unaligned => "none",
        CornerAlignment::Unused => "unused",
    }
}

/// Refuses a scale factor of 0, or one that is not a number or beyond the model's limit.
pub fn check_factor(p: &Params, key: &str, f: f64) -> Result<()> {
    if !f.is_finite() || f == 0.0 || f.abs() > MAX_CORNER_SCALE {
        return Err(p.bad(format!("`{key}` must not be 0 and lie within ±{} percent, got {}", MAX_CORNER_SCALE * 100.0, f * 100.0)));
    }
    Ok(())
}

// ── Where a corner sits ─────────────────────────────────────────────────────────────────────────

/// A node index in the hint's numbering: on a closed path the model's node `m` is the file's
/// node `m - 1`, the start node last.
pub fn file_index(closed: bool, len: usize, node: usize) -> usize {
    if !closed {
        return node;
    }
    node.checked_add(len.saturating_sub(1)).and_then(|v| v.checked_rem(len)).unwrap_or(node)
}

/// The model's index of the file's node `node`: [`file_index`] the other way round.
fn model_index(closed: bool, len: usize, node: usize) -> usize {
    if !closed {
        return node;
    }
    node.checked_add(1).and_then(|v| v.checked_rem(len)).unwrap_or(node)
}

/// The segments of each path of the layer that the call needs, built once.
#[derive(Default)]
pub struct PathSegments {
    by_shape: BTreeMap<usize, Vec<Segment>>,
}

impl PathSegments {
    pub fn of(&mut self, layer: &Layer, shape: usize) -> &[Segment] {
        self.by_shape.entry(shape).or_insert_with(|| match layer.shapes.get(shape) {
            Some(Shape::Path(path)) => path.segments(),
            _ => Vec::new(),
        })
    }
}

/// The target of a corner on node `node` (model order) of path `shape`.
pub fn node_target(p: &Params, layer: &Layer, segments: &mut PathSegments, shape: usize, node: usize) -> Result<CornerTarget> {
    let what = format!("`points`: [{shape}, {node}]");
    let path = match layer.shapes.get(shape) {
        Some(Shape::Path(path)) => path,
        Some(_) => return Err(p.bad(format!("{what}: shape {shape} is not a path"))),
        None => {
            return Err(p.bad(format!(
                "{what} does not resolve: the layer has {} {shapes}",
                layer.shapes.len(),
                shapes = glyphcraft_model::noun(layer.shapes.len(), "shape", "shapes")
            )));
        }
    };
    match path.nodes.get(node) {
        None => {
            return Err(p.bad(format!(
                "{what} does not resolve: path {shape} has {} {nodes}",
                path.nodes.len(),
                nodes = glyphcraft_model::noun(path.nodes.len(), "node", "nodes")
            )));
        }
        Some(n) if !n.on_curve() => return Err(p.bad(format!("{what} is an off-curve node; a corner sits on an on-curve node"))),
        Some(_) => {}
    }
    let (closed, len) = (path.closed, path.nodes.len());
    let segs = segments.of(layer, shape);
    if !(segs.iter().any(|s| s.end == node) && segs.iter().any(|s| s.start == node)) {
        return Err(p.bad(format!("{what} ends an open path; a corner needs a segment on each side of its node")));
    }
    Ok(CornerTarget::Node { shape, node: file_index(closed, len, node) })
}

/// Puts `corner` on its target: in place of a corner already there, else after the layer's
/// hints. `targets` mirrors the hints' corner targets. Returns the hint index and whether a
/// corner was replaced.
pub fn put(p: &Params, hints: &mut Vec<Hint>, targets: &mut Vec<Option<CornerTarget>>, corner: &CornerHint) -> Result<(usize, bool)> {
    if let Some(i) = targets.iter().position(|t| t.is_some_and(|t| same_place(t, corner.target)))
        && let Some(slot) = hints.get_mut(i)
    {
        slot.say(corner.to_hint());
        return Ok((i, true));
    }
    if hints.len() >= MAX_LAYER_HINTS {
        return Err(p.bad(format!("the layer already holds {MAX_LAYER_HINTS} hints, the most allowed")));
    }
    hints.push(corner.to_hint());
    targets.push(Some(corner.target));
    Ok((hints.len() - 1, false))
}

/// Whether two targets are one node or one crossing: a stored crossing may name its two segments in
/// either order.
fn same_place(a: CornerTarget, b: CornerTarget) -> bool {
    let ordered = |t: CornerTarget| match t {
        CornerTarget::Intersection { shape, node, other_shape, other_node } if (other_shape, other_node) < (shape, node) => {
            CornerTarget::Intersection { shape: other_shape, node: other_node, other_shape: shape, other_node: node }
        }
        t => t,
    };
    ordered(a) == ordered(b)
}

/// The corner target of each hint, `None` for other hints and for corners that cannot be read.
pub fn corner_targets(hints: &[Hint]) -> Vec<Option<CornerTarget>> {
    hints.iter().map(|h| corner::corner_hint(h).ok().flatten().map(|c| c.target)).collect()
}

/// Why the corners of the layer cannot be fitted, if they cannot.
pub fn fit_warning(font: &Font, glyph: &str, layer: &str) -> Option<String> {
    let l = font.glyph(glyph)?.layers.iter().find(|l| l.id == layer)?;
    corner::insert_corners(font, l).err().map(|e| e.to_string())
}

/// The selection a command returns: the layer and the corners.
fn selection(p: &Params, t: &Targets, layer: &str, corners: &[usize]) -> Value {
    let mut v = Targets::new(p.command(), t.glyph.clone(), Some(layer.to_string())).to_json();
    if let Some(o) = v.as_object_mut() {
        o.insert("corners".into(), json!(corners));
    }
    v
}

/// The common part of a result: glyph, layer, corners, warning and selection.
pub fn result(s: &Session, p: &Params, t: &Targets, layer: &str, corners: &[usize]) -> Result<Value> {
    let mut out = json!({ "glyph": t.glyph, "layer": layer, "corners": corners, "selection": selection(p, t, layer, corners) });
    if let Some(w) = fit_warning(s.font()?, &t.glyph, layer)
        && let Some(o) = out.as_object_mut()
    {
        o.insert("warning".into(), json!(w));
    }
    Ok(out)
}

// ── How a corner turns ──────────────────────────────────────────────────────────────────────────

/// Refuses a change that makes a corner too large for its place, `before` and `after` as [`corner::overreaching`] gives them.
pub fn refuse_overreach(p: &Params, before: &[(usize, usize)], after: &[(usize, usize)]) -> Result<()> {
    match after.iter().find(|node| !before.contains(node)) {
        Some((shape, node)) => Err(p.bad(format!(
            "the corner is too large for the stem at node [{shape}, {node}]: it would reach past the end of a side and spoil the outline, so the corner stays as it is"
        ))),
        None => Ok(()),
    }
}

/// Whether the level one of the two strokes at `node` begins there: the one nearer to level, where that is plain. `None` for two
/// steep strokes and for two that run much the same way.
pub fn level_edge_leaves(segments: &[Segment], node: usize) -> Option<bool> {
    /// How far along a stroke its direction is read.
    const NEAR: f64 = 0.01;
    /// The level one is at most this many degrees from level, and the other one at least [`APART`] more.
    const LEVEL: f64 = 45.0;
    const APART: f64 = 20.0;
    let level = |s: Option<&Segment>, end: f64, near: f64| {
        let s = s?;
        let d = s.eval(near)? - s.eval(end)?;
        (d.hypot() > 0.0).then(|| d.y.abs().atan2(d.x.abs()).to_degrees())
    };
    let arrives = level(segments.iter().find(|s| s.end == node), 1.0, 1.0 - NEAR)?;
    let leaves = level(segments.iter().find(|s| s.start == node), 0.0, NEAR)?;
    (arrives.min(leaves) <= LEVEL && (arrives - leaves).abs() >= APART).then_some(leaves < arrives)
}

/// The alignment of a shape at a corner whose level edge begins there (`leaves`) or ends there: it turns with that edge.
pub fn alignment(leaves: bool) -> CornerAlignment {
    if leaves { CornerAlignment::Left } else { CornerAlignment::Right }
}

/// The alignment of a corner or cap whose sides trade places.
pub fn swapped(alignment: CornerAlignment) -> CornerAlignment {
    match alignment {
        CornerAlignment::Left => CornerAlignment::Right,
        CornerAlignment::Right => CornerAlignment::Left,
        other => other,
    }
}

/// Whether the corner glyph `name` is drawn for the right foot of a stem: its path begins on the level edge and ends on the
/// stem. Where its ends stand equally high, the model's own rule for a path that faces right decides.
pub fn drawn_for_right(font: &Font, name: &str, master: &str) -> bool {
    size_of(font, name, master).is_some_and(|s| s.for_right)
}

/// How a corner glyph is drawn in one master, about its origin.
#[derive(Clone, Copy)]
pub struct Size {
    /// How far it reaches along the stem and along the level edge.
    pub side: f64,
    pub edge: f64,
    pub for_right: bool,
}

pub fn size_of(font: &Font, name: &str, master: &str) -> Option<Size> {
    let layer = corner_layer(font.glyph(name)?, master)?;
    let path = layer.shapes.iter().find_map(|s| if let Shape::Path(p) = s { Some(p) } else { None })?;
    let origin = layer.anchors.iter().find(|a| a.name == "origin").map_or(Point::ZERO, |a| Point::new(a.x, a.y));
    let (first, second, last) = (path.nodes.first()?, path.nodes.get(1)?, path.nodes.last()?);
    let (start, end) = (first.point() - origin, last.point() - origin);
    let (high, low) = (start.y.abs(), end.y.abs());
    let for_right = if high == low { second.x > first.x } else { high < low };
    let (stem, level) = if for_right { (end, start) } else { (start, end) };
    Some(Size { side: stem.y.abs(), edge: level.x.abs(), for_right })
}

// ── The stored dictionary ───────────────────────────────────────────────────────────────────────

/// Sets `key` to `value`, or removes it for `None`. A new key goes where alphabetical order puts
/// it, as the reference's files order a hint's keys.
pub fn set_entry(d: &mut Dict, key: &str, value: Option<Plist>) {
    let at = d.entries.iter().position(|(k, _)| k.as_str() == key);
    match (at, value) {
        (Some(_), Some(v)) => d.insert(key, v),
        (Some(i), None) => {
            d.remove_at(i);
        }
        (None, Some(v)) => {
            let i = d.entries.iter().position(|(k, _)| k.as_str() > key).unwrap_or(d.entries.len());
            d.insert_at(i, key, v);
        }
        (None, None) => {}
    }
}

// ── Copy and paste ──────────────────────────────────────────────────────────────────────────────

/// Copied corners as clipboard text.
#[derive(Serialize, Deserialize)]
struct Clip {
    format: String,
    version: u32,
    corners: Vec<ClipCorner>,
}

/// One copied corner: what it draws, without the node it sat on.
#[derive(Serialize, Deserialize)]
struct ClipCorner {
    name: String,
    /// Horizontal and vertical scale as factors.
    scale: [f64; 2],
    alignment: String,
    /// Whether the level edge began at the node it sat on ([`level_edge_leaves`]), which says how it stood.
    #[serde(default, rename = "levelEdgeLeaves", skip_serializing_if = "Option::is_none")]
    leaves: Option<bool>,
}

/// A copied corner, checked.
struct Copied {
    corner: CornerHint,
    leaves: Option<bool>,
}

impl Copied {
    /// The corner on a node of `target` whose level edge begins there (`to` is true), ends there, or is not plain: it stands to its
    /// stroke there as it stood where it was copied, so a serif from a left foot is mirrored on a right one. A corner whose own
    /// place says nothing is turned as `cornerComponent.add` with `mirrored: "auto"` turns it. `for_right` is [`drawn_for_right`]
    /// for the master.
    fn on(&self, target: CornerTarget, to: Option<bool>, for_right: bool) -> std::result::Result<CornerHint, &'static str> {
        let mut corner = CornerHint { target, ..self.corner.clone() };
        let Some(to) = to.filter(|to| self.leaves != Some(*to)) else { return Ok(corner) };
        if for_right && to {
            return Err("the shape is drawn for the other side and cannot be mirrored");
        }
        match self.leaves {
            Some(_) => corner.alignment = swapped(corner.alignment),
            None if matches!(corner.alignment, CornerAlignment::Left | CornerAlignment::Right) => corner.alignment = alignment(to),
            None => {}
        }
        // Mirrored where the level edge ends at the node.
        let flips = self.leaves.is_some() || (corner.scale.x < 0.0) == to;
        if flips && !for_right {
            corner.scale.x = -corner.scale.x;
        }
        Ok(corner)
    }
}

#[derive(Deserialize)]
struct Header {
    format: Option<String>,
}

/// The copied-corners text in `json` or `text`, if either holds some.
fn corners_text<'a>(p: &Params<'a>) -> Result<Option<&'a str>> {
    for key in ["json", "text"] {
        if let Some(text) = p.opt_str(key)?
            && holds_corners(text)
        {
            return Ok(Some(text));
        }
    }
    Ok(None)
}

/// The corners of clipboard text, checked: pasted text is untrusted.
fn decode(p: &Params, text: &str) -> Result<Vec<Copied>> {
    if text.len() > MAX_CORNERS_TEXT {
        return Err(p.bad(format!("the copied corners are {} bytes; the limit is {MAX_CORNERS_TEXT}", text.len())));
    }
    let clip: Clip = serde_json::from_str(text).map_err(|e| p.bad(format!("the copied corners cannot be read: {e}")))?;
    if clip.version > CORNERS_VERSION {
        return Err(p.bad(format!("the copied corners have version {}; this version reads up to {CORNERS_VERSION}", clip.version)));
    }
    if clip.corners.is_empty() || clip.corners.len() > MAX_LAYER_HINTS {
        return Err(p.bad(format!("the clipboard must hold 1 to {MAX_LAYER_HINTS} corners, it holds {}", clip.corners.len())));
    }
    let mut out = Vec::new();
    for c in clip.corners {
        let [x, y] = c.scale;
        check_factor(p, "scale", x)?;
        check_factor(p, "scale", y)?;
        let mut corner = CornerHint::new(c.name, 0, 0);
        corner.scale = Vec2::new(x, y);
        corner.alignment = parse_mode(p, &c.alignment, true)?;
        out.push(Copied { corner, leaves: c.leaves });
    }
    Ok(out)
}

/// `edit.copy` with `corners`: the listed corner components as clipboard text, without their
/// nodes.
pub fn copy_corners(s: &Session, p: &Params) -> Result<Value> {
    let t = foreground_targets(p, false, NO_LISTS)?;
    let corners = corner_list(p)?;
    let r = t.resolve(s.font()?)?;
    let hints = &r.layer.info.hints;
    let mut segments = PathSegments::default();
    let mut clip = Clip { format: CORNERS_FORMAT.into(), version: CORNERS_VERSION, corners: Vec::new() };
    for &i in &corners {
        let hint = hints.get(i).ok_or_else(|| {
            p.bad(format!(
                "`corners`: {i} does not resolve: the layer has {} {hints}",
                hints.len(),
                hints = glyphcraft_model::noun(hints.len(), "hint", "hints")
            ))
        })?;
        let c = corner::corner_hint(hint)
            .map_err(|m| p.bad(format!("`corners`: hint {i}: {m}")))?
            .ok_or_else(|| p.bad(format!("`corners`: hint {i} is not a corner component")))?;
        let leaves = match c.target {
            CornerTarget::Node { shape, node } => match r.layer.shapes.get(shape) {
                Some(Shape::Path(path)) => level_edge_leaves(segments.of(r.layer, shape), model_index(path.closed, path.nodes.len(), node)),
                _ => None,
            },
            CornerTarget::Intersection { .. } => None,
        };
        clip.corners.push(ClipCorner { name: c.name, scale: [c.scale.x, c.scale.y], alignment: mode_name(c.alignment).into(), leaves });
    }
    let text = serde_json::to_string(&clip).map_err(|e| p.bad(e.to_string()))?;
    Ok(json!({ "json": text, "corners": clip.corners.len() }))
}

/// Whether `text`, clipboard text, holds copied corners.
pub fn holds_corners(text: &str) -> bool {
    text.trim_start().starts_with('{')
        && text.contains(CORNERS_FORMAT)
        && serde_json::from_str::<Header>(text).is_ok_and(|h| h.format.as_deref() == Some(CORNERS_FORMAT))
}

/// Puts `copied` onto the nodes `points` of the layer `t` names, turned to fit. `leaves` says of each node whether the level edge
/// begins there. One that would reach past the end of a side is refused, as when it is added. Returns the hint indices.
fn paste_on(p: &Params, font: &mut Font, t: &Targets, copied: &[Copied], points: &[(usize, usize)], leaves: &[Option<bool>]) -> Result<Vec<usize>> {
    let (before, for_right) = {
        let layer = t.resolve(font)?.layer;
        let mut for_right: HashMap<String, bool> = HashMap::new();
        for c in copied {
            if !for_right.contains_key(&c.corner.name) {
                for_right.insert(c.corner.name.clone(), drawn_for_right(font, &c.corner.name, &layer.master));
            }
        }
        (corner::overreaching(font, layer), for_right)
    };
    let corners = t.edit_layer(font, |l| {
        let mut segments = PathSegments::default();
        let mut targets = corner_targets(&l.info.hints);
        let mut corners = Vec::new();
        for (k, &(shape, node)) in points.iter().enumerate() {
            let target = node_target(p, l, &mut segments, shape, node)?;
            let Some(source) = copied.get(k).or(copied.first()) else { continue };
            let for_right = for_right.get(&source.corner.name).copied().unwrap_or(false);
            let corner =
                source.on(target, leaves.get(k).copied().flatten(), for_right).map_err(|why| p.bad(format!("`points`: [{shape}, {node}]: {why}")))?;
            let (i, _) = put(p, &mut l.info.hints, &mut targets, &corner)?;
            if !corners.contains(&i) {
                corners.push(i);
            }
        }
        Ok(corners)
    })?;
    refuse_overreach(p, &before, &corner::overreaching(font, t.resolve(font)?.layer))?;
    Ok(corners)
}

/// `edit.paste` of copied corners onto the nodes in `points`; `None` when the clipboard text
/// holds no corners. One copied corner goes onto every node; several go onto as many nodes, in
/// order, each turned to fit its node. Any other selection is refused. With `matchLayers` they also go onto the same nodes of the
/// layers that match.
pub fn paste_onto_nodes(s: &mut Session, p: &Params) -> Result<Option<Value>> {
    let Some(text) = corners_text(p)? else { return Ok(None) };
    let copied = decode(p, text)?;
    let mut t =
        foreground_targets(p, true, "the clipboard holds corner components: they paste onto nodes, given as `points`, and onto nothing else")?;
    let mut points = Vec::new();
    for &pt in &t.points {
        if !points.contains(&pt) {
            points.push(pt);
        }
    }
    if points.is_empty() {
        return Err(p.bad("the clipboard holds corner components: select the nodes to paste them onto (`points`)"));
    }
    if copied.len() > 1 && copied.len() != points.len() {
        return Err(p.bad(format!("the clipboard holds {} corner components; select one node for each, or copy one corner", copied.len())));
    }
    let font = s.font()?;
    let mut seen = HashSet::new();
    for c in &copied {
        if seen.insert(c.corner.name.as_str()) {
            check_corner_glyph(p, font, &c.corner.name, &t.glyph)?;
        }
    }
    let layer = t.layer_id(font)?;
    t.layer = Some(layer.clone());
    let plan = Plan::of(font, p, &t)?;
    // Settled on this layer and repeated on the others, as every choice of a matched edit is.
    let leaves: Vec<Option<bool>> = {
        let on = t.resolve(font)?.layer;
        let mut segments = PathSegments::default();
        points.iter().map(|&(shape, node)| level_edge_leaves(segments.of(on, shape), node)).collect()
    };
    let corners = s.edit("Paste", |font| {
        let corners = paste_on(p, font, &t, &copied, &points, &leaves)?;
        if let Some(plan) = &plan {
            plan.apply_targets(font, p, &t, |font, at| paste_on(p, font, at, &copied, &points, &leaves).map(|_| ()))?;
        }
        Ok(corners)
    })?;
    let mut out = result(s, p, &t, &layer, &corners)?;
    if let Some(o) = out.as_object_mut() {
        o.insert("pasted".into(), json!(points.len()));
        o.insert("flavour".into(), json!("corners"));
    }
    Ok(Some(with_matched(out, plan)))
}
