//! Which drawings of a glyph the calculation between the masters leaves out: those marked in the layer's user data, but never
//! one that a calculation starts from. There is one such master for each value of an axis with listed values, since such an
//! axis has nothing between its values.

use crate::alternates::normal_layer;
use crate::axes::{named_origin, same_continuous_values, same_discrete_values};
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

/// The master interpolation of the whole font starts from: the one the origin parameters name, else the first.
/// [`crate::axes::origin`] goes by the masters' names instead of the first.
pub fn start(font: &Font) -> Option<&Master> {
    named_origin(font).or_else(|| font.masters.first())
}

/// The master the calculation starts from at the values that the design location `at` has on the axes with listed values. A
/// variable font holds one of these values, and starts from the master that stands there like [`start`] on every other axis.
/// `None` where none does: nothing is calculated at these values.
pub fn start_at<'f>(font: &'f Font, at: &[f64]) -> Option<&'f Master> {
    let whole = start(font)?;
    if font.axes.iter().all(|axis| axis.values.is_empty()) {
        return Some(whole);
    }
    // Of two masters at one place it is the first, also where the origin parameters name the other.
    let from = whole.location.in_order(&font.axes);
    font.masters.iter().find(|m| {
        let own = m.location.in_order(&font.axes);
        same_discrete_values(font, &own, at) && same_continuous_values(font, &own, &from)
    })
}

/// Whether the master with the id `master` is the one the calculation starts from where it stands ([`start_at`]).
pub fn is_start(font: &Font, master: &str) -> bool {
    let own = font.masters.iter().find(|m| m.id == master);
    own.and_then(|m| start_at(font, &m.location.in_order(&font.axes))).is_some_and(|start| start.id == master)
}

/// Whether `layer` of `glyph` has no part in the calculation: it is marked, and is not the normal drawing of a master the
/// calculation starts from ([`is_start`]).
pub fn is_left_out(font: &Font, glyph: &Glyph, layer: &Layer) -> bool {
    let starts = || is_start(font, &layer.master) && normal_layer(glyph, &layer.master).is_some_and(|main| main.id == layer.id);
    is_inactive(layer) && !starts()
}
