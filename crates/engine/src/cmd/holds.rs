//! Whether a change to one glyph leaves a component of another one without the anchor it stood on.
//!
//! A component stands on an anchor of what is before it on its layer, and that may offer an anchor of a glyph several
//! composites down. So a change is judged by its result: [`lost_hold`] lays a glyph out in the font before and after.

use glyphcraft_components::align;
use glyphcraft_model::{Font, Layer, Shape};

/// An aligned component that stood on an anchor and no longer does.
pub(super) struct Lost {
    /// The change gave it another glyph.
    pub swapped: bool,
    /// Its glyph after the change.
    pub part: String,
    pub anchor: String,
    /// What messages call the layer.
    pub layer: String,
}

/// The first aligned component of `glyph`, on a layer that counts in the font, that stood on an anchor in `before` and
/// does not in `after`. The layers hold the same shapes in the same order in both.
pub(super) fn lost_hold(before: &Font, after: &Font, glyph: &str) -> std::result::Result<Option<Lost>, String> {
    let (Some(was), Some(now)) = (before.glyph(glyph), after.glyph(glyph)) else { return Ok(None) };
    for old in was.layers.iter().filter(|l| !l.is_backup_layer()) {
        let Some(new) = now.layers.iter().find(|l| l.id == old.id) else { continue };
        // A layer that could not be laid out had nothing to lose.
        let held = align::held_by(before, was, old).unwrap_or_default();
        if held.is_empty() {
            continue;
        }
        let holds = align::held_by(after, now, new).map_err(|e| e.to_string())?;
        if let Some((shape, anchor)) = held.into_iter().find(|h| !holds.contains(h)) {
            let part = |layer: &Layer| match layer.shapes.get(shape) {
                Some(Shape::Component(c)) => c.glyph.clone(),
                _ => String::new(),
            };
            let now = part(new);
            return Ok(Some(Lost { swapped: part(old) != now, part: now, anchor, layer: layer_name(after, new) }));
        }
    }
    Ok(None)
}

/// What messages call `layer`: its master.
pub(super) fn layer_name(font: &Font, layer: &Layer) -> String {
    let master = font.masters.iter().find(|m| m.id == layer.master).map_or(layer.master.as_str(), |m| font.master_label(m));
    if layer.is_master_layer() { master.to_string() } else { format!("a layer of {master}") }
}
