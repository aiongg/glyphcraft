//! Part of `cmd::merged_layers`: what only this area uses of it.

pub use glyphcraft_engine_base::cmd::merged_layers::*;

use glyphcraft_model::alternates::in_plain_form;
use glyphcraft_model::axes::design_value;
use glyphcraft_model::{Axis, AxisId, Font, Layer, Missing, PerAxis, Shape};

use super::axis_refs::{TagEdit, edit_glyphs};

/// A font fitted to the merged font's axes.
pub(super) struct Fitted {
    pub font: Font,
    /// How many intermediate and alternate layers became backup layers.
    pub set_aside: usize,
    /// How many layers have a component that was drawn at a location the merged font cannot state.
    pub moved_components: usize,
}

/// What a layer has per axis said on the axes of a font being made, whose axis at each place is the one `from` gives of `axes`. An
/// intermediate or alternate layer stays one.
fn carried<T: Missing<AxisId> + PartialEq>(old: &PerAxis<T>, axes: &[Axis], from: &[Option<usize>]) -> PerAxis<T> {
    PerAxis::as_read(carried_list(old, axes, from))
}

/// `font` with what its layers say on its own axes said on `axes`, where its master sits at
/// `location`. A layer that sits, or applies, somewhere on an axis that does not carry over becomes a
/// backup layer.
pub(super) fn fit(font: &Font, axes: &[Axis], location: &[f64]) -> Fitted {
    // Each master layer holds the main design, so that only alternate layers have ranges to lose.
    let mut out = in_plain_form(font).unwrap_or_else(|| font.clone());
    let own: Vec<f64> = font.masters.first().map(|m| m.location.in_order(&font.axes).into_owned()).unwrap_or_default();
    let from: Vec<Option<usize>> = axes
        .iter()
        .zip(location)
        .map(|(axis, at)| font.axes.iter().position(|a| a.tag == axis.tag).filter(|&i| (design_value(&own, i) - at).abs() <= SAME_COORDINATE))
        .collect();

    let mut set_aside = 0usize;
    for gi in 0..out.glyphs.len() {
        let special = |l: &Layer| !l.info.attrs.coordinates.is_empty() || !l.info.attrs.axis_rules.is_empty();
        if !out.glyphs.as_arcs().get(gi).is_some_and(|g| g.layers.iter().any(special)) {
            continue;
        }
        let Some(mut g) = out.glyphs.get_mut_at(gi) else { continue };
        for layer in g.layers.iter_mut().filter(|l| special(l)) {
            let main = layer.is_master_layer();
            let attrs = &mut layer.info.attrs;
            if leaves(attrs, (&*font.axes, own.as_slice()), &from) {
                set_aside = set_aside.saturating_add(usize::from(!main));
                attrs.coordinates.clear();
                attrs.axis_rules.clear();
            } else {
                attrs.coordinates = carried(&attrs.coordinates, &font.axes, &from);
                attrs.axis_rules = carried(&attrs.axis_rules, &font.axes, &from);
            }
        }
    }

    let tags = tags_left(&font.axes, axes, &from);
    let moved_components = out.glyphs.iter().flat_map(|g| g.layers.iter()).filter(|l| drawn_elsewhere(l, &tags, &own)).count();
    for (tag, _) in &tags {
        edit_glyphs(&mut out, TagEdit::Remove { tag });
    }
    Fitted { font: out, set_aside, moved_components }
}
