//! Which drawings of a glyph the calculation between the masters leaves out: those marked in the layer's user data, but never
//! the one every calculation starts from.

use crate::alternates::normal_layer;
use crate::axes::named_origin;
use crate::fc_keys::SOURCE_INACTIVE;
use crate::plist::Value;
use crate::{Font, Glyph, Layer, Master};

/// Whether `layer` is marked as left out of interpolation.
pub fn is_inactive(layer: &Layer) -> bool {
    match layer.info.user_data.get(SOURCE_INACTIVE) {
        Some(Value::Number(n)) => n.value().as_f64() != 0.0,
        Some(Value::Bool(on)) => *on,
        Some(Value::String(s)) => s.as_str() == "1",
        _ => false,
    }
}

/// The master interpolation starts from: the one the origin parameters name, else the first.
/// [`crate::axes::origin`] goes by the masters' names instead of the first.
pub fn start(font: &Font) -> Option<&Master> {
    named_origin(font).or_else(|| font.masters.first())
}

/// Whether `layer` of `glyph` has no part in the calculation: it is marked, and is not the normal drawing at [`start`].
pub fn is_left_out(font: &Font, glyph: &Glyph, layer: &Layer) -> bool {
    let starts = || start(font).and_then(|m| normal_layer(glyph, &m.id)).is_some_and(|main| main.id == layer.id);
    is_inactive(layer) && !starts()
}
