//! Part of `cmd::detect`: what more than one area uses of it.

use std::collections::{BTreeMap, HashSet};
use std::hash::{Hash, Hasher};

use glyphcraft_components::AnchorCache;
use glyphcraft_geom::{Affine, Point};
use glyphcraft_model::{Alignment, Component, Font, Glyph, Layer, Node, NodeKind, Path, Shape, Transform};
use glyphcraft_pathops::matcher::{MAX_PATTERN_NODES, Match};
use glyphcraft_pathops::{Contour, Node as PNode, NodeKind as PKind};

use super::common::grid;
use super::shared::hint_shapes;
use super::*;
use crate::params::kind;

/// Alignment passes per layer before the new components that still move are all left unaligned.
const MAX_ALIGN_PASSES: usize = 8;
/// Distance slack for floating-point noise.
pub const EPSILON: f64 = 1e-9;

// ── Outlines ────────────────────────────────────────────────────────────────────────────────────

fn pkind(k: NodeKind) -> PKind {
    match k {
        NodeKind::Line => PKind::Line,
        NodeKind::Curve => PKind::Curve,
        NodeKind::QCurve => PKind::QCurve,
        NodeKind::OffCurve => PKind::OffCurve,
    }
}

pub fn contour(path: &Path) -> Contour {
    Contour::new(
        path.closed,
        path.nodes.iter().map(|n: &Node| PNode { point: Point::new(n.x, n.y), kind: pkind(n.kind), smooth: n.smooth, tag: None }).collect(),
    )
}

/// The shapes of `layer` that corner components, cap components, segment components or brushes sit
/// on: they draw more than their nodes say, so their outline is no other glyph's.
pub fn dressed(layer: &Layer) -> HashSet<usize> {
    let hints = layer.info.hints.iter();
    hints.filter(|h| glyphcraft_model::corner::is_corner(h) || glyphcraft_model::attach::is_attachment(h)).flat_map(hint_shapes).collect()
}

/// The layer of a glyph as a base outline: closed, non-empty paths, no components and nothing
/// attached to the paths ([`dressed`]).
pub fn base_outline(layer: &Layer) -> Option<(Vec<Contour>, usize)> {
    if !dressed(layer).is_empty() {
        return None;
    }
    let mut contours = Vec::new();
    let mut nodes = 0usize;
    for shape in &layer.shapes {
        match shape {
            Shape::Path(p) if p.closed && !p.nodes.is_empty() => {
                nodes = nodes.saturating_add(p.nodes.len());
                contours.push(contour(p));
            }
            Shape::Path(_) | Shape::Component(_) => return None,
            Shape::Image(_) | Shape::Raw(_) => {}
        }
    }
    (!contours.is_empty() && nodes <= MAX_PATTERN_NODES).then_some((contours, nodes))
}

// ── Placing components ──────────────────────────────────────────────────────────────────────────

/// The match's transform with its offset rounded to `grid` when every pattern node then still
/// has a node of its target contour within the tolerance.
pub fn rounded(m: &Match, pattern: &[Contour], target: &[Contour], grid: f64, tol: f64, work: &mut usize) -> Affine {
    if grid <= 0.0 || !grid.is_finite() {
        return m.transform;
    }
    let [a, b, c, d, e, f] = m.transform.as_coeffs();
    let r = Affine::new([a, b, c, d, (e / grid).round() * grid, (f / grid).round() * grid]);
    if r == m.transform {
        return m.transform;
    }
    for (pc, run) in pattern.iter().zip(&m.runs) {
        let Some(tc) = target.get(run.contour) else { return m.transform };
        let cost = pc.nodes.len().saturating_mul(tc.nodes.len());
        if *work < cost {
            return m.transform;
        }
        *work -= cost;
        let holds = pc.nodes.iter().all(|n| {
            let q = r * n.point;
            tc.nodes.iter().any(|t| (t.point - q).hypot() <= tol + EPSILON)
        });
        if !holds {
            return m.transform;
        }
    }
    r
}

