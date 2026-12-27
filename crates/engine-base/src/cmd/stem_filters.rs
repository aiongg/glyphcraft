//! Part of `cmd::stem_filters`: what more than one area uses of it.

use glyphcraft_geom::{Point, Shape as _};
use glyphcraft_model::{Layer, NodeKind, Path, Shape};
use glyphcraft_pathops::{Contour, Node as PNode, NodeKind as PKind};

use super::*;

/// Most stem-detection work (segment visits of ink tests, 15 to 50 ns each) one filter command does across all its
/// glyphs and layers. Past it the command fails and changes nothing.
pub const MAX_STEM_FILTER_WORK: usize = 1_000_000_000;

/// The paths of `layer` as contours, the shape index of each, and the (shape, node)
/// address of every node; a node's tag is its index in that list.
pub fn layer_contours(layer: &Layer) -> (Vec<Contour>, Vec<usize>, Vec<(usize, usize)>) {
    let (mut contours, mut slots, mut sources) = (Vec::new(), Vec::new(), Vec::new());
    for (si, shape) in layer.shapes.iter().enumerate() {
        let Shape::Path(path) = shape else { continue };
        let nodes = path
            .nodes
            .iter()
            .enumerate()
            .map(|(ni, n)| {
                sources.push((si, ni));
                PNode { point: Point::new(n.x, n.y), kind: pkind(n.kind), smooth: n.smooth, tag: Some(sources.len() - 1) }
            })
            .collect();
        contours.push(Contour::new(path.closed, nodes));
        slots.push(si);
    }
    (contours, slots, sources)
}

fn pkind(k: NodeKind) -> PKind {
    match k {
        NodeKind::Line => PKind::Line,
        NodeKind::Curve => PKind::Curve,
        NodeKind::QCurve => PKind::QCurve,
        NodeKind::OffCurve => PKind::OffCurve,
    }
}
