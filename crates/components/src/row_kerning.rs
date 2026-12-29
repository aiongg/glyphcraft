//! The kerning between the letters of a glyph that stand in a row (`components.multipleBasesSetSideBySide`).
//!
//! Contract:
//! - The value is the one the pair has in a line of text ([`pair_value`]): exceptions before groups, and a linked master's from
//!   the master it follows. Contexts don't count.
//! - Two letters of a right-to-left script take the right-to-left pairs. The row runs from left to right, so the later one is
//!   the first letter of the pair.
//! - On a layer at a location between the masters the value is interpolated there; a master without the pair counts 0.
//! - A part that is mirrored or turned shows another side than the pair is made for, so it has no kerning. Its size and slant
//!   change nothing.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_glyphdata::GlyphData;
use glyphcraft_model::pair_kerning::{Direction, GroupSide, pair_value};
use glyphcraft_model::{Component, Font, Glyph, KernTable, Layer, Shape, glyph_props, side_group};

use crate::align::{in_range, plan_layer};
use crate::propagate::{AnchorCache, layer_location, location_sources};

/// A part turned by less than this counts as upright.
const UPRIGHT: f64 = 1e-6;

/// The kerning that one layer has between its letters.
pub(crate) struct RowKerning<'a> {
    font: &'a Font,
    master: &'a str,
    /// Where the layer is between the masters, by axis tag; `None` on any other layer.
    location: Option<BTreeMap<String, f64>>,
}

impl<'a> RowKerning<'a> {
    /// The kerning on `layer`; `None` when there is none: the font has no pairs, or the layer not two components.
    pub(crate) fn of(font: &'a Font, layer: &'a Layer) -> Option<Self> {
        let pairs = !font.kerning.ltr.is_empty() || !font.kerning.rtl.is_empty();
        if !pairs || layer.shapes.iter().filter(|s| matches!(s, Shape::Component(_))).nth(1).is_none() {
            return None;
        }
        Some(Self { font, master: &layer.master, location: layer_location(font, layer) })
    }

    /// How far the letter `after` stands from the end of the letter `before` it in the row.
    pub(crate) fn between(&self, data: &GlyphData, before: &Component, after: &Component) -> f64 {
        if !(is_upright(before) && is_upright(after)) {
            return 0.0;
        }
        let (Some(before), Some(after)) = (self.font.glyph(&before.glyph), self.font.glyph(&after.glyph)) else { return 0.0 };
        let right_to_left = |glyph: &Glyph| glyph_props(glyph, data, true).direction.as_deref() == Some("RTL");
        let (direction, first, second) = if !self.font.kerning.rtl.is_empty() && (right_to_left(before) || right_to_left(after)) {
            (Direction::Rtl, after, before)
        } else {
            (Direction::Ltr, before, after)
        };
        let value = |master: &str| pair_value(self.font, direction, master, first, second).unwrap_or(0.0);
        let found = self.location.as_ref().and_then(|at| self.interpolated(at, &value)).unwrap_or_else(|| value(self.master));
        if in_range(found) { found } else { 0.0 }
    }

    /// What `value` gives for the masters, interpolated at `location`; `None` when the masters cannot be interpolated there.
    fn interpolated(&self, location: &BTreeMap<String, f64>, value: &dyn Fn(&str) -> f64) -> Option<f64> {
        // The values are weighed as the widths of a glyph with a layer for each master are.
        let mut lent = Glyph::new("kerning");
        lent.layers = self.font.masters.iter().map(|m| Layer::new(m.id.clone(), value(&m.id))).collect();
        if lent.layers.iter().all(|l| l.width == 0.0) {
            return Some(0.0);
        }
        let sources = location_sources(self.font, &lent, location, self.master).ok()??;
        let values: Vec<Vec<f64>> = sources.layers.iter().map(|l| vec![l.width]).collect();
        sources.model.interpolate(&sources.at, &values).ok()?.first().copied().filter(|v| v.is_finite())
    }
}

/// Whether `c` stands as its glyph is drawn, but for its size and slant.
fn is_upright(c: &Component) -> bool {
    let [a, b, _, d, ..] = c.affine().as_coeffs();
    a > 0.0 && d > 0.0 && b.abs() < UPRIGHT
}

/// Glyphs and groups named by pairs.
#[derive(Default)]
struct Sides<'a> {
    glyphs: HashSet<&'a str>,
    groups: HashSet<&'a str>,
}

impl<'a> Sides<'a> {
    fn add(&mut self, stored: &'a str) {
        match side_group(stored) {
            Some(group) => self.groups.insert(group),
            None => self.glyphs.insert(stored),
        };
    }

