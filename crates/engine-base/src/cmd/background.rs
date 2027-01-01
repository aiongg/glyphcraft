//! Part of `cmd::background`: what more than one area uses of it.

use std::collections::HashSet;

use glyphcraft_model::{Anchor, Layer, LayerSide, Shape};

/// A layer that had no background keeps none when it is left empty.
pub fn tidy_background(layer: &mut Layer, had: bool) {
    if !had && layer.info.background.as_ref().is_some_and(|b| b.is_empty()) {
        layer.info.background = None;
    }
}

pub fn other(side: LayerSide) -> LayerSide {
    match side {
        LayerSide::Foreground => LayerSide::Background,
        LayerSide::Background => LayerSide::Foreground,
        // Nothing goes from a mask into the outline.
        LayerSide::Mask | LayerSide::BackgroundMask => LayerSide::Background,
    }
}

// ── Selection to Background ─────────────────────────────────────────────────────────────────────

/// What a selection copies: shape indices and anchor names. `None` copies everything.
pub struct Pick {
    pub shapes: HashSet<usize>,
    pub anchors: HashSet<String>,
}

/// Copies the picked shapes and anchors of `from` to the other side, replacing what is there
/// unless `add`. Returns how many shapes and anchors were copied.
pub fn copy_side(layer: &mut Layer, from: LayerSide, pick: Option<&Pick>, add: bool) -> (usize, usize) {
    let had = layer.info.background.is_some();
    let src = layer.parts(from);
    let shapes: Vec<Shape> =
        src.shapes.iter().enumerate().filter(|(i, _)| pick.is_none_or(|p| p.shapes.contains(i))).map(|(_, s)| s.clone()).collect();
    let anchors: Vec<Anchor> = src.anchors.iter().filter(|a| pick.is_none_or(|p| p.anchors.contains(&a.name))).cloned().collect();
    let counts = (shapes.len(), anchors.len());
    let dst = layer.parts_mut(other(from));
    if !add {
        dst.shapes.clear();
        dst.anchors.clear();
    }
    dst.shapes.extend(shapes);
    for a in anchors {
        match dst.anchors.iter_mut().rfind(|e| e.name == a.name) {
            Some(existing) => *existing = a,
            None => dst.anchors.push(a),
        }
    }
    tidy_background(layer, had);
    counts
}
