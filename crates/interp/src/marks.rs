//! Super-smooth nodes on a layer made by interpolation.
//!
//! The sources are interpolated as the outline has them, so the result holds ordinary nodes, each
//! where its outline passes ([`glyphcraft_model::super_smooth`]). A layer or master that is made from
//! it gets the marks of its sources back where they do not change what was shown there.

use glyphcraft_model::{Layer, Path, Shape};

/// The furthest, in font units, a mark may move the outline from the interpolated node.
pub const MAX_SHIFT: f64 = 0.5;

/// Marks the nodes of `layer`, interpolated from `sources`, that are super-smooth on one of them.
/// A node whose effective place on `layer` lies more than [`MAX_SHIFT`] away stays ordinary; one
/// without an effective place is marked, as it does not move. Paths correspond by their index and
/// nodes by their place from the start node; a source's path of another structure has no say. Returns
/// how many nodes stay ordinary.
pub fn put_back(layer: &mut Layer, sources: &[&Layer]) -> usize {
    let mut ordinary = 0usize;
    for (i, shape) in layer.shapes.iter_mut().enumerate() {
        let Shape::Path(path) = shape else { continue };
        let of = |source: &&Layer| -> Vec<usize> {
            let Some(Shape::Path(from)) = source.shapes.get(i) else { return Vec::new() };
            if !from.has_super_smooth() || !from.same_structure(path) {
                return Vec::new();
            }
            let to = from.counterparts(path);
            from.nodes.iter().enumerate().filter(|(_, n)| n.is_super_smooth()).filter_map(|(at, _)| to(at)).collect()
        };
        let mut marked: Vec<usize> = sources.iter().flat_map(of).collect();
        marked.sort_unstable();
        marked.dedup();
        for at in marked {
            if stays(path, at) {
                if let Some(node) = path.nodes.get_mut(at) {
                    node.set_super_smooth(true);
                }
            } else {
                ordinary = ordinary.saturating_add(1);
            }
        }
    }
    ordinary
}

/// Whether the outline passes the node `at` where it stands, or near enough, once it is marked.
fn stays(path: &Path, at: usize) -> bool {
    let Some(node) = path.nodes.get(at) else { return false };
    if node.is_super_smooth() {
        return true;
    }
    match path.effective_place(at) {
        Ok(to) => (to - node.point()).hypot() <= MAX_SHIFT,
        Err(_) => true,
    }
}

#[cfg(test)]
#[path = "marks_tests.rs"]
mod tests;
