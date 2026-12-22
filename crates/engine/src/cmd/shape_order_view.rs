//! The Shape Order view as a query: the shapes of every layer of a glyph that takes part in interpolation, in stacking
//! order, with their kind and flattened outlines for thumbnails. Shapes are counted from 1 here; `glyph.setShapeOrder`
//! and `glyph.swapShapes` count from 0 (`spec/inventory/03a-edit-view-drawing.toml`).

use glyphcraft_geom::{BezPath, PathEl, Point};
use glyphcraft_interp::labels::layer_title;
use glyphcraft_model::{Font, Layer, Shape};
use serde_json::{Value, json};

use super::*;
use crate::params::Params;

/// Most layers listed; the rest are counted in `moreLayers`.
const MAX_LAYERS: usize = 64;
/// Most shapes listed per layer; `total` counts them all.
const MAX_SHAPES: usize = 256;
/// Most outline points all thumbnails hold together; later shapes are listed without an outline.
const MAX_POINTS: usize = 262_144;
/// Most points one shape's outline holds.
const MAX_SHAPE_POINTS: usize = 8_192;
const QUAD_STEPS: usize = 6;
const CUBIC_STEPS: usize = 8;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "glyph.shapeOrderView",
        "Get Shape Order View",
        [],
        None,
        "{glyph: name} the shapes of every layer of the glyph that takes part in interpolation (each master's layer, then that master's intermediate and alternate layers), in stacking order → {glyph, layers: [{layer: id (what glyph.setShapeOrder takes), master, title, shapes: [{index: number counted from 1 (glyph.setShapeOrder counts from 0), kind: \"path\"|\"component\"|\"image\"|\"other\", nodes?, closed?, component?: glyph name, contours: [{closed: bool, points: [[x, y]]}]}], total, bounds: [minX, minY, maxX, maxY]|null}], moreLayers}; contours are flattened outlines in font units, open paths included as open contours; an image or a shape whose outline fails has none; at most 64 layers and 256 shapes per layer are listed",
        has_doc,
        shape_order_view
    )]
}

/// A layer that is an intermediate or alternate layer.
fn is_special(layer: &Layer) -> bool {
    !layer.info.attrs.coordinates.is_empty() || !layer.info.attrs.axis_rules.is_empty()
}

fn shape_order_view(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("glyph.shapeOrderView", v)?;
    let font = s.font()?;
    let name = p.str("glyph")?;
    let glyph = font.glyph(name).ok_or_else(|| p.bad(format!("there is no glyph `{name}`")))?;
    let mut layers: Vec<&Layer> = Vec::new();
    for m in font.masters.iter() {
        let of = |master: bool| glyph.layers.iter().filter(move |l| l.master == m.id && l.is_master_layer() == master && (master || is_special(l)));
        layers.extend(of(true).chain(of(false)));
    }
    let more = layers.len().saturating_sub(MAX_LAYERS);
    let mut budget = MAX_POINTS;
    let columns: Vec<Value> = layers.into_iter().take(MAX_LAYERS).map(|l| column(font, l, &mut budget)).collect();
    Ok(json!({"glyph": glyph.name, "layers": columns, "moreLayers": more}))
}

fn column(font: &Font, layer: &Layer, budget: &mut usize) -> Value {
    let mut bounds: Option<[f64; 4]> = None;
    let shapes: Vec<Value> = layer
        .shapes
        .iter()
        .take(MAX_SHAPES)
        .enumerate()
        .map(|(i, shape)| {
            let (entry, contours) = entry(font, layer, shape, i, budget);
            for [x, y] in contours.iter().flat_map(|c| c.0.iter()).copied() {
                bounds = Some(match bounds {
                    None => [x, y, x, y],
                    Some([x0, y0, x1, y1]) => [x0.min(x), y0.min(y), x1.max(x), y1.max(y)],
                });
            }
            entry
        })
        .collect();
    json!({
        "layer": layer.id, "master": layer.master, "title": layer_title(font, layer),
        "shapes": shapes, "total": layer.shapes.len(), "bounds": bounds,
    })
}

