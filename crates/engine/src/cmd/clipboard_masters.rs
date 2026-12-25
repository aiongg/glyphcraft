//! Copied parts as every master draws them: `everyMaster` of `edit.copy` and `edit.cut`, and `edit.paste` as a step of a
//! `command.batch` with `everyMaster`.
//!
//! - A copy holds, beside the parts of the layer in hand, the same ones of every other layer that blends with it and is built
//!   the same: shapes and nodes by their place in the list, anchors by their name. It also names the masters of the font, by
//!   id and place on the axes, and says which layer is which ([`FragmentMasters`]).
//! - A paste gives each layer its own ([`Each`]) when the font has the same masters: the copy knows each of them, by its id
//!   and its place on the same axes. Ids alone don't say so, since fonts that have nothing to do with each other all begin at
//!   `m01`. The layer in hand gets its own as well, which is another than the copied one when the paste is made in another
//!   master.
//! - Those that take it are the layers that match the one in hand before the paste, as for every step that names parts by
//!   their place ([`super::every_master`]). What each gets does not depend on what the one in hand gets: a master may get
//!   something back that the one in hand never had.
//! - One of them for which the copy has no shapes, because the glyph was empty or built differently there or has a layer at a
//!   place where the copied one had none, is left alone and named. It never gets the shape of another. Only the layer in
//!   hand does, since the paste is made there: without shapes of its own it gets them as they were copied.
//! - A copy from a font with other masters, or one that holds the layer in hand alone, does not go by this rule: the paste
//!   adds to the layer it names, and `matchAdded` can carry that to the others.
//! - What is neither moved nor scaled goes back to the very coordinates it was copied from, also beside the grid.
//! - Corner, cap and segment components, brushes and hints on a copied path are no part of a copy and don't come back.
//! - An anchor that a master lacked is lacking there after the paste too.
//! - More than [`MAX_FRAGMENT_LAYERS`] masters, or more than [`MAX_OTHER_PARTS`] nodes, shapes and anchors in the other
//!   layers, are not copied: a copy then holds the layer in hand alone, and a cut that would go to all of them stays on that
//!   one, so that nothing is taken away that a paste could not give back.

use std::collections::HashSet;

use glyphcraft_interp::labels::layer_title;
use glyphcraft_io_svg::clipboard::{Fragment, FragmentLayer, FragmentMaster, FragmentMasters, FragmentPlace, FragmentShape, MAX_FRAGMENT_LAYERS};
use glyphcraft_model::axes::design_value;
use glyphcraft_model::{Anchor, AxisRule, Font, Glyph, Layer, LayerSide, Master};

use super::every_master::{blends_with, takers};
use super::node::differs;
use crate::params::Targets;

/// Most nodes, shapes and anchors a copy holds of the layers beside the one in hand, which are about 2.5 MB of text.
pub(super) const MAX_OTHER_PARTS: usize = 50_000;
/// How far two places on an axis may be from each other to count as the same, in design units.
const SAME_PLACE: f64 = 1e-6;

/// What the other layers of `glyph` that match `layer` have of the things `t` names, of which `own` are those of `layer`.
/// `None` for a layer that has no others: in a font with one master, on a background, in a kept version. An error says why a copy
/// can't hold them.
pub(super) fn others(font: &Font, glyph: &Glyph, layer: &Layer, t: &Targets, own: &Fragment) -> Result<Option<FragmentMasters>, String> {
    let source = t.side == LayerSide::Foreground && layer.is_source_layer() && font.masters.len() > 1;
    if !source || (own.shapes.is_empty() && own.anchors.is_empty()) {
        return Ok(None);
    }
    let matching: Vec<&Layer> = blends_with(glyph, layer).filter(|other| differs(other, layer, true).is_none()).collect();
    if font.masters.len() > MAX_FRAGMENT_LAYERS || matching.len() > MAX_FRAGMENT_LAYERS {
        return Err(format!("more than {MAX_FRAGMENT_LAYERS} masters are too many to copy at once"));
    }
    let names: HashSet<&str> = own.anchors.iter().map(|anchor| anchor.name.as_str()).collect();
    let lost = || "its master is not in the font".to_string();
    let mut layers = Vec::with_capacity(matching.len());
    let mut count = 0usize;
    for other in matching {
        let parts = other.parts(LayerSide::Foreground);
        let shapes = super::clipboard::picked(parts, t).shapes;
        let anchors: Vec<Anchor> = parts.anchors.iter().filter(|anchor| names.contains(anchor.name.as_str())).cloned().collect();
        count = count.saturating_add(size(&shapes)).saturating_add(anchors.len());
        if count > MAX_OTHER_PARTS {
            return Err("there is too much to copy it from all masters at once".into());
        }
        let copied = FragmentLayer { place: place_of(font, other).ok_or_else(lost)?, shapes, anchors };
        if !alike(&copied.shapes, &own.shapes) || !copied.is_sound() {
            return Err(format!("{} can't be copied with it", layer_title(font, other)));
        }
        layers.push(copied);
    }
    let master = |master: &Master| FragmentMaster { id: master.id.clone(), location: location_of(font, master) };
    Ok(Some(FragmentMasters {
        axes: font.axes.iter().map(|axis| axis.tag.clone()).collect(),
        masters: font.masters.iter().map(master).collect(),
        from: place_of(font, layer).ok_or_else(lost)?,
        layers,
    }))
}

fn size(shapes: &[FragmentShape]) -> usize {
    let nodes = |shape: &FragmentShape| match shape {
        FragmentShape::Path(path) => path.nodes.len().saturating_add(1),
        FragmentShape::Component(_) => 1,
    };
    shapes.iter().map(nodes).fold(0, usize::saturating_add)
}

