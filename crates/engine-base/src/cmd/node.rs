//! Part of `cmd::node`: what more than one area uses of it.

pub mod matching;
pub mod moving;
pub mod ops;

pub use self::matching::moves;
pub use self::matching::{Differs, Plan, TOGETHER, differs, differs_from, is_together};
pub use self::moving::shift_hints;
pub use self::ops::reversed;

use std::collections::{BTreeMap, BTreeSet};

use glyphcraft_geom::{Point, Rect, Shape as _, Vec2, round_point, round_to_grid};
use glyphcraft_model::guide_follow::placed_x;
use glyphcraft_model::signature::{Sig, signature};
use glyphcraft_model::{Font, Layer, LayerPartsMut, LayerSide, Node, NodeKind, Path, Shape};
use serde_json::{Map, Value, json};

use super::*;
use crate::params::{GuideScope, Params, ResolvedTargets, Targets};

// ── Helpers ─────────────────────────────────────────────────────────────────────────────────────

/// The addresses grouped by shape.
pub fn group(addresses: &[(usize, usize)]) -> BTreeMap<usize, BTreeSet<usize>> {
    let mut out: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    for &(s, n) in addresses {
        out.entry(s).or_default().insert(n);
    }
    out
}

/// `reply` with the layers the edit matched and skipped, when it was made on several.
pub fn with_matched(mut reply: Value, plan: Option<Plan>) -> Value {
    if let Some(plan) = plan {
        Plan::report(vec![plan], &mut reply);
    }
    reply
}

/// The nine reference points of a bounding box, by name: (name, x side, y side), -1 for the
/// minimum, 0 for the centre, 1 for the maximum.
const REFERENCE_POINTS: [(&str, i8, i8); 9] = [
    ("bottomLeft", -1, -1),
    ("bottom", 0, -1),
    ("bottomRight", 1, -1),
    ("left", -1, 0),
    ("center", 0, 0),
    ("right", 1, 0),
    ("topLeft", -1, 1),
    ("top", 0, 1),
    ("topRight", 1, 1),
];

#[derive(Clone, Copy)]
pub struct RefPoint {
    name: &'static str,
    h: i8,
    v: i8,
}

impl RefPoint {
    pub fn parse(p: &Params) -> Result<Self> {
        let name = p.opt_str("referencePoint")?.unwrap_or("bottomLeft");
        REFERENCE_POINTS
            .iter()
            .find(|r| r.0 == name)
            .map(|&(name, h, v)| RefPoint { name, h, v })
            .ok_or_else(|| p.bad(format!("`referencePoint` must be one of {}, got \"{name}\"", REFERENCE_POINTS.map(|r| r.0).join(", "))))
    }

    pub fn of(self, r: Rect) -> Point {
        let pick = |side: i8, lo: f64, hi: f64| match side {
            -1 => lo,
            0 => (lo + hi) / 2.0,
            _ => hi,
        };
        Point::new(pick(self.h, r.x0, r.x1), pick(self.v, r.y0, r.y1))
    }
}

/// The bounds of the path's outline; of its nodes when it has no segment (a path of one node).
fn path_bounds(path: &Path) -> Option<Rect> {
    let outline = path.to_bez().ok()?;
    if outline.segments().next().is_none() {
        return glyphcraft_geom::bounds(path.nodes.iter().map(Node::point));
    }
    Some(outline.bounding_box())
}

/// The bounding box of what `t` names: whole paths and components by their outlines, other
/// points, anchors, guides and annotations by their positions.
pub fn selection_bounds(font: &Font, r: &ResolvedTargets, t: &Targets) -> Option<Rect> {
    let parts = r.parts;
    let mut rect: Option<Rect> = None;
    let mut add = |b: Rect| rect = Some(rect.map_or(b, |r| r.union(b)));
    let mut pts: Vec<Point> = Vec::new();
    for (s, set) in moving::points_by_shape(t, parts) {
        let Some(path) = parts.path(s) else { continue };
        if (0..path.nodes.len()).all(|i| set.contains(&i)) {
            if let Some(b) = path_bounds(path) {
                add(b);
            }
        } else {
            pts.extend(set.iter().filter_map(|&i| path.nodes.get(i).map(Node::point)));
        }
    }
    for &s in &t.shapes {
        let b = match parts.shapes.get(s) {
            Some(Shape::Path(path)) => path_bounds(path),
            Some(Shape::Component(c)) => {
                font.component_outline(c, &r.layer.master).ok().filter(|o| o.segments().next().is_some()).map(|o| o.bounding_box())
            }
            _ => None,
        };
        if let Some(b) = b {
            add(b);
        }
    }
    pts.extend(t.anchors.iter().filter_map(|n| parts.anchor(n)).map(|(_, a)| Point::new(a.x, a.y)));
    for g in &t.guides {
        let guide = match g.scope {
            GuideScope::Local => parts.guides.get(g.index),
            GuideScope::Global => r.master.guides.get(g.index),
        };
        pts.extend(guide.map(|found| Point::new(placed_x(found, g.scope.into(), r.layer.width), found.y)));
    }
    pts.extend(t.annotations.iter().filter_map(|&i| parts.annotations.get(i)).map(|a| Point::new(a.x, a.y)));
    if let Some(b) = glyphcraft_geom::bounds(pts) {
        add(b);
    }
    rect
}

