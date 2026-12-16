//! Contour order and start points put back after an operation that rebuilds a layer's paths
//! (`path.removeOverlap`, the auditor's outline clean-up): model paths in and out of
//! [`po::contour_order`].

use glyphcraft_model::Path;
use glyphcraft_pathops::{self as po, OrderContour, OrderRule};

fn view(path: &Path) -> OrderContour {
    OrderContour { closed: path.closed, points: path.nodes.iter().map(|n| (n.x, n.y, n.on_curve())).collect() }
}

/// `paths` in the order of `original` by `rule`, each rotated to start where the path it is
/// matched to started.
pub(super) fn restore_order(paths: Vec<Path>, original: &[&Path], rule: OrderRule) -> Vec<Path> {
    let new: Vec<OrderContour> = paths.iter().map(view).collect();
    let old: Vec<OrderContour> = original.iter().map(|p| view(p)).collect();
    let order = po::contour_order(&new, &old, rule);
    let mut slots: Vec<Option<Path>> = paths.into_iter().map(Some).collect();
    order
        .into_iter()
        .filter_map(|(i, k)| {
            let mut path = slots.get_mut(i).and_then(Option::take)?;
            if k > 0 && k < path.nodes.len() {
                path.nodes.rotate_left(k);
            }
            Some(path)
        })
        .collect()
}
