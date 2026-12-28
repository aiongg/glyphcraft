//! 5.2.3 A path that is opened alone, from the canvas or from its row in *Layers*.

use glyphcraft_kit::engine::model::fc_keys::CONTOUR_NAME;
use glyphcraft_kit::engine::model::{Family, Shape};
use glyphcraft_kit::state::{Alone, Tab};

/// What a person called the shape, else `Path 1` and so on by its place among `shapes`.
fn name(index: usize, shape: &Shape) -> String {
    let own = match shape {
        Shape::Path(path) => path.extra.get(Family::Native, CONTOUR_NAME).and_then(|name| name.as_str()),
        _ => None,
    };
    own.filter(|name| !name.trim().is_empty()).map_or_else(|| format!("Path {}", index.saturating_add(1)), str::to_owned)
}

/// Opens the path `index` of the drawing with these `shapes` alone and selects it; `false` when it is no path or is locked.
pub fn path(tab: &mut Tab, shapes: &[Shape], index: usize) -> bool {
    let Some(shape @ Shape::Path(path)) = shapes.get(index) else { return false };
    if path.info.locked {
        return false;
    }
    let others = shapes.iter().enumerate().filter(|(at, _)| *at != index).map(|(_, shape)| shape.id()).collect();
    tab.go_alone(name(index, shape), others);
    tab.selection.clear();
    tab.selection.points.extend((0..path.nodes.len()).map(|node| (index, node)));
    true
}

/// The places, among `shapes`, of what is open alone: the path, and what was drawn since.
pub fn own(alone: &Alone, shapes: &[Shape]) -> Vec<usize> {
    shapes.iter().enumerate().filter(|(_, shape)| !alone.others.contains(&shape.id())).map(|(at, _)| at).collect()
}