/// One shape's entry and its contours (points, closed).
fn entry(font: &Font, layer: &Layer, shape: &Shape, i: usize, budget: &mut usize) -> (Value, Vec<Contour>) {
    let index = i.saturating_add(1);
    let mut out = match shape {
        Shape::Path(p) => json!({"index": index, "kind": "path", "nodes": p.nodes.len(), "closed": p.closed}),
        Shape::Component(c) => json!({"index": index, "kind": "component", "component": c.glyph}),
        Shape::Image(_) => json!({"index": index, "kind": "image"}),
        _ => json!({"index": index, "kind": "other"}),
    };
    let outline = if *budget == 0 {
        None
    } else {
        match shape {
            Shape::Path(p) => p.to_bez().ok(),
            Shape::Component(c) => font.component_outline(c, &layer.master).ok(),
            _ => None,
        }
    };
    let contours = outline.map(|b| flatten(&b)).unwrap_or_default();
    *budget = budget.saturating_sub(contours.iter().map(|c| c.0.len()).sum());
    let listed: Vec<Value> = contours.iter().map(|c| json!({"closed": c.1, "points": c.0})).collect();
    if let Some(m) = out.as_object_mut() {
        m.insert("contours".into(), Value::Array(listed));
    }
    (out, contours)
}

/// A flattened contour: its points and whether it is closed.
type Contour = (Vec<[f64; 2]>, bool);

/// `path` as polylines: a closed contour needs three points, an open one two. At most [`MAX_SHAPE_POINTS`] points in
/// all; contours with a point that is not finite are left out.
fn flatten(path: &BezPath) -> Vec<Contour> {
    let mut out: Vec<Contour> = Vec::new();
    let mut current: Vec<[f64; 2]> = Vec::new();
    let mut last = Point::ZERO;
    let mut used = 0usize;
    let point = |p: Point| [p.x, p.y];
    for el in path.elements() {
        if used.saturating_add(current.len()) >= MAX_SHAPE_POINTS {
            break;
        }
        match *el {
            PathEl::MoveTo(p) => {
                finish(&mut current, false, &mut out, &mut used);
                current.push(point(p));
                last = p;
            }
            PathEl::LineTo(p) => {
                current.push(point(p));
                last = p;
            }
            PathEl::QuadTo(c, p) => {
                for step in 1..=QUAD_STEPS {
                    let t = step as f64 / QUAD_STEPS as f64;
                    let u = 1.0 - t;
                    current.push(point((last.to_vec2() * (u * u) + c.to_vec2() * (2.0 * u * t) + p.to_vec2() * (t * t)).to_point()));
                }
                last = p;
            }
            PathEl::CurveTo(c1, c2, p) => {
                for step in 1..=CUBIC_STEPS {
                    let t = step as f64 / CUBIC_STEPS as f64;
                    let u = 1.0 - t;
                    let v = last.to_vec2() * (u * u * u)
                        + c1.to_vec2() * (3.0 * u * u * t)
                        + c2.to_vec2() * (3.0 * u * t * t)
                        + p.to_vec2() * (t * t * t);
                    current.push(point(v.to_point()));
                }
                last = p;
            }
            PathEl::ClosePath => finish(&mut current, true, &mut out, &mut used),
        }
    }
    finish(&mut current, false, &mut out, &mut used);
    out
}

fn finish(current: &mut Vec<[f64; 2]>, closed: bool, out: &mut Vec<Contour>, used: &mut usize) {
    let points = std::mem::take(current);
    if points.len() >= if closed { 3 } else { 2 } && points.iter().all(|[x, y]| x.is_finite() && y.is_finite()) {
        *used = used.saturating_add(points.len());
        out.push((points, closed));
    }
}
