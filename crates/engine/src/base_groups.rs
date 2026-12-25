//! The kerning groups of a letter that Add Accent adds: those of the letter it is built of, so that it is kerned from the
//! start. A letter that was there keeps what it has, also when that is no group. The other commands that build composites
//! leave a new glyph without groups, as the reference app does.
//!
//! - The left group is that of the first letter it is built of, the right one that of the last part that is not a mark: a dž
//!   in one glyph has the left side of d and the right side of z. The groups above and below come from a base that is the
//!   only one.
//! - On a side where a mark reaches past the advance width in any master, the letter gets none: ď and ľ do not end where d
//!   and l do, and their pairs would push the next letter into the caron. What is drawn is measured, along the italic angle
//!   in a slanted master, and [`MAX_OVERHANG`] does not count.
//! - Above, it gets none where a mark is drawn higher than its letters, and below none where one is drawn lower, in any
//!   master and by more than [`MAX_OVERHANG`]: é does not end where e does, ş not where s does.
//! - The edges above and below are those of the vertical advance in a master where the base states a height, as a kana does in
//!   a font for vertical text: が ends where か does while its mark stays inside. The box stands where a build puts it
//!   ([`GlobalMetrics::vertical_box`]). It is the base's, since a letter that is added states no height of its own. In a master
//!   where the base states none, or 0, as a UFO without one is read, the edges are those of what the base draws.
//! - A master in which the letters or the mark have nothing drawn says nothing. So a letter whose base or mark is empty in
//!   every master gets all groups of its base, and keeps them when the drawing comes later.
//! - A side on which the base has no group gets none.

use std::collections::HashMap;

use glyphcraft_compile::drawing::stated_vertical;
use glyphcraft_compile::info::GlobalMetrics;
use glyphcraft_components::compose::is_mark;
use glyphcraft_geom::{Affine, Rect, Shape as _};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Component, Font, Glyph, KernGroups, Layer, Shape};
use glyphcraft_spacing::measure::slant_at;

/// How far a mark may reach past an edge and the side still counts as the base's, in ems.
const MAX_OVERHANG: f64 = 0.01;

/// The metrics of the masters of one font by their ids, each read when a letter first needs it.
pub(crate) type MasterMetrics = HashMap<String, Option<GlobalMetrics>>;

/// The groups of `letter`, a glyph of `font` as it is drawn there: none when it is not built of components alone, the first of
/// them a letter. `metrics` is empty at first and the same for all letters of `font`.
pub(crate) fn groups_of(font: &Font, data: &GlyphData, letter: &Glyph, metrics: &mut MasterMetrics) -> KernGroups {
    let parts = letter.layers.iter().find(|l| l.is_source_layer() && !l.shapes.is_empty()).and_then(components).unwrap_or_default();
    if parts.first().is_none_or(|c| is_mark(font, data, &c.glyph)) {
        return KernGroups::default();
    }
    let bases: Vec<&KernGroups> =
        parts.iter().filter(|c| !is_mark(font, data, &c.glyph)).filter_map(|c| font.glyph(&c.glyph)).map(|g| &g.kern_groups).collect();
    let past = marks_reach_past(font, data, letter, metrics);
    let only = if let [only] = bases.as_slice() { Some(*only) } else { None };
    KernGroups {
        left: bases.first().filter(|_| !past.left).and_then(|g| g.left.clone()),
        right: bases.last().filter(|_| !past.right).and_then(|g| g.right.clone()),
        top: only.filter(|_| !past.top).and_then(|g| g.top.clone()),
        bottom: only.filter(|_| !past.bottom).and_then(|g| g.bottom.clone()),
    }
}

/// The shapes of `layer`, when all are components.
fn components(layer: &Layer) -> Option<Vec<&Component>> {
    layer.shapes.iter().map(|s| if let Shape::Component(c) = s { Some(c) } else { None }).collect()
}

/// The sides on which a mark of a glyph reaches past the edge.
#[derive(Default)]
struct Past {
    left: bool,
    right: bool,
    top: bool,
    bottom: bool,
}

