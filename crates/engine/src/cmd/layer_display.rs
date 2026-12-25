//! `layer.display`: what the canvas draws of one layer: the composite outline (strokes expanded, masks applied),
//! the outline Fill Preview fills, each component's outline and state, the crossings Extra Nodes marks, and the
//! metric lines, zones and vertical span the glyph's scope leaves; while Show Nodes is on, how it marks the nodes (start
//! nodes, open ends, duplicates, nodes on metrics, handle lines) and which components get a light fill. The window's
//! canvas model calls
//! [`display`] and the other functions here; the query returns the same data.

use std::collections::{HashMap, HashSet};

use glyphcraft_geom::{BezPath, NodeType};
use glyphcraft_model::attach::fit_layer;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::shown_metrics::{ShownMetric, shown_metrics};
use glyphcraft_model::{Font, Glyph, Layer, LayerSide, Master, MetricDef, Path, Shape, metric};
use serde_json::{Value, json};

use super::stroke::{CornerCache, OpenCorners, drawn_outline, drawn_shapes, format_version, mask_mode, stroke_style};
use super::*;
use crate::components::align::{AlignMode, aligned_components_with};
use crate::interp_cache::SessionInterpExt as _;
use crate::params::{Params, TargetKind, Targets};

/// Most glyphs the circular-reference check visits for one component.
const MAX_REFERENCE_VISITS: usize = 4096;
/// Most components resolved one by one; past this the layer's outline alone shows them.
pub const MAX_COMPONENTS: usize = 2000;
/// Most outline elements kept for one background or other layer.
const MAX_ELEMENTS: usize = 200_000;
/// The tools under which Fill Preview fills the edited glyph.
const FILLING_TOOLS: &[&str] = &["text", "hand", "zoom"];
/// Most coordinates in a `location`.
const MAX_LOCATION: usize = 64;
/// Most outline elements the light fills of one glyph's components cover; components past it show their outline
/// alone. The window fills every frame, in time proportional to this.
pub const MAX_FILLED_ELEMENTS: usize = 1500;
/// How close, in font units, a node must be to a metric line to count as on it. Coordinates are stored as typed, so
/// "on the line" means equal up to rounding noise.
const ON_LINE: f64 = 1e-6;
/// Shortest step, in font units, that gives a direction at a path's start or end.
const MIN_STEP: f64 = 1e-6;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "layer.display",
            "Describe Layer Display",
            [],
            None,
            "{glyph: name, layer?: id, side?: \"foreground\" | \"background\", location?: [axis coordinates], nodeMarks?: bool (default: whether Show Nodes is on, on the background In Background; false in text mode), extraNodes?: bool (default: whether Extra Nodes is on), metrics?: bool (default: whether Show Metrics is on), textMode?: bool (default false), tool?: tool id (the active tool), fillPreview?: bool (Fill Preview is filling the outline; default: it is on and `tool` is the Text, Hand or Zoom tool)} what the canvas draws of the layer, in font units; outlines are SVG path data → {glyph, layer, master, side, width, descender, ascender, lines: [{name, y}] (the metric lines the glyph shows), zones: [[bottom, top]] (both empty without `metrics`), outline (strokes expanded, masks applied, components resolved; the plain outline on the background), fill (the outline as Fill Preview fills it when open corners differ, else null), source (the paths as drawn when strokes or masks make the composite differ, else null), components: [{shape, base, state: \"aligned\" | \"horizontal\" | \"manual\" | \"placeholder\", placeholder: null | \"empty\" | \"missing\" | \"circular\", outline, box: null | [[x, y] × 4] (a placeholder's corners), filled: bool (drawn over a light fill)}], fillComponents: bool (components get a light fill: not on the background, in text mode or under Fill Preview; components fill in order while they fit in 1,500 outline elements), extraNodes: [[x, y]] (empty without `extraNodes`), atLocation: null | outline of the glyph interpolated at `location`, nodeMarks: null | {startNodes: [{node: [shape, node], dir: [dx, dy] | null}] (first on-curve node of each closed path, with the unit direction the path runs), openEnds: [{node: [shape, node], dir: [dx, dy], start: bool}] (both ends of each open path, dir along the path), duplicates: [[shape, node]] (an on-curve node at the same place as the next one), onMetric: [{node: [shape, node], kind: \"line\" | \"zone\"}], handleLines: [[shape, from, to]] (the lines drawn from handles: a cubic handle to its own node, a quadratic segment's control polygon), impliedNodes: [[x, y]], superSmooth: [{node: [shape, node], place: [x, y]}] (super-smooth nodes, which get a mark of their own where they are drawn, with the place where the outline passes them; one without such a place is an ordinary node and not listed)}, unfitted: [{hint: index | null, kind, glyph, message}] (the corners, caps, segment components and brushes the outline is drawn without; a null hint is a layer past a work or node limit, drawn with none; empty on the background)}",
            has_doc,
            layer_display
        )
        .targets(&[TargetKind::Layer]),
    ]
}