    fn name(&self, glyph: &Glyph) -> bool {
        let in_group = || [GroupSide::Left, GroupSide::Right].iter().any(|side| side.of(&glyph.kern_groups).is_some_and(|g| self.groups.contains(g)));
        self.glyphs.contains(glyph.name.as_str()) || in_group()
    }
}

/// The pairs that may have another value, by their sides.
#[derive(Default)]
struct Pairs<'a> {
    firsts: Sides<'a>,
    seconds: Sides<'a>,
}

impl<'a> Pairs<'a> {
    /// Adds the pairs that `old` and `new` store otherwise.
    fn add_differing(&mut self, old: &'a KernTable, new: &'a KernTable) {
        let empty = Vec::new();
        for (from, to) in [(old, new), (new, old)] {
            for pairs in &from.0 {
                let other = to.0.iter().find(|m| m.master == pairs.master).map_or(&empty, |m| &m.firsts);
                if pairs.firsts == *other {
                    continue;
                }
                let by_first: HashMap<&str, &Vec<(String, f64)>> = other.iter().map(|f| (f.first.as_str(), &f.seconds)).collect();
                for first in &pairs.firsts {
                    let seconds = by_first.get(first.first.as_str());
                    if seconds.is_some_and(|seconds| **seconds == first.seconds) {
                        continue;
                    }
                    let known: HashMap<&str, f64> = seconds.into_iter().flat_map(|s| s.iter()).map(|(second, v)| (second.as_str(), *v)).collect();
                    for (second, value) in &first.seconds {
                        if known.get(second.as_str()) != Some(value) {
                            self.firsts.add(&first.first);
                            self.seconds.add(second);
                        }
                    }
                }
            }
        }
    }
}

/// The layers of `new` with two letters in the row whose kerning is another one than in `old`: the glyph's name and the layers'
/// ids. A pair, a group of one of the letters or the master that a master follows may have changed. `changed` is the glyphs that
/// differ. The layers are the same in both fonts: one that is not is aligned for its own change.
pub(crate) fn kerned_layers(old: &Font, new: &Font, data: &GlyphData, changed: &[String]) -> Vec<(String, HashSet<String>)> {
    let mut pairs = Pairs::default();
    if !Arc::ptr_eq(&old.kerning, &new.kerning) {
        pairs.add_differing(&old.kerning.ltr, &new.kerning.ltr);
        pairs.add_differing(&old.kerning.rtl, &new.kerning.rtl);
    }
    let regrouped: HashSet<&str> = changed
        .iter()
        .filter(|name| old.glyph(name).zip(new.glyph(name)).is_some_and(|(was, now)| was.kern_groups != now.kern_groups))
        .map(String::as_str)
        .collect();
    let sources = |font: &Font| -> Vec<(String, Option<String>)> {
        font.masters.iter().map(|m| (m.id.clone(), glyphcraft_model::link::metrics_source(font, &m.id).map(|s| s.id.clone()))).collect()
    };
    let relinked = !Arc::ptr_eq(&old.masters, &new.masters) && sources(old) != sources(new);
    let some_pair = !pairs.firsts.glyphs.is_empty() || !pairs.firsts.groups.is_empty();
    if !some_pair && regrouped.is_empty() && !relinked {
        return Vec::new();
    }
    let may_differ = |layer: &Layer| {
        let parts = || {
            layer.shapes.iter().filter_map(|s| match s {
                Shape::Component(c) => new.glyph(&c.glyph),
                _ => None,
            })
        };
        parts().nth(1).is_some()
            && (relinked
                || parts().any(|g| regrouped.contains(g.name.as_str()))
                || (parts().any(|g| pairs.firsts.name(g)) && parts().any(|g| pairs.seconds.name(g))))
    };
    let (mut before, mut after) = (AnchorCache::new(data), AnchorCache::new(data));
    let mut out = Vec::new();
    for glyph in new.glyphs.iter().filter(|g| !g.info.locked) {
        let Some(was) = old.glyph(&glyph.name) else { continue };
        let ids: HashSet<String> = glyph
            .layers
            .iter()
            .filter(|layer| may_differ(layer))
            .filter(|layer| {
                let Some(own) = was.layers.iter().find(|l| l.id == layer.id) else { return false };
                kerning_in(old, was, own, &mut before) != kerning_in(new, glyph, layer, &mut after)
            })
            .map(|layer| layer.id.clone())
            .collect();
        if !ids.is_empty() {
            out.push((glyph.name.clone(), ids));
        }
    }
    out
}

/// The kerning before each component of `layer` that stands in the row; `None` for a layer that is not laid out.
fn kerning_in(font: &Font, glyph: &Glyph, layer: &Layer, cache: &mut AnchorCache) -> Option<Vec<f64>> {
    let plan = plan_layer(font, glyph, layer, cache).ok()??;
    Some(plan.parts.iter().filter(|p| p.in_row).map(|p| p.kerning).collect())
}
