//! Part of `cmd::every_master`: what only this area uses of it.

pub use glyphcraft_engine_base::cmd::every_master::*;

pub use super::clipboard_masters::Open;

use glyphcraft_interp::labels::layer_title;
use glyphcraft_model::{Font, Glyph, Layer, Shape};

use super::node::{Differs, differs};
use super::pathops::same_but_for_order;

/// The layers of `glyph` that take a step on its layer `own` which names parts by their place, also masters without a layer
/// where nothing is drawn yet.
pub(super) fn takers(font: &Font, glyph: &str, own: &str) -> Vec<String> {
    Part::of(font, glyph, own, Some(true), false).take
}

pub fn layer_of<'g>(glyph: &'g Glyph, id: &str) -> Option<&'g Layer> {
    glyph.layers.iter().find(|l| l.id == id)
}

/// [`differs`]; with `each_way`, for a step that puts the direction and the start of paths right, not when only these differ.
fn stands_apart(layer: &Layer, own: &Layer, lists: bool, each_way: bool) -> Option<Differs> {
    differs(layer, own, lists).filter(|_| !(each_way && same_but_for_order(&layer.shapes, &own.shapes)))
}

/// The layers of one glyph that a step is about.
pub struct Part {
    pub glyph: String,
    /// The layer in hand.
    pub own: String,
    /// Those that take the step as well.
    pub take: Vec<String>,
    /// Those that are built differently: the id, the name, and why.
    pub leave: Vec<(String, String, Differs)>,
}

impl Part {
    /// For a step on the layer `own` of `glyph`. `lists`: whether the step names parts by their place; `None` when it works
    /// whatever is drawn. With `each_way`, a layer takes part also when only the direction or the start of paths differs.
    pub fn of(font: &Font, glyph: &str, own: &str, lists: Option<bool>, each_way: bool) -> Part {
        let mut part = Part { glyph: glyph.to_string(), own: own.to_string(), take: Vec::new(), leave: Vec::new() };
        let Some(glyph) = font.glyph(glyph) else { return part };
        let Some(own) = layer_of(glyph, own) else { return part };
        for other in blends_with(glyph, own) {
            match lists.and_then(|lists| stands_apart(other, own, lists, each_way)) {
                None => part.take.push(other.id.clone()),
                Some(why) => part.leave.push((other.id.clone(), layer_title(font, other), why)),
            }
        }
        if own.info.attrs.axis_rules.is_empty() {
            for master in font.masters.iter().filter(|m| layer_of(glyph, &m.id).is_none()) {
                if own.shapes.is_empty() {
                    // Nothing is drawn yet: what is built is built in every master. Anchors alone make no drawing.
                    part.take.extend(lists.map(|_| master.id.clone()));
                } else {
                    part.leave.push((master.id.clone(), font.master_label(master).to_string(), Differs::Empty));
                }
            }
        }
        part
    }

    /// The layers `listed` of `glyph` by sets that match, the first of each in hand. `lists` and `each_way` as in [`Part::of`].
    pub fn listed(font: &Font, glyph: &str, listed: &[&str], lists: bool, each_way: bool) -> Vec<Part> {
        let Some(from) = font.glyph(glyph) else { return Vec::new() };
        let mut out: Vec<Part> = Vec::new();
        for layer in listed.iter().filter_map(|id| layer_of(from, id)).filter(|layer| layer.is_source_layer()) {
            let same = |part: &&mut Part| {
                let own = layer_of(from, &part.own);
                own.is_some_and(|own| own.info.attrs.axis_rules == layer.info.attrs.axis_rules && stands_apart(layer, own, lists, each_way).is_none())
            };
            match out.iter_mut().find(same) {
                Some(part) => part.take.push(layer.id.clone()),
                None => out.push(Part { glyph: glyph.to_string(), own: layer.id.clone(), take: Vec::new(), leave: Vec::new() }),
            }
        }
        out
    }
}
