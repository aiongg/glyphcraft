//! Part of `carried_on`: what more than one area uses of it.

use glyphcraft_model::Shape;
use serde_json::{Value, json};

/// The entry of a drawing that did not go all the way, as `limited` of a reply lists it.
pub fn limited(glyph: &str, layer: &str, share: f64) -> Option<Value> {
    (share < 1.0).then(|| json!({"glyph": glyph, "layer": layer, "share": share}))
}

/// Adds `list` to `reply` as `limited`, which it gets only when there are entries.
pub fn report(reply: &mut Value, list: Vec<Value>) {
    if let Some(o) = reply.as_object_mut().filter(|_| !list.is_empty()) {
        o.insert("limited".into(), Value::Array(list));
    }
}