/// Why a component cannot be drawn from its base glyph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placeholder {
    /// The base glyph's layer has no outline.
    Empty,
    /// No glyph has the base glyph's name.
    Missing,
    /// The base glyph contains, directly or through nesting, the glyph the component is in.
    Circular,
}

/// How a component is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Aligned,
    /// Aligned horizontally only.
    Shiftable,
    Manual,
    Placeholder(Placeholder),
}

/// One component of the edited side.
#[derive(Clone, Debug, PartialEq)]
pub struct ComponentMark {
    /// Its index among the edited side's shapes.
    pub shape: usize,
    pub base: String,
    pub state: State,
    /// Its outline in the edited glyph's units; empty for a placeholder.
    pub outline: BezPath,
    /// A placeholder's box corners: bottom left, bottom right, top right, top left.
    pub placeholder: Option<[[f64; 2]; 4]>,
}

/// The data of one layer side as the canvas draws it.
#[derive(Clone, Debug)]
pub struct Display {
    pub descender: f64,
    pub ascender: f64,
    pub lines: Vec<(String, f64)>,
    /// Alignment zones as (bottom, top).
    pub zones: Vec<(f64, f64)>,
    pub outline: BezPath,
    pub fill: Option<BezPath>,
    pub source: Option<BezPath>,
    pub components: Vec<ComponentMark>,
    pub extra_nodes: Vec<[f64; 2]>,
}

/// The display data of `glyph`'s layer `full`, editing its `side`, with the metric lines and zones of `master`.
pub fn display(font: &Font, data: Option<&GlyphData>, glyph: &Glyph, full: &Layer, master: &Master, side: LayerSide) -> (Layer, Display) {
    let layer = glyphcraft_tools::side_view(full, side).into_owned();
    let (descender, ascender) = vertical_span(font, master);
    let hidden = data.map(|d| out_of_scope(font, d, glyph, &master.id)).unwrap_or_default();
    let (lines, zones) = metric_lines(font, data, master, glyph, &hidden);
    let plain = drawn_shapes(font, &layer.shapes, &layer.master).map(concat).unwrap_or_else(|_| resolved(font, &layer.shapes, &layer.master));
    let (outline, source) = if side == LayerSide::Background {
        (plain, None)
    } else {
        match drawn_outline(font, &layer) {
            // The source is the paths as drawn: strokes not expanded, masks not applied.
            Ok(parts) if styled(&layer, format_version(font)) => (concat(parts), Some(resolved(font, &layer.shapes, &layer.master))),
            Ok(parts) => (concat(parts), None),
            Err(_) => (plain, None),
        }
    };
    let corners = OpenCorners::of(font);
    let fill = match corners.fill(font, &glyph.name, &layer, &CornerCache::default()) {
        Ok(fill) => (fill != outline).then_some(fill),
        Err(_) => corners.filled(&layer.master, &glyph.name, &outline),
    };
    let modes: HashMap<usize, AlignMode> = aligned_components_with(font, data, &glyph.name, &layer).into_iter().collect();
    let components = layer
        .shapes
        .iter()
        .enumerate()
        .filter(|(_, s)| matches!(s, Shape::Component(_)))
        .take(MAX_COMPONENTS)
        .filter_map(|(i, _)| component_mark(font, &glyph.name, &layer, i, &modes))
        .collect();
    let extra_nodes = extra_nodes(&layer);
    (layer, Display { descender, ascender, lines, zones, outline, fill, source, components, extra_nodes })
}

fn concat(parts: Vec<BezPath>) -> BezPath {
    parts.into_iter().fold(BezPath::new(), |mut all, p| {
        all.extend(p.elements().iter().copied());
        all
    })
}

