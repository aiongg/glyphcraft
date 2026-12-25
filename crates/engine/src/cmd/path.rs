//! Path menu and the headless forms of the drawing tools.

use glyphcraft_geom::{Shape as _, round_point};
use glyphcraft_model::curve_type::quadratic_curves;
use glyphcraft_model::{Layer, Node, NodeKind, Path, Shape};
use serde_json::{Value, json};

use super::*;
use crate::params::{Params, TargetKind, Targets, kind};

/// Most nodes one path may be given (a guard against hostile input).
const MAX_NODES: usize = 100_000;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "path.addPath",
            "Add Path",
            [],
            None,
            "{glyph: name, layer?: layer id (default: the first master's layer; a master's layer is added when the glyph has none), side?: \"foreground\" | \"background\", closed?: bool = true, curve?: \"cubic\" | \"quadratic\" (default: as the layer's own curves, else the font's: a layer that draws quadratic gets its `curve` nodes fitted as quadratic splines within one unit; \"cubic\" keeps the nodes as given), holes?: bool = false (a closed path that lies wholly inside another and crosses none runs against the smallest one around it, so that it is a hole there, or filled inside a hole; it keeps its first node), nodes: [{x, y, type?: \"line\" | \"curve\" | \"qcurve\" | \"offcurve\" (default line), smooth?: bool, superSmooth?: bool (an on-curve node between two cubic curves only, else it is left out: path.toggleSuperSmooth)}]} append a path, nodes in path direction: two offcurve nodes before each curve node, one or more before a qcurve node; coordinates within ±1,000,000, rounded to the grid, at most 100,000 nodes. A locked glyph refuses it → {glyph, layer, shape: index, nodes: count of the path as stored, selection: {glyph, layer, shapes: [index]}}",
            has_doc,
            add_path
        )
        .targets(&[TargetKind::Layer]),
        cmd!(
            "path.setNodes",
            "Set Nodes",
            [],
            None,
            "{glyph: name, layer?: id (default: the first master's layer), side?: \"foreground\" | \"background\", shapes: [index] (one path), nodes: [{x, y, type?, smooth?, superSmooth?}] (as path.addPath takes them), curve?: \"cubic\" | \"quadratic\" (as path.addPath)} gives a path other nodes. It stays open or closed, a closed one runs in the direction it had, and its stroke, colors and other attributes stay; what belonged to the old nodes (names, node widths) goes. A locked glyph or path refuses it → {glyph, layer, shape: index, nodes: count of the path as stored, selection: {glyph, layer, shapes: [index]}}",
            has_doc,
            set_nodes
        )
        .targets(&[TargetKind::Layer, TargetKind::Shapes]),
    ]
}

fn node(p: &Params, v: &Value) -> Result<Node> {
    let Value::Object(o) = v else {
        return Err(p.bad(format!("each node must be an object {{x, y, type?}}, found {}", kind(v))));
    };
    let coord = |key: &str| {
        o.get(key).and_then(Value::as_f64).filter(|n| n.is_finite()).ok_or_else(|| p.bad(format!("a node's `{key}` must be a finite number")))
    };
    let node_kind = match o.get("type").and_then(Value::as_str).unwrap_or("line") {
        "line" => NodeKind::Line,
        "curve" => NodeKind::Curve,
        "qcurve" => NodeKind::QCurve,
        "offcurve" => NodeKind::OffCurve,
        other => return Err(p.bad(format!("a node's `type` must be line, curve, qcurve or offcurve, got \"{other}\""))),
    };
    let mut out = Node::new(coord("x")?, coord("y")?, node_kind);
    out.smooth = o.get("smooth").and_then(Value::as_bool).unwrap_or(false);
    out.set_super_smooth(out.on_curve() && o.get("superSmooth").and_then(Value::as_bool).unwrap_or(false));
    Ok(out)
}

/// Takes the super-smooth marks off the nodes of `path` that are not between two cubic curves, as `path.toggleSuperSmooth`
/// refuses them.
fn keep_real_marks(path: &mut Path) {
    let marked = path.nodes.iter().enumerate().filter(|(_, n)| n.is_super_smooth()).map(|(i, _)| i);
    let without: Vec<usize> = marked.filter(|&i| path.joint(i).is_none()).collect();
    for i in without {
        if let Some(node) = path.nodes.get_mut(i) {
            node.set_super_smooth(false);
        }
    }
}

/// How far a quadratic spline may lie from the cubic it replaces, in font units (as the node commands fit).
const QUADRATIC_TOLERANCE: f64 = 1.0;

/// The `curve` parameter: `Some(true)` quadratic, `Some(false)` cubic, `None` as the layer draws.
pub(super) fn curve_param(p: &Params) -> Result<Option<bool>> {
    match p.opt_str("curve")? {
        None => Ok(None),
        Some("quadratic") => Ok(Some(true)),
        Some("cubic") => Ok(Some(false)),
        Some(other) => Err(p.bad(format!("`curve` must be cubic or quadratic, got \"{other}\""))),
    }
}

