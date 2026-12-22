//! `layer.display`: what the canvas draws of one layer: the composite outline (strokes expanded, masks applied),
//! the outline Fill Preview fills, each component's outline and state, the crossings Extra Nodes marks, and the
//! metric lines, zones and vertical span the glyph's scope leaves. The window's canvas model calls
//! [`display`] and the other functions here; the query returns the same data.

use std::collections::HashSet;

use glyphcraft_geom::BezPath;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::shown_metrics::{ShownMetric, shown_metrics};
use glyphcraft_model::{Font, Glyph, Layer, LayerSide, Master, MetricDef, Shape, metric};
use serde_json::{Value, json};

use super::stroke::{OpenCorners, format_version, layer_outline, mask_mode, shapes_outline, stroke_style};
use super::*;
use crate::components::align::{AlignMode, component_alignment};
use crate::interp_cache::SessionInterpExt as _;
use crate::params::{Params, TargetKind, Targets};

/// Most glyphs the circular-reference check visits for one component.
const MAX_REFERENCE_VISITS: usize = 4096;
/// Most components resolved one by one; past this the layer's outline alone shows them.
pub const MAX_COMPONENTS: usize = 2000;
/// Most outline elements kept for one background or other layer.
const MAX_ELEMENTS: usize = 200_000;
/// Most coordinates in a `location`.
const MAX_LOCATION: usize = 64;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "layer.display",
            "Describe Layer Display",
            [],
            None,
            "{glyph: name, layer?: id, side?: \"foreground\" | \"background\", location?: [axis coordinates]} what the canvas draws of the layer, in font units; outlines are SVG path data → {glyph, layer, master, side, width, descender, ascender, lines: [{name, y}] (the metric lines the glyph shows), zones: [[bottom, top]], outline (strokes expanded, masks applied, components resolved; the plain outline on the background), fill (the outline as Fill Preview fills it when open corners differ, else null), source (the paths as drawn when strokes or masks make the composite differ, else null), components: [{shape, base, state: \"aligned\" | \"horizontal\" | \"manual\" | \"placeholder\", placeholder: null | \"empty\" | \"missing\" | \"circular\", outline, box: null | [[x, y] × 4] (a placeholder's corners)}], extraNodes: [[x, y]], atLocation: null | outline of the glyph interpolated at `location`}",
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
    let plain = shapes_outline(font, &layer.shapes, &layer.master).map(concat).unwrap_or_else(|_| resolved(font, &layer.shapes, &layer.master));
    let (outline, source) = if side == LayerSide::Background {
        (plain, None)
    } else {
        match layer_outline(font, &layer) {
            // The source is the paths as drawn: strokes not expanded, masks not applied.
            Ok(parts) if styled(&layer, format_version(font)) => (concat(parts), Some(resolved(font, &layer.shapes, &layer.master))),
            Ok(parts) => (concat(parts), None),
            Err(_) => (plain, None),
        }
    };
    let fill = OpenCorners::of(font).filled(&layer.master, &glyph.name, &outline);
    let components = layer
        .shapes
        .iter()
        .enumerate()
        .filter(|(_, s)| matches!(s, Shape::Component(_)))
        .take(MAX_COMPONENTS)
        .filter_map(|(i, _)| component_mark(font, &glyph.name, &layer, i))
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
    layer_outline(font, layer).map(concat).unwrap_or_else(|_| resolved(font, &layer.shapes, &layer.master))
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
pub fn state(font: &Font, glyph: &str, layer: &Layer, shape: usize) -> Option<State> {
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
    Some(match component_alignment(font, layer, shape) {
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

fn component_mark(font: &Font, glyph: &str, layer: &Layer, shape: usize) -> Option<ComponentMark> {
    let Some(Shape::Component(component)) = layer.shapes.get(shape) else { return None };
    let state = state(font, glyph, layer, shape)?;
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
    let data = s.glyph_data().ok();
    let font = s.font()?;
    let r = t.resolve(font)?;
    let (layer, d) = display(font, data.as_deref(), r.glyph, r.layer, r.master, t.side);
    let (glyph, layer_id, master) = (r.glyph.name.clone(), r.layer.id.clone(), r.master.id.clone());
    let at_location = match location {
        Some(loc) => {
            let there = s.location_view(&loc, std::slice::from_ref(&glyph)).map_err(|e| p.bad(format!("`location`: {e}")))?;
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
        "lines": d.lines.iter().map(|(name, y)| json!({"name": name, "y": y})).collect::<Vec<_>>(),
        "zones": d.zones.iter().map(|(b, t)| json!([b, t])).collect::<Vec<_>>(),
        "outline": d.outline.to_svg(),
        "fill": d.fill.as_ref().map(BezPath::to_svg),
        "source": d.source.as_ref().map(BezPath::to_svg),
        "components": d.components.iter().map(|c| {
            let (state, placeholder) = state_name(c.state);
            json!({
                "shape": c.shape,
                "base": c.base,
                "state": state,
                "placeholder": placeholder,
                "outline": c.outline.to_svg(),
                "box": c.placeholder.as_ref().map(|b| b.iter().map(pt).collect::<Vec<_>>()),
            })
        }).collect::<Vec<_>>(),
        "extraNodes": d.extra_nodes.iter().map(pt).collect::<Vec<_>>(),
        "atLocation": at_location,
    }))
}