/// What the canvas fills for the foreground of `layer`: strokes expanded, masks applied, components resolved.
/// When the composite cannot be built, the shapes with components resolved.
pub fn canvas_outline(font: &Font, layer: &Layer) -> BezPath {
    drawn_outline(font, layer).map(concat).unwrap_or_else(|_| resolved(font, &layer.shapes, &layer.master))
}

/// The outline of `shapes` on `master`, components resolved. Shapes that cannot be resolved (a missing component
/// glyph, a cycle, bad coordinates) are left out.
pub fn resolved(font: &Font, shapes: &[Shape], master: &str) -> BezPath {
    let mut out = BezPath::new();
    for shape in shapes {
        let part = match shape {
            Shape::Path(p) => p.to_bez().ok(),
            Shape::Component(c) => font.component_outline(c, master).ok(),
            _ => None,
        };
        let Some(part) = part else { continue };
        if out.elements().len().saturating_add(part.elements().len()) > MAX_ELEMENTS {
            break;
        }
        out.extend(part);
    }
    out
}

/// Whether `layer` has a stroked path or a mask shape.
fn styled(layer: &Layer, version: u32) -> bool {
    layer.shapes.iter().any(|shape| match shape {
        Shape::Path(p) => mask_mode(&p.info.attrs, version).is_some() || !matches!(stroke_style(&p.info.attrs), Ok(None)),
        Shape::Component(c) => mask_mode(&c.info.attrs, version).is_some(),
        Shape::Image(_) | Shape::Raw(_) => false,
    })
}

/// Descender and ascender of a master, in font units.
pub fn vertical_span(font: &Font, master: &Master) -> (f64, f64) {
    let upm = f64::from(font.units_per_em);
    let ascender = font.metric_pos(master, metric::ASCENDER, upm * 0.8);
    let descender = font.metric_pos(master, metric::DESCENDER, -upm * 0.2);
    if ascender > descender { (descender, ascender) } else { (-upm * 0.2, upm * 0.8) }
}

/// Named metric lines and (bottom, top) zones.
type MetricLines = (Vec<(String, f64)>, Vec<(f64, f64)>);

/// The horizontal metric lines and alignment zones `master` shows for `glyph`
/// (`glyphcraft_model::shown_metrics`: per-script parameters applied, the script from `data` when the glyph stores
/// none), without the metrics at `hidden`. The zones
/// are read as `Font::alignment_zones` reads them: each shown metric's overshoot, then the master's own.
fn metric_lines(font: &Font, data: Option<&GlyphData>, master: &Master, glyph: &Glyph, hidden: &[usize]) -> MetricLines {
    let shown: Vec<ShownMetric> =
        shown_metrics(font, master, glyph, data).into_iter().filter(|m| m.index.is_none_or(|i| !hidden.contains(&i))).collect();
    let lines = shown.iter().filter(|m| m.y.is_finite()).map(|m| (m.name.clone().unwrap_or_else(|| m.kind.clone()), m.y)).collect();
    let zones = shown
        .iter()
        .filter(|m| m.over != 0.0)
        .map(|m| (m.y, m.over))
        .chain(master.zones.iter().map(|z| (z.pos, z.size)))
        .filter(|(pos, size)| pos.is_finite() && size.is_finite())
        .map(|(pos, size)| if size >= 0.0 { (pos, pos + size) } else { (pos + size, pos) })
        .collect();
    (lines, zones)
}

/// The indexes of the font's metrics whose glyph scope (`fontInfo.metrics.scopeHidesLine`) leaves out `glyph`. A
/// scope that does not read as a predicate shows its metric.
pub fn out_of_scope(font: &Font, data: &GlyphData, glyph: &Glyph, master: &str) -> Vec<usize> {
    if font.metrics.iter().all(|d| scope(d).is_none()) {
        return Vec::new();
    }
    let Ok(env) = glyphcraft_glyphquery::Env::new(font, data, Some(master)) else { return Vec::new() };
    font.metrics
        .iter()
        .enumerate()
        .filter(|(_, d)| {
            let Some(text) = scope(d) else { return false };
            let Ok(expr) = glyphcraft_glyphquery::parse_predicate(text) else { return false };
            !glyphcraft_glyphquery::guide_in_scope(Some(&expr), glyph, &env)
        })
        .map(|(i, _)| i)
        .collect()
}

fn scope(def: &MetricDef) -> Option<&str> {
    def.filter.as_deref().map(str::trim).filter(|t| !t.is_empty())
}