/// A component of `glyph` placed by `affine`: a plain offset, an offset with a mirroring scale,
/// or a matrix, with the default automatic alignment ([`settle_alignment`] decides).
pub fn component(glyph: &str, affine: Affine) -> Component {
    let [a, b, c, d, e, f] = affine.as_coeffs();
    let mut out = Component::new(glyph, e, f);
    if (a, b, c, d) != (1.0, 0.0, 0.0, 1.0) {
        out.transform = if b == 0.0 && c == 0.0 && a.abs() == 1.0 && d.abs() == 1.0 {
            Transform::Decomposed { pos: (e, f), scale: (a, d), angle: 0.0, slant: (0.0, 0.0) }
        } else {
            Transform::Matrix([a, b, c, d, e, f])
        };
    }
    out
}

/// Turns automatic alignment off on the components at `created` (shape indices of `layer`) that
/// alignment would move by more than `tol`, and on all of them when it would change the width by
/// more than `tol` or cannot place them. A component turned off can change where the others go,
/// so the check repeats until nothing moves.
pub fn settle_alignment(font: &Font, glyph: &Glyph, layer: &mut Layer, created: &[usize], tol: f64, cache: &mut AnchorCache) {
    let disable = |layer: &mut Layer, i: usize| {
        if let Some(Shape::Component(c)) = layer.shapes.get_mut(i) {
            c.info.alignment = Alignment::Disabled;
        }
    };
    let offset = |shapes: &[Shape], i: usize| match shapes.get(i) {
        Some(Shape::Component(c)) => {
            let [.., e, f] = c.affine().as_coeffs();
            Some(Point::new(e, f))
        }
        _ => None,
    };
    for _ in 0..MAX_ALIGN_PASSES {
        let aligned = match glyphcraft_components::align::align_layer_cached(font, glyph, layer, cache) {
            Ok(Some(aligned)) => aligned,
            Ok(None) => return,
            Err(_) => break,
        };
        let moved: Vec<usize> = created
            .iter()
            .copied()
            .filter(|&i| {
                let on = matches!(layer.shapes.get(i), Some(Shape::Component(c)) if c.info.alignment != Alignment::Disabled);
                on && offset(&layer.shapes, i).zip(offset(&aligned.shapes, i)).is_some_and(|(was, now)| (now - was).hypot() > tol + EPSILON)
            })
            .collect();
        if moved.is_empty() {
            if (aligned.width - layer.width).abs() <= tol + EPSILON {
                return;
            }
            break;
        }
        for i in moved {
            disable(layer, i);
        }
    }
    for &i in created {
        disable(layer, i);
    }
}

/// `layer` with the paths of each entry replaced by its component, which takes
/// the place of the first of them (entries sharing a first path keep their order there). Also returns the new index of each
/// component, in entry order.
pub fn replace_paths(layer: &Layer, entries: &[(Vec<usize>, Component)]) -> (Layer, Vec<usize>) {
    let mut at_first: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    let mut gone: HashSet<usize> = HashSet::new();
    for (e, (shapes, _)) in entries.iter().enumerate() {
        if let Some(first) = shapes.iter().min() {
            at_first.entry(*first).or_default().push(e);
        }
        gone.extend(shapes.iter().copied());
    }
    let mut shapes = Vec::with_capacity(layer.shapes.len());
    let mut placed = vec![0usize; entries.len()];
    for (i, shape) in layer.shapes.iter().enumerate() {
        for &e in at_first.get(&i).map_or(&[][..], Vec::as_slice) {
            let Some((_, c)) = entries.get(e) else { continue };
            if let Some(slot) = placed.get_mut(e) {
                *slot = shapes.len();
            }
            shapes.push(Shape::Component(c.clone()));
        }
        if !gone.contains(&i) {
            shapes.push(shape.clone());
        }
    }
    let mut out = layer.clone();
    out.shapes = shapes;
    (out, placed)
}
