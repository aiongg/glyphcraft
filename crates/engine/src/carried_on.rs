//! A drawing carried on beyond the drawings it is made from, kept whole.
//!
//! Past the last master a straight line through the masters goes on for handles too: one that gets shorter from master to
//! master has no length left some way on, and points back after that. And what comes nearer from master to master meets.
//! [`settle`] stretches the handles with their segments where one points back, and goes less far where the drawing would
//! still have a flaw that the nearest master does not have.

use glyphcraft_geom::Point;
use glyphcraft_model::{Layer, Shape, Transform};
use glyphcraft_pathops::stem_filters::SHARES;
use glyphcraft_pathops::{Contour, weight};
use serde_json::{Value, json};

use crate::cmd::stem_filters::layer_contours;

/// The least part of a source that counts in a blend.
pub(crate) const LEAST_PART: f64 = 1e-6;
/// Most work on one drawing, in the units of [`weight::flaws`]. A drawing past it is taken as it is.
const MAX_WORK: usize = 100_000_000;

/// The source with the greatest part of `weights` where they carry on beyond the sources: where one of them is less than
/// nothing.
pub(crate) fn nearest(weights: &[(String, f64)]) -> Option<&str> {
    let beyond = weights.iter().any(|(_, part)| *part < -LEAST_PART);
    weights.iter().filter(|_| beyond).max_by(|a, b| a.1.total_cmp(&b.1)).map(|(id, _)| id.as_str())
}

/// Puts `layer`, which was carried on beyond the drawing `near`, on `grid` without the flaws that carrying on gave it. The part
/// of the way from `near` it went: 1 for all of it, 0 where it is a copy of `near`.
pub(crate) fn settle(near: &Layer, layer: &mut Layer, grid: f64, em: f64) -> f64 {
    let (from, _, _) = layer_contours(&near.resolved());
    let (to, slots, _) = layer_contours(layer);
    let alike = from.len() == to.len() && from.iter().zip(&to).all(|(a, b)| a.closed == b.closed && a.nodes.len() == b.nodes.len());
    if !alike {
        return 1.0;
    }
    let mut shares = SHARES.into_iter().chain([0.0]);
    let Some((share, drawn)) = shares.find_map(|share| Some((share, whole(&from, &to, share, grid, em)?))) else { return 1.0 };
    for (slot, contour) in slots.iter().zip(&drawn) {
        let Some(Shape::Path(path)) = layer.shapes.get_mut(*slot) else { continue };
        for (node, new) in path.nodes.iter_mut().zip(&contour.nodes) {
            (node.x, node.y) = (new.point.x, new.point.y);
        }
    }
    let part = |a: f64, b: f64| if share < 1.0 { a + (b - a) * share } else { b };
    let place = |a: (f64, f64), b: (f64, f64)| {
        let p = glyphcraft_pathops::round_to_grid(Point::new(part(a.0, b.0), part(a.1, b.1)), grid);
        (p.x, p.y)
    };
    layer.width = place((near.width, 0.0), (layer.width, 0.0)).0.max(0.0);
    for a in &mut layer.anchors {
        let was = near.anchors.iter().find(|n| n.name == a.name).map_or((a.x, a.y), |n| (n.x, n.y));
        (a.x, a.y) = place(was, (a.x, a.y));
    }
    for (shape, was) in layer.shapes.iter_mut().zip(&near.shapes) {
        let (Shape::Component(c), Shape::Component(was)) = (shape, was) else { continue };
        let at = |t: &Transform| match t {
            Transform::Matrix([.., x, y]) => (*x, *y),
            Transform::Decomposed { pos, .. } => *pos,
        };
        let to = place(at(&was.transform), at(&c.transform));
        match &mut c.transform {
            Transform::Matrix([.., x, y]) => (*x, *y) = to,
            Transform::Decomposed { pos, .. } => *pos = to,
        }
    }
    share
}

/// The drawing the part `share` of the way between two, `None` where it has a flaw the first does not have.
fn whole(from: &[Contour], to: &[Contour], share: f64, grid: f64, em: f64) -> Option<Vec<Contour>> {
    if share <= 0.0 {
        return Some(from.to_vec());
    }
    let mut out = to.to_vec();
    for (contour, was) in out.iter_mut().zip(from) {
        for (node, was) in contour.nodes.iter_mut().zip(&was.nodes) {
            let p = if share < 1.0 { was.point.lerp(node.point, share) } else { node.point };
            node.point = glyphcraft_pathops::round_to_grid(p, grid);
        }
    }
    // An outline that cannot be read is no worse for being carried on.
    if weight::folded(from, &out).unwrap_or(false) {
        out = weight::refit(from, &out, grid).ok()?;
    }
    let sound = weight::flaws(from, &out, em, &mut { MAX_WORK }).map_or(true, |flaws| flaws.is_empty());
    sound.then_some(out)
}

/// The entry of a drawing that did not go all the way, as `limited` of a reply lists it.
pub(crate) fn limited(glyph: &str, layer: &str, share: f64) -> Option<Value> {
    (share < 1.0).then(|| json!({"glyph": glyph, "layer": layer, "share": share}))
}

/// Adds `list` to `reply` as `limited`, which it gets only when there are entries.
pub(crate) fn report(reply: &mut Value, list: Vec<Value>) {
    if let Some(o) = reply.as_object_mut().filter(|_| !list.is_empty()) {
        o.insert("limited".into(), Value::Array(list));
    }
}