/// `path` as a new shape of a layer whose side holds `shapes`: its cubic curves become quadratic
/// splines when the layer draws quadratic (as its own curves say, else `font_quadratic`) or
/// `curve` asks for it. Other nodes stay as given.
pub(super) fn follow_curve_type(shapes: &[Shape], font_quadratic: bool, curve: Option<bool>, path: Path, step: f64) -> Path {
    let quadratic = curve.unwrap_or_else(|| quadratic_curves(shapes).unwrap_or(font_quadratic));
    if !quadratic || !path.nodes.iter().any(|n| n.kind == NodeKind::Curve) {
        return path;
    }
    let mut one = [Shape::Path(path)];
    super::pathops::convert_shapes(&mut one, true, QUADRATIC_TOLERANCE, step, false);
    let [Shape::Path(path)] = one else { return Path::new(true, Vec::new()) };
    path
}

/// The `nodes` parameter, rounded to the grid `step`.
fn nodes(p: &Params, step: f64) -> Result<Vec<Node>> {
    let list = p.array("nodes")?;
    if list.is_empty() {
        return Err(p.bad("`nodes` is empty"));
    }
    if list.len() > MAX_NODES {
        return Err(p.bad(format!("`nodes` holds {} nodes; at most {MAX_NODES} are allowed", list.len())));
    }
    let mut nodes = list.iter().map(|v| node(p, v)).collect::<Result<Vec<_>>>()?;
    for n in &mut nodes {
        let at = round_point(n.point(), step);
        (n.x, n.y) = (at.x, at.y);
    }
    Ok(nodes)
}

fn add_path(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("path.addPath", p)?;
    let glyph = p.str("glyph")?.to_string();
    let step = super::common::grid(s.font()?);
    let nodes = nodes(&p, step)?;
    let mut path = Path::new(p.bool_or("closed", true)?, nodes);
    keep_real_marks(&mut path);
    path.to_bez().map_err(|why| p.bad(why))?;
    let curve = curve_param(&p)?;
    let holes = p.bool_or("holes", false)?;
    let font_quadratic = s.font()?.draws_quadratic();
    let mut t = Targets::parse(&p)?;
    if t.has_lists() {
        return Err(p.bad("takes no target lists: it adds a path to the layer"));
    }
    let layer = t.layer_id(s.font()?)?;
    t.layer = Some(layer.clone());
    let data = s.glyph_data().ok();
    let (index, count) = s.edit("Add Path", |font| {
        let is_master = font.master(&layer).is_ok();
        let width = super::widths::new_layer_width(font, data.as_deref(), &glyph, &layer);
        let mut g = font.glyph_mut(&glyph)?;
        if is_master && !g.layers.iter().any(|l| l.id == layer) {
            crate::check_unlocked(&g)?;
            g.layers.push(Layer::new(&layer, width));
        }
        drop(g);
        t.edit_layer(font, |l| {
            let path = super::attributes::style_new_path(l, path);
            let shapes = l.parts_mut(t.side).shapes;
            let path = follow_curve_type(shapes, font_quadratic, curve, path, step);
            let count = path.nodes.len();
            shapes.push(Shape::Path(path));
            let index = shapes.len() - 1;
            if holes {
                super::holes::turn(shapes, &[index]);
            }
            Ok((index, count))
        })
    })?;
    t.shapes = vec![index];
    Ok(json!({ "glyph": glyph, "layer": layer, "shape": index, "nodes": count, "selection": t.to_json() }))
}

fn set_nodes(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("path.setNodes", p)?;
    let font = s.font()?;
    let (step, font_quadratic) = (super::common::grid(font), font.draws_quadratic());
    let nodes = nodes(&p, step)?;
    let curve = curve_param(&p)?;
    let mut t = Targets::parse(&p)?;
    let index = match t.shapes.as_slice() {
        [one] if t.points.is_empty() && t.segments.is_empty() => *one,
        _ => return Err(p.bad("give one path in `shapes`, and no other target list")),
    };
    let layer = t.layer_id(font)?;
    t.layer = Some(layer.clone());
    let count = s.edit("Set Nodes", |font| {
        t.edit_layer(font, |l| {
            let shapes = l.parts_mut(t.side).shapes;
            let Some(Shape::Path(old)) = shapes.get(index) else { return Err(p.bad(format!("shape {index} is not a path"))) };
            if old.info.locked {
                return Err(p.bad(format!("path {index} is locked")));
            }
            let mut path = Path { nodes, ..old.clone() };
            keep_real_marks(&mut path);
            let area = |path: &Path| path.to_bez().map(|b| b.area()).map_err(|why| p.bad(why));
            if area(&path)? * area(old).unwrap_or(0.0) < 0.0 && path.closed {
                path = super::node::reversed(&path).map_err(|why| p.bad(why))?;
            }
            let path = follow_curve_type(shapes, font_quadratic, curve, path, step);
            let count = path.nodes.len();
            if let Some(place) = shapes.get_mut(index) {
                *place = Shape::Path(path);
            }
            Ok(count)
        })
    })?;
    Ok(json!({ "glyph": t.glyph, "layer": layer, "shape": index, "nodes": count, "selection": t.to_json() }))
}
