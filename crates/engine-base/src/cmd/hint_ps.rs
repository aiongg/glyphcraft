//! Part of `cmd::hint_ps`: what more than one area uses of it.

use glyphcraft_hinting::{Edge, NodeRef, PsHint};
use glyphcraft_model::{Layer, Node, Shape};
use serde_json::Value;

use super::*;

/// How far a node may lie from a numeric edge and still count as on it: the rule is exact
/// equality, this only absorbs the noise of reading decimal text.
const EDGE_EPSILON: f64 = 1e-6;
/// How far a neighbouring point may lie beyond a linked node and the node still count as an
/// extreme (a handle off by rounding).
const EXTREME_TOLERANCE: f64 = 0.5;

pub fn paths(layer: &Layer) -> impl Iterator<Item = &glyphcraft_model::Path> {
    layer.shapes.iter().filter_map(|s| match s {
        Shape::Path(p) => Some(p),
        _ => None,
    })
}

/// Whether the node `r` names is an extreme along the hint's axis (y for a horizontal hint, x for
/// a vertical one): an on-curve node with its neighbouring points all on one side of it.
fn is_extreme(layer: &Layer, r: NodeRef, horizontal: bool) -> bool {
    let Some(path) = r.path(layer) else { return false };
    let Some(node) = path.nodes.get(r.node) else { return false };
    if !node.on_curve() {
        return false;
    }
    let along = |n: &Node| if horizontal { n.y } else { n.x };
    let count = path.nodes.len();
    let prev = match r.node.checked_sub(1) {
        Some(i) => path.nodes.get(i),
        None if path.closed => count.checked_sub(1).and_then(|i| path.nodes.get(i)),
        None => None,
    };
    let next = match path.nodes.get(r.node.saturating_add(1)) {
        Some(n) => Some(n),
        None if path.closed => path.nodes.first(),
        None => None,
    };
    let offsets: Vec<f64> = [prev, next].into_iter().flatten().map(|n| along(n) - along(node)).collect();
    offsets.iter().all(|d| *d <= EXTREME_TOLERANCE) || offsets.iter().all(|d| *d >= -EXTREME_TOLERANCE)
}

/// What is doubtful about hint `i` on `layer`: a linked node that is gone or is not an extreme,
/// a numeric edge of a horizontal hint that no node lies on. `layer` is the layer as its outline has it ([`Layer::resolved`]).
pub fn hint_warnings(layer: &Layer, i: usize, h: &PsHint) -> Vec<String> {
    let mut out = Vec::new();
    let axis = if h.horizontal { "y" } else { "x" };
    for (end, edge) in [("origin", Some(h.origin)), ("target", h.other)] {
        match edge {
            Some(Edge::Node(r)) => {
                if r.resolve(layer).is_none() {
                    out.push(format!("hint {i}: its {end} is linked to node [{}, {}], which the layer does not have", r.path, r.node));
                } else if !is_extreme(layer, r, h.horizontal) {
                    out.push(format!(
                        "hint {i}: its {end} is linked to node [{}, {}], which is not an extreme in {axis}; hints work best on extreme nodes",
                        r.path, r.node
                    ));
                }
            }
            Some(Edge::Value(v)) if h.horizontal => {
                let on_it = paths(layer).flat_map(|p| p.nodes.iter()).any(|n| (n.y - v).abs() <= EDGE_EPSILON);
                if !on_it {
                    out.push(format!(
                        "hint {i}: no node lies exactly at y = {v}, so its {end} aligns nothing; a horizontal hint acts only on nodes at its edges"
                    ));
                }
            }
            _ => {}
        }
    }
    out
}
