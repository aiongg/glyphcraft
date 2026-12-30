//! A compiled font stores no smooth nodes: they are read off the outlines. Only the nodes' kind of join is set; no point
//! moves.

use glyphcraft_model::{Font, Glyph, Node, Path, Shape};

/// How far a point may be from where a smooth join would put it, in font units. A compiler rounds every point to a whole
/// unit, so the two sides of a join that was drawn smooth are rarely exactly in line.
const SMOOTH_TOLERANCE: f64 = 1.0;
/// The most a smooth join turns: a unit is much of a very short handle, and this keeps such a corner a corner.
const MOST_TURN_DEGREES: f64 = 5.0;

/// Whether the outline goes through node `at` without a corner: a curve ends or begins there, and turning the shorter side
/// by no more than [`SMOOTH_TOLERANCE`] puts both sides in line.
fn joins_smoothly(path: &Path, at: usize) -> bool {
    let count = path.nodes.len();
    let open_end = !path.closed && (at == 0 || at + 1 == count);
    let (Some(node), Some(before), Some(after)) =
        (path.nodes.get(at), path.nodes.get((at + count.saturating_sub(1)) % count.max(1)), path.nodes.get((at + 1) % count.max(1)))
    else {
        return false;
    };
    if open_end || !node.on_curve() || (before.on_curve() && after.on_curve()) {
        return false;
    }
    let from = |a: &Node, b: &Node| (b.x - a.x, b.y - a.y);
    let ((ix, iy), (ox, oy)) = (from(before, node), from(node, after));
    let (into, out) = (ix.hypot(iy), ox.hypot(oy));
    if !(into > 0.0 && out > 0.0) || ix * ox + iy * oy <= 0.0 {
        return false;
    }
    let sine = (ix * oy - iy * ox).abs() / (into * out);
    sine <= MOST_TURN_DEGREES.to_radians().sin() && sine * into.min(out) <= SMOOTH_TOLERANCE
}

/// The paths of a glyph's layer, each with its place among the shapes.
fn paths(glyph: &Glyph, layer: usize) -> impl Iterator<Item = (usize, &Path)> {
    let shapes = glyph.layers.get(layer).into_iter().flat_map(|layer| layer.shapes.iter().enumerate());
    shapes.filter_map(|(at, shape)| if let Shape::Path(path) = shape { Some((at, path)) } else { None })
}

/// Makes the nodes smooth where the outline is. A node of the masters is smooth only where it is in all of them, so that
/// no corner of one master turns smooth because it is flat in another.
pub(crate) fn mark(font: &mut Font) {
    for at in 0..font.glyphs.len() {
        let Some(glyph) = font.glyphs.as_arcs().get(at) else { continue };
        // By layer, shape and node.
        let mut smooth: Vec<(usize, usize, usize)> = Vec::new();
        for (layer, own) in glyph.layers.iter().enumerate() {
            for (shape, path) in paths(glyph, layer) {
                for node in (0..path.nodes.len()).filter(|&node| joins_smoothly(path, node)) {
                    let elsewhere = || {
                        glyph.layers.iter().filter(|other| other.is_source_layer()).all(|other| match other.shapes.get(shape) {
                            Some(Shape::Path(twin)) if twin.nodes.len() == path.nodes.len() => joins_smoothly(twin, node),
                            _ => true,
                        })
                    };
                    if !own.is_source_layer() || elsewhere() {
                        smooth.push((layer, shape, node));
                    }
                }
            }
        }
        if smooth.is_empty() {
            continue;
        }
        let Some(mut glyph) = font.glyphs.get_mut_at(at) else { continue };
        for (layer, shape, node) in smooth {
            let shape = glyph.layers.get_mut(layer).and_then(|layer| layer.shapes.get_mut(shape));
            if let Some(Shape::Path(path)) = shape
                && let Some(node) = path.nodes.get_mut(node)
            {
                node.smooth = true;
            }
        }
    }
}