/// The top and the bottom of the vertical advance of the glyph `base` in the master `master`, where it states a height.
fn stated_box(font: &Font, base: &str, master: &str, metrics: &mut MasterMetrics) -> Option<(f64, f64)> {
    let (height, origin) = stated_vertical(font, font.glyph(base)?, master);
    let height = height.filter(|h| *h > 0.0)?;
    let of_master = metrics.entry(master.to_string()).or_insert_with(|| GlobalMetrics::of_master(font, master).ok());
    Some(of_master.as_ref()?.vertical_box(Some(height), origin))
}

/// Where a mark of `glyph` reaches past its advance width, or above and below past the height its base states or what its
/// letters draw, in any master.
fn marks_reach_past(font: &Font, data: &GlyphData, glyph: &Glyph, metrics: &mut MasterMetrics) -> Past {
    let slack = MAX_OVERHANG * f64::from(font.units_per_em);
    let mut past = Past::default();
    for layer in glyph.layers.iter().filter(|l| l.is_source_layer()) {
        // A point at height `y` is measured from where a line at the italic angle stands there.
        let at_baseline = slant_at(font, glyph, layer, 0.0);
        let slope = slant_at(font, glyph, layer, 1.0) - at_baseline;
        let upright = Affine::new([1.0, 0.0, -slope, 1.0, -at_baseline, 0.0]);
        let drawn = |c: &Component| -> Option<Rect> {
            let mut outline = font.component_outline(c, &layer.master).ok().filter(|path| !path.elements().is_empty())?;
            outline.apply_affine(upright);
            Some(outline.bounding_box())
        };
        let parts = components(layer).unwrap_or_default();
        let (marks, letters): (Vec<&Component>, Vec<&Component>) = parts.into_iter().partition(|c| is_mark(font, data, &c.glyph));
        let Some(ink) = letters.iter().copied().filter_map(drawn).reduce(|a, b| a.union(b)) else { continue };
        let stated = if let [base] = letters.as_slice() { stated_box(font, &base.glyph, &layer.master, metrics) } else { None };
        let (top, bottom) = stated.unwrap_or((ink.y1, ink.y0));
        for mark in marks.into_iter().filter_map(drawn) {
            past.left |= mark.x0 < -slack;
            past.right |= mark.x1 > layer.width + slack;
            past.top |= mark.y1 > top + slack;
            past.bottom |= mark.y0 < bottom - slack;
        }
    }
    past
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    /// Add Accent knows no letter of two; the rule holds for one all the same.
    #[test]
    fn a_letter_built_of_two_has_the_left_group_of_the_first_and_the_right_group_of_the_last() {
        let data = GlyphData::new().unwrap();
        let mut font = Font::new("Two");
        for name in ["d", "z"] {
            let side = |side: &str| Some(format!("{name}.{side}"));
            font.glyph_mut(name).unwrap().kern_groups =
                KernGroups { left: side("left"), right: side("right"), top: side("top"), bottom: side("bottom") };
        }
        font.add_glyph("caroncomb", vec![0x30C], 0.0).unwrap();
        let of = |parts: &[&str]| {
            let mut glyph = Glyph::new("letter");
            let mut layer = Layer::new(font.masters.first().unwrap().id.as_str(), 1000.0);
            layer.shapes = parts.iter().map(|part| Shape::Component(Component::new(*part, 0.0, 0.0))).collect();
            glyph.layers.push(layer);
            let groups = groups_of(&font, &data, &glyph, &mut MasterMetrics::new());
            [groups.left, groups.right, groups.top, groups.bottom].map(Option::unwrap_or_default)
        };
        assert_eq!(of(&["d", "z", "caroncomb"]), ["d.left", "z.right", "", ""]);
        assert_eq!(of(&["z", "caroncomb"]), ["z.left", "z.right", "z.top", "z.bottom"]);
        assert_eq!(of(&["caroncomb"]), [""; 4], "a mark alone is no letter");
    }
}
