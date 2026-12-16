//! The interpolation curve of one node as a query (M9.32 rows `infoBox.higherOrderInterpolation` and
//! `hoi.timingGraph`, H3.q.9): command `hoi.describe`.
//!
//! The span is the node's layer and the next layer up along the axis. Without `axis` the axis is the first of
//! the node's curves with a layer above it, else the first font axis with one. The answer changes nothing; the
//! Info box's drawing stays UI.

use glyphcraft_interp::hoi::{self, Span};
use glyphcraft_interp::{Designspace, GlyphSources};
use glyphcraft_model::{Font, HoiCurve, HoiDirection, Layer, Path, Shape};
use serde_json::{Value, json};

use super::*;
use crate::params::{Params, Targets};

/// Points the timing graph is sampled at.
pub const GRAPH_SAMPLES: usize = 64;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "hoi.describe",
        "Describe Interpolation Curve",
        [],
        None,
        "{glyph: name, layer?: id (default: the first master's layer; the lower layer of the span), node: [shape, node], axis?: tag (default: the first of the node's curves with a layer above it, else the first axis with one)} the curve the node follows from its layer to the next layer up along the axis → {glyph, layer, upperLayer, shape, node, axis, kind: \"linear\"|\"intermediatePoint\"|\"handles\"|\"rotation\", knobs: [[x, y]] (glyph coordinates: the intermediate point; the lower handle, then the upper one; the rotation's centre; none for a linear node), direction: \"automatic\"|\"clockwise\"|\"counterclockwise\", span: {lower: [x, y], upper: [x, y]}, layers: [{id, master?, name?}] (the span's lower and upper layer), graph: {axis, points: [[position along the span, share of the length travelled]]} (64 points from 0 to 1; a linear node gives the diagonal)}. Refused: a font without an axis or two masters, an unknown axis, a node that is no path node, a node with no layer above it, paths that differ in node count",
        has_doc,
        describe
    )]
}

fn path_of(layer: &Layer, shape: usize) -> Option<&Path> {
    match layer.shapes.get(shape) {
        Some(Shape::Path(p)) => Some(p),
        _ => None,
    }
}

fn node_param(p: &Params) -> Result<(usize, usize)> {
    let a = p.array("node")?;
    let at = |i: usize| a.get(i).and_then(Value::as_u64).and_then(|v| usize::try_from(v).ok());
    match (a.len(), at(0), at(1)) {
        (2, Some(s), Some(n)) => Ok((s, n)),
        _ => Err(p.bad("`node` must be [shape, node], two non-negative integers")),
    }
}

fn describe(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("hoi.describe", raw)?;
    let font: &Font = s.font()?;
    if font.axes.is_empty() {
        return Err(p.bad("higher-order interpolation needs a font with at least one axis"));
    }
    if font.masters.len() < 2 {
        return Err(p.bad("higher-order interpolation needs a font with at least two masters"));
    }
    let (shape, node) = node_param(&p)?;
    let mut t = Targets::new("hoi.describe", p.str("glyph")?, p.opt_str("layer")?.map(str::to_string));
    t.points.push((shape, node));
    let r = t.resolve(font)?;
    let (glyph, layer) = (r.glyph, r.layer);
    let lower = path_of(layer, shape).ok_or_else(|| p.bad(format!("shape {shape} of layer `{}` is not a path", layer.id)))?;
    let entries = &lower.nodes.get(node).ok_or_else(|| p.bad(format!("path {shape} has no node {node}")))?.info.hoi.0;
    let ds = Designspace::new(font).map_err(|e| p.bad(e.to_string()))?;
    let sources = GlyphSources::of(font, &ds, &glyph.name).map_err(|e| p.bad(e.to_string()))?;

    let given = p.opt_str("axis")?;
    if let Some(tag) = given
        && !ds.axes().iter().any(|a| a.tag == tag)
    {
        return Err(p.bad(format!("the font has no axis `{tag}`")));
    }
    let candidates: Vec<(String, Option<HoiCurve>)> = match given {
        Some(tag) => vec![(tag.to_string(), entries.iter().find(|e| e.axis == tag).map(|e| e.curve.clone()))],
        None => {
            let curved = entries.iter().map(|e| (e.axis.clone(), Some(e.curve.clone())));
            let linear = ds.axes().iter().filter(|a| entries.iter().all(|e| e.axis != a.tag)).map(|a| (a.tag.clone(), None));
            curved.chain(linear).collect()
        }
    };
    let mut why = format!("layer `{}` has no layer above it with the same coordinates on the other axes", layer.id);
    for (axis, curve) in candidates {
        let Some(upper_id) = hoi::neighbour_layer(&ds, &sources, &layer.id, &axis, true).map_err(|e| p.bad(e.to_string()))? else {
            continue;
        };
        let Some(upper) = glyph.layers.iter().find(|l| l.id == upper_id) else { continue };
        let Some(span) = path_of(upper, shape).and_then(|u| hoi::node_span(lower, u, node)) else {
            why = format!("path {shape} does not correspond node for node on layers `{}` and `{upper_id}` along `{axis}`", layer.id);
            continue;
        };
        return Ok(answer(&glyph.name, layer, upper, (shape, node), &axis, curve.as_ref(), &span, font));
    }
    Err(p.bad(why))
}

#[allow(clippy::too_many_arguments)]
fn answer(
    glyph: &str,
    lower: &Layer,
    upper: &Layer,
    (shape, node): (usize, usize),
    axis: &str,
    curve: Option<&HoiCurve>,
    span: &Span,
    font: &Font,
) -> Value {
    let (kind, mut knobs, direction): (&str, Vec<(f64, f64)>, Option<HoiDirection>) = match curve {
        None => ("linear", Vec::new(), None),
        Some(HoiCurve::Point { x, y }) => ("intermediatePoint", vec![(*x, *y)], None),
        Some(HoiCurve::Timing(t)) => {
            let (h1, h2) = hoi::handles(span, t);
            ("handles", vec![h1, h2], None)
        }
        Some(HoiCurve::Rotation { center, direction }) => ("rotation", vec![hoi::rotation_center(*center, span)], *direction),
    };
    if !knobs.iter().all(|(x, y)| x.is_finite() && y.is_finite()) {
        knobs.clear();
    }
    let direction = match direction {
        None => "automatic",
        Some(HoiDirection::Clockwise) => "clockwise",
        Some(HoiDirection::CounterClockwise) => "counterclockwise",
    };
    let points: Vec<[f64; 2]> = match curve {
        Some(c) => hoi::timing_graph(c, span, GRAPH_SAMPLES).into_iter().map(|(s, t)| [s, t]).collect(),
        None => (0..GRAPH_SAMPLES).map(|i| i as f64 / (GRAPH_SAMPLES - 1) as f64).map(|s| [s, s]).collect(),
    };
    let layer_json = |l: &Layer| {
        let master = font.masters.iter().find(|m| m.id == l.master).map(|m| m.name.clone());
        json!({"id": l.id, "master": l.master, "name": master})
    };
    json!({
        "glyph": glyph,
        "layer": lower.id,
        "upperLayer": upper.id,
        "shape": shape,
        "node": node,
        "axis": axis,
        "kind": kind,
        "knobs": knobs.iter().map(|(x, y)| [x, y]).collect::<Vec<_>>(),
        "direction": direction,
        "span": {"lower": [span.lower.0, span.lower.1], "upper": [span.upper.0, span.upper.1]},
        "layers": [layer_json(lower), layer_json(upper)],
        "graph": {"axis": axis, "points": points},
    })
}
