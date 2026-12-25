//! The layers of a single-master font on the axes of the font it is merged into
//! (`font.mergeFontsToMasters`), and the intermediate layers that glyphs brought together from two
//! fonts, or from two states of one, cannot both keep where they are.
//!
//! Intermediate coordinates and alternate ranges belong to the font's own axes, and component
//! locations and interpolation curves go by axis tag. An axis carries over when the merged
//! font has one of its tag and the font's master is at the same design coordinate on it: only then
//! do the other coordinates mean the same there.

use std::sync::Arc;

use glyphcraft_interp::places::Places;
use glyphcraft_interp::sources::{is_inactive, set_inactive};
use glyphcraft_model::alternates::in_plain_form;
use glyphcraft_model::axes::design_value;
use glyphcraft_model::{Axes, Axis, AxisId, AxisRule, Font, Glyph, Layer, LayerAttrs, Master, Missing, PerAxis, Shape};

use super::axis_refs::{TagEdit, edit_glyphs};

/// Most glyphs a warning names; the rest are counted.
const MAX_NAMED_GLYPHS: usize = 8;

/// Two design coordinates this close are one.
const SAME_COORDINATE: f64 = 1e-9;

/// A font fitted to the merged font's axes.
pub(super) struct Fitted {
    pub font: Font,
    /// How many intermediate and alternate layers became backup layers.
    pub set_aside: usize,
    /// How many layers have a component that was drawn at a location the merged font cannot state.
    pub moved_components: usize,
}

/// Makes backup layers of the intermediate layers in `layers`, all of one glyph, that stand where a
/// layer of a master or an earlier intermediate layer does; how many there were.
pub(super) fn set_aside_crowded(places: &Places, layers: &mut [Layer]) -> usize {
    let crowded = places.crowded(layers, |_| true);
    for &i in &crowded {
        if let Some(layer) = layers.get_mut(i) {
            layer.info.attrs.coordinates.clear();
            layer.info.attrs.axis_rules.clear();
        }
    }
    crowded.len()
}

/// Leaves the intermediate layers among the `copied` ones in `layers`, all of one glyph, out of
/// interpolation where another source of the glyph stands; whether there were any that took part.
/// Tell the user with [`left_out`].
pub(crate) fn leave_out_crowded(places: &Places, layers: &mut [Layer], copied: impl Fn(&Layer) -> bool) -> bool {
    let mut any = false;
    for i in places.crowded(layers, copied) {
        if let Some(layer) = layers.get_mut(i)
            && !is_inactive(layer)
        {
            set_inactive(layer, true);
            any = true;
        }
    }
    any
}

/// Leaves the intermediate layers that a merge into `a`, with the result `font`, put where another source of
/// their glyph stands out of interpolation, whether the layer came or a master did. A glyph that was so in
/// `a` already stays as it is. → the warnings, one for masters that came to one place included.
pub(crate) fn settle_places(a: &Font, font: &mut Font) -> Vec<String> {
    let (before, places) = (Places::of(a), Places::of(font));
    let mut settled: Vec<String> = Vec::new();
    for gi in 0..font.glyphs.len() {
        let was_so = |g: &Arc<Glyph>| a.glyph(&g.name).is_some_and(|old| Arc::ptr_eq(old, g)) && !before.crowded(&g.layers, |_| true).is_empty();
        if !font.glyphs.as_arcs().get(gi).is_some_and(|g| !places.crowded(&g.layers, |_| true).is_empty() && !was_so(g)) {
            continue;
        }
        if let Some(mut g) = font.glyphs.get_mut_at(gi)
            && leave_out_crowded(&places, &mut g.layers, |_| true)
        {
            settled.push(g.name.clone());
        }
    }
    let mut warnings: Vec<String> = left_out(&settled).into_iter().collect();
    if !font.axes.is_empty() {
        for (i, m) in font.masters.iter().enumerate() {
            let new = |other: &&Master| places.together(&m.id, &other.id) && !before.together(&m.id, &other.id);
            if let Some(other) = font.masters.iter().take(i).find(new) {
                let (one, two) = (font.master_label(other), font.master_label(m));
                warnings.push(format!(
                    "masters `{one}` and `{two}` are at one place now: glyphs do not interpolate until one of them is moved or removed"
                ));
            }
        }
    }
    warnings
}

/// The warning about the `glyphs` [`leave_out_crowded`] changed.
pub(crate) fn left_out(glyphs: &[String]) -> Option<String> {
    let named = named_glyphs(glyphs)?;
    Some(format!("intermediate layers of {named} stand where another source of the glyph does: they are left out of interpolation"))
}