pub fn get_info(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("selection.getInfo", v)?;
    let t = Targets::parse(&p)?;
    let reference = RefPoint::parse(&p)?;
    if !t.has_lists() {
        return Err(p.bad("give what to measure: `points`, `segments`, `shapes`, `anchors`, `guides` or `annotations`"));
    }
    let font = s.font()?;
    let r = t.resolve(font)?;
    let mut out = Map::new();
    out.insert("glyph".into(), json!(t.glyph));
    out.insert("layer".into(), json!(r.layer.id));
    out.insert("referencePoint".into(), json!(reference.name));
    if let Some(rect) = selection_bounds(font, &r, &t) {
        let at = reference.of(rect);
        out.insert("x".into(), json!(at.x));
        out.insert("y".into(), json!(at.y));
        out.insert("width".into(), json!(rect.width()));
        out.insert("height".into(), json!(rect.height()));
    }
    let only_points = t.segments.is_empty() && t.shapes.is_empty() && t.anchors.is_empty() && t.guides.is_empty() && t.annotations.is_empty();
    let node = |(s, n): (usize, usize)| r.parts.path(s).and_then(|path| path.nodes.get(n).map(|node| (path, node)));
    match t.points.as_slice() {
        [one] if only_points => {
            if let Some((path, n)) = node(*one) {
                if n.on_curve() {
                    out.insert("node".into(), json!({"x": n.x, "y": n.y}));
                } else if let Some((k, _)) = ops::handle_owner(path, one.1)
                    && let Some(owner) = path.nodes.get(k)
                {
                    let (dx, dy) = (n.x - owner.x, n.y - owner.y);
                    out.insert("handle".into(), json!({"x": n.x, "y": n.y, "dx": dx, "dy": dy, "length": dx.hypot(dy), "node": [one.0, k]}));
                }
            }
        }
        [a, b] if only_points => {
            if let (Some((_, na)), Some((_, nb))) = (node(*a), node(*b))
                && na.on_curve()
                && nb.on_curve()
            {
                let (dx, dy) = (nb.x - na.x, nb.y - na.y);
                out.insert("distance".into(), json!({"dx": dx, "dy": dy, "length": dx.hypot(dy)}));
            }
        }
        _ => {}
    }
    Ok(Value::Object(out))
}

// ── Primitives ──────────────────────────────────────────────────────────────────────────────────

/// Bézier handle length, as a fraction of the radius, of a quarter ellipse drawn with one cubic.
pub const KAPPA: f64 = 0.552_284_749_830_793_4;

pub fn ellipse(x0: f64, y0: f64, x1: f64, y1: f64, step: f64) -> Path {
    let (cx, cy, rx, ry) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0, (x1 - x0) / 2.0, (y1 - y0) / 2.0);
    let (kx, ky) = (rx * KAPPA, ry * KAPPA);
    let node = |x: f64, y: f64, kind: NodeKind| {
        let r = round_point(Point::new(x, y), step);
        let mut n = Node::new(r.x, r.y, kind);
        n.smooth = kind == NodeKind::Curve;
        n
    };
    let (on, off) = (NodeKind::Curve, NodeKind::OffCurve);
    Path::new(
        true,
        vec![
            node(cx, y0, on),
            node(cx + kx, y0, off),
            node(x1, cy - ky, off),
            node(x1, cy, on),
            node(x1, cy + ky, off),
            node(cx + kx, y1, off),
            node(cx, y1, on),
            node(cx - kx, y1, off),
            node(x0, cy + ky, off),
            node(x0, cy, on),
            node(x0, cy - ky, off),
            node(cx - kx, y0, off),
        ],
    )
}
