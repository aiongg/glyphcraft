//! The super-smooth nodes of paths that corners, caps and segment components become part of.
//!
//! A fit cuts the segments beside its node and rounds what it cuts, so it starts from the path as
//! the outline has it. A mark comes back where the node and the points its place depends on are as
//! they were: there the outline stays the same. The other nodes are ordinary, at the place where the
//! outline passed them.

use std::collections::BTreeSet;

use glyphcraft_geom::Point;

use crate::{Layer, Path, Shape};

/// A point by its exact coordinates.
type Place = (u64, u64);

fn place(p: Point) -> Place {
    (p.x.to_bits(), p.y.to_bits())
}

/// The on-curve node `at` with the four handles its effective place depends on; when it is not
/// between two curves, with the points beside it.
fn surroundings(path: &Path, at: usize) -> Option<(Place, Vec<Option<Place>>)> {
    let node = path.nodes.get(at).filter(|n| n.on_curve())?;
    let beside = match path.joint(at) {
        Some(j) => [j.before.p1, j.before.p2, j.after.p1, j.after.p2].map(|p| Some(place(p))).to_vec(),
        None => [-1, 1].map(|by| path.beside(at, by).map(|n| place(n.point()))).to_vec(),
    };
    Some((place(node.point()), beside))
}

/// The marks taken off the paths of a layer that a fit changes.
pub(crate) struct Marks {
    touched: BTreeSet<usize>,
    nodes: BTreeSet<(Place, Vec<Option<Place>>)>,
}

impl Marks {
    /// Turns the paths at `touched` (shape indices of `layer`) into what the outline has.
    pub(crate) fn take(layer: &mut Layer, touched: BTreeSet<usize>) -> Self {
        let mut nodes = BTreeSet::new();
        for &shape in &touched {
            let Some(Shape::Path(path)) = layer.shapes.get_mut(shape) else { continue };
            if !path.has_super_smooth() {
                continue;
            }
            let resolved = path.resolved().into_owned();
            let marked = path.nodes.iter().enumerate().filter(|(_, n)| n.is_super_smooth());
            nodes.extend(marked.filter_map(|(at, _)| surroundings(&resolved, at)));
            *path = resolved;
        }
        Self { touched, nodes }
    }

    /// Marks the nodes of `shapes`, the shapes after the fit, that are as they were. `kept` lists the
    /// indices the layer's own shapes had before, in order; what follows them was added by the fit.
    pub(crate) fn put_back(&self, shapes: &mut [Shape], kept: &[usize]) {
        if self.nodes.is_empty() {
            return;
        }
        for (i, shape) in shapes.iter_mut().enumerate() {
            let Shape::Path(path) = shape else { continue };
            if kept.get(i).is_some_and(|before| !self.touched.contains(before)) {
                continue;
            }
            let same = |at: &usize| surroundings(path, *at).is_some_and(|s| self.nodes.contains(&s));
            let marked: Vec<usize> = (0..path.nodes.len()).filter(same).collect();
            for at in marked {
                if let Some(node) = path.nodes.get_mut(at) {
                    node.set_super_smooth(true);
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "fitted_marks_tests.rs"]
mod tests;