/// The state of the component at shape index `shape` of `glyph`'s `layer`; `None` when that shape is not a
/// component.
pub fn state(font: &Font, data: Option<&GlyphData>, glyph: &str, layer: &Layer, shape: usize) -> Option<State> {
    state_among(font, glyph, layer, shape, &aligned_components_with(font, data, glyph, layer).into_iter().collect())
}

/// [`state`] with the aligned components of the layer, which one lookup gives for all its shapes.
fn state_among(font: &Font, glyph: &str, layer: &Layer, shape: usize, modes: &HashMap<usize, AlignMode>) -> Option<State> {
    let Some(Shape::Component(c)) = layer.shapes.get(shape) else { return None };
    if font.glyph(&c.glyph).is_none() {
        return Some(State::Placeholder(Placeholder::Missing));
    }
    if reaches(font, &c.glyph, glyph, &layer.master) {
        return Some(State::Placeholder(Placeholder::Circular));
    }
    match font.component_outline(c, &layer.master) {
        Ok(outline) if outline.elements().is_empty() => return Some(State::Placeholder(Placeholder::Empty)),
        Ok(_) => {}
        // Any other failure (a cycle further down, an outline past the limits) is a bad reference.
        Err(_) => return Some(State::Placeholder(Placeholder::Circular)),
    }
    Some(match modes.get(&shape) {
        Some(AlignMode::Full) => State::Aligned,
        Some(AlignMode::Horizontal) => State::Shiftable,
        None => State::Manual,
    })
}

/// Whether `from`'s layer of `master`, through its components, contains `target` or loops.
fn reaches(font: &Font, from: &str, target: &str, master: &str) -> bool {
    let mut stack = vec![from.to_string()];
    let mut seen = HashSet::new();
    while let Some(name) = stack.pop() {
        if name == target || seen.len() >= MAX_REFERENCE_VISITS {
            return true;
        }
        if !seen.insert(name.clone()) {
            continue;
        }
        let Some(layer) = font.glyph(&name).and_then(|g| g.layer(master)) else { continue };
        for shape in &layer.shapes {
            if let Shape::Component(c) = shape {
                stack.push(c.glyph.clone());
            }
        }
    }
    false
}

fn component_mark(font: &Font, glyph: &str, layer: &Layer, shape: usize, modes: &HashMap<usize, AlignMode>) -> Option<ComponentMark> {
    let Some(Shape::Component(component)) = layer.shapes.get(shape) else { return None };
    let state = state_among(font, glyph, layer, shape, modes)?;
    let base = component.glyph.clone();
    if let State::Placeholder(_) = state {
        let placeholder = Some(glyphcraft_tools::placeholder_box(font, component, &layer.master).map(|p| [p.x, p.y]));
        return Some(ComponentMark { shape, base, state, outline: BezPath::new(), placeholder });
    }
    let outline = font.component_outline(component, &layer.master).ok()?;
    Some(ComponentMark { shape, base, state, outline, placeholder: None })
}

/// Where the paths of `layer` cross one another or themselves, away from their nodes: Extra Nodes.
pub fn extra_nodes(layer: &Layer) -> Vec<[f64; 2]> {
    glyphcraft_tools::extra_nodes::crossing_points(layer).into_iter().map(|p| [p.x, p.y]).collect()
}

fn state_name(s: State) -> (&'static str, Option<&'static str>) {
    match s {
        State::Aligned => ("aligned", None),
        State::Shiftable => ("horizontal", None),
        State::Manual => ("manual", None),
        State::Placeholder(Placeholder::Empty) => ("placeholder", Some("empty")),
        State::Placeholder(Placeholder::Missing) => ("placeholder", Some("missing")),
        State::Placeholder(Placeholder::Circular) => ("placeholder", Some("circular")),
    }
}

fn location_list(p: &Params) -> Result<Option<Vec<f64>>> {
    let Some(list) = p.opt_array("location")? else { return Ok(None) };
    if list.len() > MAX_LOCATION {
        return Err(p.bad(format!("`location` holds {} coordinates; at most {MAX_LOCATION}", list.len())));
    }
    list.iter()
        .map(|v| v.as_f64().filter(|x| x.is_finite()).ok_or_else(|| p.bad(format!("`location` must hold numbers, found {v}"))))
        .collect::<Result<Vec<_>>>()
        .map(Some)
}

