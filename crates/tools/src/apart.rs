//! Which handles a small glyph leaves out: with little room only those of the selected nodes are drawn, and what is not
//! drawn is not hit.

use std::collections::BTreeSet;

use glyphcraft_geom::{NodeType, segments};
use glyphcraft_model::{Layer, Path, Shape};

use crate::selection::Selection;

/// The handles of `layer`, by shape and node, that belong to no selected node. The nodes of a selected handle count as
/// selected, so the handle opposite to one that is dragged stays. A handle that belongs to no node is never left out.
pub fn hidden_handles(layer: &Layer, selection: &Selection) -> BTreeSet<(usize, usize)> {
    let mut hidden = BTreeSet::new();
    for (shape, part) in layer.shapes.iter().enumerate() {
        let Shape::Path(path) = part else { continue };
        let owned = owners(path);
        let picked = |node: usize| selection.points.contains(&(shape, node));
        let held: BTreeSet<usize> = owned.iter().filter(|(handle, node)| picked(*handle) || picked(*node)).map(|(_, node)| *node).collect();
        let shown: BTreeSet<usize> = owned.iter().filter(|(_, node)| held.contains(node)).map(|(handle, _)| *handle).collect();
        hidden.extend(owned.iter().filter(|(handle, _)| !shown.contains(handle)).map(|(handle, _)| (shape, *handle)));
    }
    hidden
}

/// Each handle with the node it belongs to: of a cubic segment the first with its start and the second with its end; any
/// other handle with both.
pub(crate) fn owners(path: &Path) -> Vec<(usize, usize)> {
    let points = path.node_points();
    let mut out = Vec::new();
    for segment in segments(&points, path.closed) {
        let cubic = points.get(segment.end).is_some_and(|n| n.kind == NodeType::Curve);
        match segment.handles.as_slice() {
            [first, second] if cubic => out.extend([(*first, segment.start), (*second, segment.end)]),
            handles => out.extend(handles.iter().flat_map(|handle| [(*handle, segment.start), (*handle, segment.end)])),
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use glyphcraft_geom::Point;
    use glyphcraft_model::{Node, NodeKind};

    use super::*;
    use crate::hit::{Hit, hit_test};
    use crate::scene::Scene;
    use crate::selection::{Item, in_region};
    use crate::view::View;

    /// Two curves with the smooth node 3 between them, then a quadratic one with one handle.
    fn layer() -> Layer {
        let node = |x: f64, y: f64, kind| Node::new(x, y, kind);
        let (off, curve) = (NodeKind::OffCurve, NodeKind::Curve);
        let nodes = vec![
            node(0.0, 0.0, NodeKind::Line),
            node(0.0, 50.0, off),
            node(50.0, 100.0, off),
            node(100.0, 100.0, curve),
            node(150.0, 100.0, off),
            node(200.0, 50.0, off),
            node(200.0, 0.0, curve),
            node(250.0, -50.0, off),
            node(300.0, 0.0, NodeKind::QCurve),
        ];
        let mut layer = Layer::new("m01", 600.0);
        layer.shapes.push(Shape::Path(Path::new(false, nodes)));
        layer
    }

    fn picked(nodes: &[usize]) -> Selection {
        Selection::from_items(nodes.iter().map(|n| Item::Point(0, *n)))
    }

    #[test]
    fn only_the_handles_of_selected_nodes_stay() {
        let layer = layer();
        let hidden = |nodes: &[usize]| hidden_handles(&layer, &picked(nodes)).into_iter().map(|(_, n)| n).collect::<Vec<_>>();
        assert_eq!(hidden(&[]), [1, 2, 4, 5, 7]);
        assert_eq!(hidden(&[3]), [1, 5, 7], "both handles of a node");
        assert_eq!(hidden(&[4]), [1, 5, 7], "a selected handle keeps the one opposite");
        assert_eq!(hidden(&[8]), [1, 2, 4, 5], "one handle belongs to both ends");
    }

    #[test]
    fn a_hidden_handle_is_not_hit_and_comes_along_with_its_node() {
        let layer = layer();
        let mut scene = Scene::new("a", "m01", &layer);
        let at = |scene: &Scene<'_>| hit_test(scene, &View::default(), Point::new(150.0, 100.0), 4.0).map(|h| h.hit);
        assert_eq!(at(&scene), Some(Hit::Handle { shape: 0, node: 4 }));
        scene.hidden_handles = hidden_handles(&layer, &picked(&[]));
        assert!(!matches!(at(&scene), Some(Hit::Handle { .. })));
        let region = |scene: &Scene<'_>, x: [f64; 2]| {
            let corners = [Point::new(x[0], 90.0), Point::new(x[1], 90.0), Point::new(x[1], 110.0), Point::new(x[0], 110.0)];
            in_region(scene, &corners, false, false).points.into_iter().map(|(_, n)| n).collect::<Vec<_>>()
        };
        assert_eq!(region(&scene, [140.0, 160.0]), [0usize; 0], "nothing one sees is inside");
        assert_eq!(region(&scene, [90.0, 160.0]), [3, 4], "the node is inside");
    }
}
