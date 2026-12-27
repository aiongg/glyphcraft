//! Part of `cmd::node::matching`: what only this area uses of it.

pub use glyphcraft_engine_base::cmd::node::matching::*;

use glyphcraft_model::{Layer, LayerPartsMut, LayerSide, Shape};

use super::signature;
use crate::Result;
use crate::params::Params;

/// The undo label of the command of `p`, whose one-layer form is labelled `base`.
pub fn undo_label(p: &Params, base: &str) -> String {
    if all_masters(p) { format!("{base} in All Masters") } else { base.to_string() }
}

/// What `matchLayers` does with a layer when another one of its glyph is edited.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LayerMatch {
    /// It is the edited layer.
    Edited,
    /// It takes the same edits.
    Matched,
    /// It is left alone, for `reason`; `named` when a command lists it in `skipped`.
    LeftAlone { reason: String, named: bool },
}

/// What `matchLayers` does with `layer` while `side` of `edited`, a layer of the same glyph, is edited.
pub fn layer_match(layer: &Layer, edited: &Layer, side: LayerSide) -> LayerMatch {
    let left = |reason: &str, named: bool| LayerMatch::LeftAlone { reason: reason.into(), named };
    if layer.id == edited.id {
        LayerMatch::Edited
    } else if side != LayerSide::Foreground {
        left("the background is edited on its own", false)
    } else if !edited.is_source_layer() {
        left("the edited layer is not a master, intermediate or alternate layer", false)
    } else if !layer.is_source_layer() {
        left("it is not a master, intermediate or alternate layer", false)
    } else {
        match difference(layer.parts(side), &signature(edited.parts(side)), &[]) {
            None => LayerMatch::Matched,
            Some(reason) => LayerMatch::LeftAlone { reason, named: is_named(layer, side) },
        }
    }
}

/// The path at `shape` of a matched layer.
pub(super) fn path_at<'a>(parts: &'a mut LayerPartsMut, shape: usize) -> std::result::Result<&'a mut glyphcraft_model::Path, String> {
    match parts.shapes.get_mut(shape) {
        Some(Shape::Path(path)) => Ok(path),
        _ => Err(format!("shape {shape} is not a path")),
    }
}