fn layer_display(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("layer.display", v)?;
    let t = Targets::parse(&p)?;
    if t.has_lists() {
        return Err(p.bad("takes no target lists"));
    }
    let location = location_list(&p)?;
    let switches = *s.view_switches();
    let text_mode = p.bool_or("textMode", false)?;
    let nodes_shown = if t.side == LayerSide::Background { switches.nodes_in_background } else { switches.nodes };
    let want_marks = p.bool_or("nodeMarks", nodes_shown && !text_mode)?;
    let want_extra_nodes = p.bool_or("extraNodes", switches.extra_nodes)?;
    let want_metrics = p.bool_or("metrics", switches.metrics)?;
    let tool = p.opt_str("tool")?;
    if let Some(id) = tool
        && !glyphcraft_tools::tool::TOOLS.iter().any(|known| known.id == id)
    {
        return Err(p.bad(format!("no tool `{id}`; tool.list names them")));
    }
    let tool_fills = tool.is_some_and(|id| FILLING_TOOLS.contains(&id));
    let fill_preview = p.bool_or("fillPreview", switches.fill_preview && tool_fills)?;
    let data = s.glyph_data().ok();
    let font = s.font()?;
    let r = t.resolve(font)?;
    let (layer, d) = display(font, data.as_deref(), r.glyph, r.layer, r.master, t.side);
    let (glyph, layer_id, master) = (r.glyph.name.clone(), r.layer.id.clone(), r.master.id.clone());
    let fill_components = fills_components(t.side, text_mode, fill_preview);
    let filled = filled_components(&d.components, fill_components);
    let marks = want_marks.then(|| {
        let heights: Vec<f64> = d.lines.iter().map(|(_, y)| *y).collect();
        node_marks_json(&node_marks(&layer, &heights, &d.zones))
    });
    let unfitted = if t.side == LayerSide::Background { Vec::new() } else { unfitted(font, &layer) };
    let at_location = match location {
        Some(loc) => {
            let there = s.location_view(&loc, std::slice::from_ref(&glyph)).map_err(|e| e.refusing(|why| p.bad(format!("`location`: {why}"))))?;
            let id = there.masters.first().map(|m| m.id.clone()).ok_or_else(|| p.bad("`location` gave no layer"))?;
            there.outline(&glyph, &id).ok().map(|o| o.to_svg())
        }
        None => None,
    };
    let pt = |q: &[f64; 2]| json!([q[0], q[1]]);
    Ok(json!({
        "glyph": glyph,
        "layer": layer_id,
        "master": master,
        "side": if t.side == LayerSide::Background { "background" } else { "foreground" },
        "width": layer.width,
        "descender": d.descender,
        "ascender": d.ascender,
        "lines": d.lines.iter().filter(|_| want_metrics).map(|(name, y)| json!({"name": name, "y": y})).collect::<Vec<_>>(),
        "zones": d.zones.iter().filter(|_| want_metrics).map(|(b, t)| json!([b, t])).collect::<Vec<_>>(),
        "outline": d.outline.to_svg(),
        "fill": d.fill.as_ref().map(BezPath::to_svg),
        "source": d.source.as_ref().map(BezPath::to_svg),
        "components": d.components.iter().zip(&filled).map(|(c, filled)| {
            let (state, placeholder) = state_name(c.state);
            json!({
                "shape": c.shape,
                "base": c.base,
                "state": state,
                "placeholder": placeholder,
                "outline": c.outline.to_svg(),
                "box": c.placeholder.as_ref().map(|b| b.iter().map(pt).collect::<Vec<_>>()),
                "filled": filled,
            })
        }).collect::<Vec<_>>(),
        "fillComponents": fill_components,
        "extraNodes": d.extra_nodes.iter().filter(|_| want_extra_nodes).map(pt).collect::<Vec<_>>(),
        "atLocation": at_location,
        "nodeMarks": marks,
        "unfitted": unfitted,
    }))
}

/// The corners and attachments of `layer` that its outline is drawn without. A layer past a work
/// or node limit has none of them, which is one entry without a hint.
fn unfitted(font: &Font, layer: &Layer) -> Vec<Value> {
    match fit_layer(font, layer) {
        Ok(fit) => {
            fit.into_iter().flat_map(|f| f.failed).map(|f| json!({"hint": f.hint, "kind": f.kind, "glyph": f.glyph, "message": f.message})).collect()
        }
        Err(e) => vec![json!({"hint": null, "kind": null, "glyph": e.glyph, "message": e.message})],
    }
}