/// Where `master` stands on each axis.
fn location_of(font: &Font, master: &Master) -> Vec<f64> {
    (0..font.axes.len()).map(|axis| design_value(&master.location, axis)).collect()
}

/// Where `layer` stands among the layers of its glyph; `None` when the font has no such master.
fn place_of(font: &Font, layer: &Layer) -> Option<FragmentPlace> {
    let mut place = place_at(font, &layer.master)?;
    place.layer = layer.id.clone();
    let finite = |value: Option<f64>| value.filter(|value| value.is_finite());
    for (at, own) in place.location.iter_mut().zip(&layer.info.attrs.coordinates) {
        *at = finite(*own).unwrap_or(*at);
    }
    place.axis_rules = layer.info.attrs.axis_rules.iter().map(|rule| AxisRule { min: finite(rule.min), max: finite(rule.max) }).collect();
    Some(place)
}

/// The place of the layer that `master` has or would have in a glyph.
fn place_at(font: &Font, master: &str) -> Option<FragmentPlace> {
    let found = font.masters.iter().find(|m| m.id == master)?;
    Some(FragmentPlace { layer: master.to_string(), master: master.to_string(), location: location_of(font, found), axis_rules: Vec::new() })
}

fn same_location(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() <= SAME_PLACE)
}

/// Whether `masters` are those of `font`: each one of the font is among them, at the same place on the same axes.
fn same_masters(font: &Font, masters: &FragmentMasters) -> bool {
    font.axes.iter().map(|axis| axis.tag.as_str()).eq(masters.axes.iter().map(String::as_str))
        && font.masters.iter().all(|master| {
            let here = location_of(font, master);
            masters.masters.iter().any(|m| m.id == master.id && same_location(&m.location, &here))
        })
}

/// Whether two lists of shapes are built the same.
fn alike(a: &[FragmentShape], b: &[FragmentShape]) -> bool {
    let same = |(a, b): (&FragmentShape, &FragmentShape)| match (a, b) {
        (FragmentShape::Path(a), FragmentShape::Path(b)) => {
            a.closed == b.closed && a.nodes.len() == b.nodes.len() && a.nodes.iter().zip(&b.nodes).all(|(a, b)| a.kind == b.kind)
        }
        (FragmentShape::Component(a), FragmentShape::Component(b)) => a.glyph == b.glyph,
        _ => false,
    };
    a.len() == b.len() && a.iter().zip(b).all(same)
}

/// The shapes and anchors that one layer gets.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Drawn {
    pub shapes: Vec<FragmentShape>,
    pub anchors: Vec<Anchor>,
}

/// A layer that matches the one in hand, or a master without a layer where there is nothing yet.
pub(super) struct Taker {
    pub layer: String,
    /// `None` when the copy has nothing for it.
    pub drawn: Option<Drawn>,
}

/// What each layer gets in a paste that gives every master its own.
pub(super) struct Each {
    /// For the layer in hand; `None` when the copy has nothing of its own for it.
    pub own: Option<Drawn>,
    pub others: Vec<Taker>,
}

impl Each {
    /// For a paste of `fragment` into the foreground of the layer `layer` of `name`; `None` when it does not go by this rule.
    pub fn of(font: &Font, fragment: &Fragment, name: &str, layer: &str) -> Option<Each> {
        let masters = fragment.masters.as_ref().filter(|masters| font.masters.len() > 1 && same_masters(font, masters))?;
        let glyph = font.glyph(name)?;
        let place = |id: &str| match glyph.layers.iter().find(|l| l.id == id) {
            Some(layer) => place_of(font, layer),
            None => place_at(font, id),
        };
        let hand = glyph.layers.iter().find(|l| l.id == layer).filter(|l| l.is_source_layer())?;
        let own = drawn_at(fragment, masters, &place_of(font, hand)?);
        let taker = |id: String| {
            let drawn = place(&id).and_then(|at| drawn_at(fragment, masters, &at));
            Taker { layer: id, drawn }
        };
        Some(Each { own, others: takers(font, name, layer).into_iter().map(taker).collect() })
    }
}

/// What the copy has for the layer that stands at `at`. A master's is found by the master. Any other is one at the same place, if
/// there are several the same one, else one of the same master.
fn drawn_at(fragment: &Fragment, masters: &FragmentMasters, at: &FragmentPlace) -> Option<Drawn> {
    let of_master = at.layer == at.master;
    let end = |a: Option<f64>, b: Option<f64>| match (a, b) {
        (Some(a), Some(b)) => (a - b).abs() <= SAME_PLACE,
        (a, b) => a.is_none() && b.is_none(),
    };
    let rules = |a: &[AxisRule], b: &[AxisRule]| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| end(a.min, b.min) && end(a.max, b.max));
    let stands = |place: &FragmentPlace| {
        let same = if of_master { place.layer == at.layer } else { place.layer != place.master };
        same && same_location(&place.location, &at.location) && rules(&place.axis_rules, &at.axis_rules)
    };
    let copied = std::iter::once((&masters.from, &fragment.shapes, &fragment.anchors));
    let all = copied.chain(masters.layers.iter().map(|layer| (&layer.place, &layer.shapes, &layer.anchors)));
    // Text from outside may say anything: what is not built as the rest would put the masters out of step.
    let found = all.filter(|(place, shapes, _)| stands(place) && alike(shapes, &fragment.shapes));
    let (_, shapes, anchors) = found.min_by_key(|(place, ..)| (place.layer != at.layer, place.master != at.master))?;
    Some(Drawn { shapes: shapes.clone(), anchors: anchors.clone() })
}

#[cfg(test)]
#[path = "clipboard_masters_tests.rs"]
mod tests;