/// The warning about `glyphs` that were added from another font without all their intermediate and alternate layers.
pub(crate) fn stayed_behind(glyphs: &[String]) -> Option<String> {
    let named = named_glyphs(glyphs)?;
    Some(format!("intermediate or alternate layers of {named} are left out: the axes or masters of the two fonts do not go together"))
}

/// The warning about the `glyphs` [`set_aside_crowded`] changed.
pub(super) fn set_aside(glyphs: &[String]) -> Option<String> {
    let named = named_glyphs(glyphs)?;
    Some(format!("intermediate layers of {named} stand where another source of the glyph does: they are backup layers now"))
}

/// The first of `glyphs` by name and how many more there are; `None` without glyphs.
pub(super) fn named_glyphs(glyphs: &[String]) -> Option<String> {
    if glyphs.is_empty() {
        return None;
    }
    let mut named = glyphs.iter().take(MAX_NAMED_GLYPHS).map(|n| format!("`{n}`")).collect::<Vec<_>>().join(", ");
    let more = glyphs.len().saturating_sub(MAX_NAMED_GLYPHS);
    if more > 0 {
        named.push_str(&format!(" and {more} more"));
    }
    Some(named)
}

/// Whether `attrs`, of a layer whose master stands at `own` on `axes`, say something on one of them that is not among `from`: the layer
/// sits, or applies, somewhere on an axis that does not carry over.
fn leaves(attrs: &LayerAttrs, (axes, own): (&[Axis], &[f64]), from: &[Option<usize>]) -> bool {
    (0..axes.len()).filter(|&i| !from.contains(&Some(i))).any(|i| {
        let away = attrs.coordinates.at_place(axes, i).is_some_and(|v| (v - design_value(own, i)).abs() > SAME_COORDINATE);
        away || attrs.axis_rules.at_place(axes, i) != AxisRule::default()
    })
}

/// Says on the axes `to` what `attrs`, of a layer whose master stands at `own` on `axes`, say of a place on those; `from` is the place in
/// `axes` of each of `to`, `None` for one that does not carry over. `false`, and nothing changes, where the layer sits, or applies,
/// somewhere on an axis that does not carry over.
pub(crate) fn say_on(attrs: &mut LayerAttrs, (axes, own): (&[Axis], &[f64]), to: &Axes, from: &[Option<usize>]) -> bool {
    if leaves(attrs, (axes, own), from) {
        return false;
    }
    attrs.coordinates = to.at(carried_list(&attrs.coordinates, axes, from));
    attrs.axis_rules = to.at(carried_list(&attrs.axis_rules, axes, from));
    true
}

/// What a layer has per axis said on the axes of a font being made, whose axis at each place is the one `from` gives of `axes`. An
/// intermediate or alternate layer stays one.
fn carried<T: Missing<AxisId> + PartialEq>(old: &PerAxis<T>, axes: &[Axis], from: &[Option<usize>]) -> PerAxis<T> {
    PerAxis::as_read(carried_list(old, axes, from))
}

fn carried_list<T: Missing<AxisId> + PartialEq>(old: &PerAxis<T>, axes: &[Axis], from: &[Option<usize>]) -> Vec<T> {
    if old.is_empty() {
        return Vec::new();
    }
    let value = |(place, own): (usize, &Option<usize>)| own.map_or_else(|| T::missing(place), |own| old.at_place(axes, own));
    let mut list: Vec<T> = from.iter().enumerate().map(value).collect();
    while list.len() > 1 && list.last().is_some_and(|last| *last == T::missing(list.len() - 1)) {
        list.pop();
    }
    if list.is_empty() {
        list.push(T::missing(0));
    }
    list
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
    let carries = |i: usize| from.contains(&Some(i));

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

    let mut tags: Vec<(&str, Option<usize>)> = Vec::new();
    for (i, axis) in font.axes.iter().enumerate().filter(|(i, _)| !carries(*i)) {
        tags.push((&axis.tag, Some(i)));
    }
    // A location left over on an axis the font does not have starts to count on a new one.
    for axis in axes.iter().filter(|a| font.axes.iter().all(|o| o.tag != a.tag)) {
        tags.push((&axis.tag, None));
    }
    let elsewhere = |layer: &Layer| {
        layer.shapes.iter().any(|shape| {
            let Shape::Component(c) = shape else { return false };
            let Some(at) = c.location() else { return false };
            tags.iter().any(|(tag, i)| i.is_some_and(|i| at.get(*tag).is_some_and(|v| (v - design_value(&own, i)).abs() > SAME_COORDINATE)))
        })
    };
    let moved_components = out.glyphs.iter().flat_map(|g| g.layers.iter()).filter(|l| elsewhere(l)).count();
    for (tag, _) in &tags {
        edit_glyphs(&mut out, TagEdit::Remove { tag });
    }
    Fitted { font: out, set_aside, moved_components }
}