/// A node of the edited side: its path's shape index and its index in the path.
pub type NodeRef = (usize, usize);

/// Which metric a node sits on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnMetric {
    Line,
    Zone,
}

/// An end of an open path.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OpenEnd {
    pub node: NodeRef,
    /// The unit direction along the path at that end: away from the first node, into the last.
    pub dir: [f64; 2],
    pub start: bool,
}

/// How Show Nodes marks the nodes of a layer side (`docs/spec/03a` § 4), in font units.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NodeMarks {
    /// The first on-curve node of each closed path, with the unit direction the path runs from it.
    pub start_nodes: Vec<(NodeRef, Option<[f64; 2]>)>,
    pub open_ends: Vec<OpenEnd>,
    /// On-curve nodes at the same place as the next on-curve node (the last closes onto the first).
    pub duplicates: Vec<NodeRef>,
    pub on_metric: Vec<(NodeRef, OnMetric)>,
    /// The lines from handles, as (shape, from, to): a cubic handle to the node it belongs to, a quadratic segment's
    /// control polygon in order.
    pub handle_lines: Vec<(usize, usize, usize)>,
    pub implied: Vec<[f64; 2]>,
    /// The super-smooth nodes, which have a mark of their own where they are drawn, with the place where the outline passes them.
    /// One that has no such place ([`glyphcraft_model::super_smooth`]) is marked as the ordinary node it is drawn as.
    pub super_smooth: Vec<(NodeRef, [f64; 2])>,
}

/// The node marks of `layer`'s paths against the metric `lines` (heights) and `zones` (bottom, top).
pub fn node_marks(layer: &Layer, lines: &[f64], zones: &[(f64, f64)]) -> NodeMarks {
    let mut out = NodeMarks::default();
    for (shape, s) in layer.shapes.iter().enumerate() {
        let Shape::Path(path) = s else { continue };
        let on_curve: Vec<usize> = path.nodes.iter().enumerate().filter(|(_, n)| n.on_curve()).map(|(i, _)| i).collect();
        let first = on_curve.first().copied();
        let last = on_curve.last().copied();
        for &i in &on_curve {
            let Some(node) = path.nodes.get(i) else { continue };
            if !(node.x.is_finite() && node.y.is_finite()) {
                continue;
            }
            if lines.iter().any(|l| (node.y - l).abs() <= ON_LINE) {
                out.on_metric.push(((shape, i), OnMetric::Line));
            } else if zones.iter().any(|(lo, hi)| (*lo..=*hi).contains(&node.y)) {
                out.on_metric.push(((shape, i), OnMetric::Zone));
            }
        }
        if path.closed {
            if let Some(i) = first {
                out.start_nodes.push(((shape, i), direction_from(path, i, true)));
            }
        } else {
            if let Some(i) = first
                && let Some(dir) = direction_from(path, i, true)
            {
                out.open_ends.push(OpenEnd { node: (shape, i), dir, start: true });
            }
            if let Some(i) = last.filter(|l| Some(*l) != first)
                && let Some([x, y]) = direction_from(path, i, false)
            {
                out.open_ends.push(OpenEnd { node: (shape, i), dir: [-x + 0.0, -y + 0.0], start: false });
            }
        }
        let marked = path.nodes.iter().enumerate().filter(|(_, n)| n.is_super_smooth()).map(|(i, _)| i);
        out.super_smooth.extend(marked.filter_map(|i| path.effective_place(i).ok().map(|p| ((shape, i), [p.x, p.y]))));
        handle_lines(shape, path, &mut out.handle_lines);
        out.implied.extend(path.implied_nodes().into_iter().map(|(_, p)| [p.x, p.y]).filter(|p| p.iter().all(|v| v.is_finite())));
        out.duplicates.extend(duplicates(path, &on_curve).into_iter().map(|i| (shape, i)));
    }
    out
}

/// The unit direction from node `i` towards the next distinct point of its path (`forward`) or the previous one,
/// wrapping on closed paths.
fn direction_from(path: &Path, i: usize, forward: bool) -> Option<[f64; 2]> {
    let n = path.nodes.len();
    let from = path.nodes.get(i)?;
    for step in 1..n {
        let j = if forward {
            match i.checked_add(step)? {
                j if j < n => j,
                j if path.closed => j.checked_sub(n)?,
                _ => return None,
            }
        } else {
            match i.checked_sub(step) {
                Some(j) => j,
                None if path.closed => i.saturating_add(n).checked_sub(step)?,
                None => return None,
            }
        };
        let to = path.nodes.get(j)?;
        let (dx, dy) = (to.x - from.x, to.y - from.y);
        let length = dx.hypot(dy);
        if length.is_finite() && length > MIN_STEP {
            return Some([dx / length, dy / length]);
        }
    }
    None
}

/// The handle lines of one path, as (shape, from, to).
fn handle_lines(shape: usize, path: &Path, out: &mut Vec<(usize, usize, usize)>) {
    let points = path.node_points();
    for segment in glyphcraft_geom::segments(&points, path.closed) {
        if segment.handles.is_empty() {
            continue;
        }
        let cubic = points.get(segment.end).is_some_and(|n| n.kind == NodeType::Curve) && segment.handles.len() == 2;
        let mut chain: Vec<usize> = Vec::with_capacity(segment.handles.len() + 2);
        chain.push(segment.start);
        chain.extend(&segment.handles);
        chain.push(segment.end);
        for (k, pair) in chain.windows(2).enumerate() {
            let [a, b] = pair else { continue };
            // A cubic segment's two handles are not joined.
            if cubic && k == 1 {
                continue;
            }
            out.push((shape, *a, *b));
        }
    }
}

/// The on-curve nodes of `path` at the same place as the next on-curve node.
fn duplicates(path: &Path, on_curve: &[usize]) -> Vec<usize> {
    let pairs = on_curve.windows(2).filter_map(|w| match w {
        [a, b] => Some((*a, *b)),
        _ => None,
    });
    let wrap = match (path.closed && on_curve.len() > 2, on_curve.last(), on_curve.first()) {
        (true, Some(a), Some(b)) => Some((*a, *b)),
        _ => None,
    };
    pairs
        .chain(wrap)
        .filter(|(a, b)| match (path.nodes.get(*a), path.nodes.get(*b)) {
            (Some(na), Some(nb)) => na.x == nb.x && na.y == nb.y,
            _ => false,
        })
        .map(|(a, _)| a)
        .collect()
}

/// Whether components get a light fill: not while the background is edited, in text mode, or while Fill Preview fills
/// the outline.
pub fn fills_components(side: LayerSide, text_mode: bool, fill_preview: bool) -> bool {
    !(side == LayerSide::Background || text_mode || fill_preview)
}

/// Which of `components` are filled, in order: each that has an outline while the elements filled so far stay within
/// [`MAX_FILLED_ELEMENTS`]. A component too big to fit is skipped and smaller ones after it may still fill.
pub fn filled_components(components: &[ComponentMark], fill: bool) -> Vec<bool> {
    let mut budget = if fill { MAX_FILLED_ELEMENTS } else { 0 };
    components
        .iter()
        .map(|c| {
            let elements = c.outline.elements().len();
            match budget.checked_sub(elements).filter(|_| elements > 0) {
                Some(left) => {
                    budget = left;
                    true
                }
                None => false,
            }
        })
        .collect()
}

fn node_marks_json(m: &NodeMarks) -> Value {
    let node = |(s, n): &NodeRef| json!([s, n]);
    json!({
        "startNodes": m.start_nodes.iter().map(|(n, dir)| json!({"node": node(n), "dir": dir})).collect::<Vec<_>>(),
        "openEnds": m.open_ends.iter().map(|e| json!({"node": node(&e.node), "dir": e.dir, "start": e.start})).collect::<Vec<_>>(),
        "duplicates": m.duplicates.iter().map(node).collect::<Vec<_>>(),
        "onMetric": m.on_metric.iter().map(|(n, kind)| json!({"node": node(n), "kind": match kind { OnMetric::Line => "line", OnMetric::Zone => "zone" }})).collect::<Vec<_>>(),
        "handleLines": m.handle_lines.iter().map(|(s, a, b)| json!([s, a, b])).collect::<Vec<_>>(),
        "impliedNodes": m.implied,
        "superSmooth": m.super_smooth.iter().map(|(n, place)| json!({"node": node(n), "place": place})).collect::<Vec<_>>(),
    })
}
