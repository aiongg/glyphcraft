//! The kerning groups of a new glyph that is built of others: those of its parts, so that it is kerned from the start. Every
//! command that makes a glyph of components goes by it: Add Glyphs, Add to Font, Generate, Create Composite, Component from
//! Selection, Add Accent, small caps, superscripts and constructions. A copy has the groups of its original. The reference app
//! leaves this to the user.
//!
//! - A glyph gets them when it is first built. One that was there keeps what it has, also when that is no group, unless it is
//!   [`blank`]: added when the font lacked its parts, and waiting for them.
//! - The left group is that of the letter that stands leftmost, the right one that of the rightmost: a dž in one glyph has the
//!   left side of d and the right side of z. Where they stand counts, not their order: letters that are written from right to
//!   left are joined by their anchors, the first one on the right. The groups above and below come from a base that is the only
//!   one.
//! - A letter that is scaled, turned, mirrored or raised gives none: its side is another one. Where several letters end at one
//!   side, they give a group only when all have it.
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
//!   every master gets all groups of its base, and keeps them when the drawing comes later. Nor does a master in which one of
//!   the letters has no layer.
//! - A side on which the base has no group gets none.

use std::collections::{HashMap, HashSet};

use glyphcraft_compile::info::GlobalMetrics;
use glyphcraft_components::compose::is_mark;
use glyphcraft_geom::{Affine, Rect, Shape as _};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::link::stated_vertical;
use glyphcraft_model::{Component, Font, Glyph, KernGroups, Layer, Shape};
use glyphcraft_spacing::measure::slant_at;

use crate::{Result, work};

/// How far a mark may reach past an edge and the side still counts as the base's, in ems. Letters that end this near to each
/// other end at the same side.
const MAX_OVERHANG: f64 = 0.01;
/// The most by which the scale and turn of a component differ from none, as files round them.
const AS_DRAWN: f64 = 1e-4;

/// The metrics of the masters of one font by their ids, each read when a letter first needs it.
pub(crate) type MasterMetrics = HashMap<String, Option<GlobalMetrics>>;

/// The groups of `letter`, a glyph of `font` as it is drawn there: none when it is not built of components alone, the first of
/// them a letter. `metrics` is empty at first and the same for all letters of `font`.
pub(crate) fn groups_of(font: &Font, data: &GlyphData, letter: &Glyph, metrics: &mut MasterMetrics) -> KernGroups {
    let mut drawn = letter.layers.iter().filter(|l| l.is_master_layer() && !l.shapes.is_empty()).filter_map(|l| of_letters(font, data, l));
    let Some(mut groups) = drawn.next() else { return KernGroups::default() };
    for other in drawn {
        // A side that is another letter's in another master is nobody's.
        for (group, other) in sides(&mut groups).into_iter().zip([other.left, other.right, other.top, other.bottom]) {
            if *group != other {
                *group = None;
            }
        }
    }
    if groups.is_empty() {
        return groups;
    }
    let past = marks_reach_past(font, data, letter, metrics);
    for (group, past) in sides(&mut groups).into_iter().zip([past.left, past.right, past.top, past.bottom]) {
        if past {
            *group = None;
        }
    }
    groups
}

fn sides(groups: &mut KernGroups) -> [&mut Option<String>; 4] {
    [&mut groups.left, &mut groups.right, &mut groups.top, &mut groups.bottom]
}

/// A letter that a layer is built of, from its origin to its advance width.
struct Standing<'f> {
    from: f64,
    to: f64,
    /// `None` when its sides are not those of the glyph.
    groups: Option<&'f KernGroups>,
}

/// The groups that the letters of `layer` give its four sides, whatever its marks do; `None` when one of them has no layer for
/// its master, so that where it ends is not known.
fn of_letters(font: &Font, data: &GlyphData, layer: &Layer) -> Option<KernGroups> {
    let parts = components(layer).unwrap_or_default();
    if parts.first().is_none_or(|c| is_mark(font, data, &c.glyph)) {
        return Some(KernGroups::default());
    }
    let letters: Vec<&Component> = parts.into_iter().filter(|c| !is_mark(font, data, &c.glyph)).collect();
    if letters.iter().filter_map(|c| font.glyph(&c.glyph)).any(|g| g.layer(&layer.master).is_none()) {
        return None;
    }
    let slack = MAX_OVERHANG * f64::from(font.units_per_em);
    let stands = |c: &&Component| {
        let [xx, yx, xy, yy, x, y] = c.affine().as_coeffs();
        let glyph = font.glyph(&c.glyph);
        let end = x + xx * glyph.and_then(|g| g.layer(&layer.master)).map_or(0.0, |l| l.width);
        let as_drawn = [xx - 1.0, yx, xy, yy - 1.0].iter().all(|by| by.abs() <= AS_DRAWN) && y.abs() <= slack;
        Standing { from: x.min(end), to: x.max(end), groups: glyph.filter(|_| as_drawn).map(|g| &g.kern_groups) }
    };
    let letters: Vec<Standing> = letters.iter().map(stands).collect();
    let from = letters.iter().map(|l| l.from).fold(f64::INFINITY, f64::min);
    let to = letters.iter().map(|l| l.to).fold(f64::NEG_INFINITY, f64::max);
    let only = if let [only] = letters.as_slice() { only.groups } else { None };
    Some(KernGroups {
        left: shared(letters.iter().filter(|l| l.from <= from + slack).map(|l| l.groups?.left.as_ref())),
        right: shared(letters.iter().filter(|l| l.to >= to - slack).map(|l| l.groups?.right.as_ref())),
        top: only.and_then(|g| g.top.clone()),
        bottom: only.and_then(|g| g.bottom.clone()),
    })
}

/// The group that all of `groups` are.
fn shared<'g>(mut groups: impl Iterator<Item = Option<&'g String>>) -> Option<String> {
    let first = groups.next()??;
    groups.all(|other| other == Some(first)).then(|| first.clone())
}

/// Whether `glyph` waits to be built: nothing is drawn in a master, and it is in no group.
pub(crate) fn blank(glyph: &Glyph) -> bool {
    glyph.kern_groups.is_empty() && glyph.layers.iter().filter(|l| l.is_master_layer()).all(|l| l.shapes.is_empty())
}

/// Puts each of `names`, glyphs of `font` that were just built, into the groups of its parts, unless it is in one. A glyph that
/// is a part of another goes first, so that ế has the groups that ê has from e.
pub(crate) fn join(font: &mut Font, data: &GlyphData, names: &[String]) -> Result<()> {
    let mut metrics = MasterMetrics::new();
    let mut open: HashSet<&str> = names.iter().map(String::as_str).collect();
    let mut round: Vec<&str> = names.iter().map(String::as_str).collect();
    // Each round is one level of components; glyphs that were built hold no circle.
    while !round.is_empty() {
        let (before, mut later) = (open.len(), Vec::new());
        for name in round {
            work::check()?;
            let Some(glyph) = font.glyph(name).filter(|g| g.kern_groups.is_empty()) else {
                open.remove(name);
                continue;
            };
            let waits = glyph.layers.iter().flat_map(|l| &l.shapes).any(|s| matches!(s, Shape::Component(c) if open.contains(c.glyph.as_str())));
            if waits {
                later.push(name);
                continue;
            }
            let groups = groups_of(font, data, glyph, &mut metrics);
            open.remove(name);
            if !groups.is_empty() {
                font.glyph_mut(name)?.kern_groups = groups;
            }
        }
        if open.len() == before {
            break;
        }
        round = later;
    }
    Ok(())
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

    use glyphcraft_model::Transform;

    use super::*;

    #[test]
    fn a_letter_built_of_several_has_the_groups_of_those_that_stand_at_its_sides() {
        let data = GlyphData::new().unwrap();
        let mut font = Font::new("Two");
        for name in ["d", "z"] {
            let side = |side: &str| Some(format!("{name}.{side}"));
            font.glyph_mut(name).unwrap().kern_groups =
                KernGroups { left: side("left"), right: side("right"), top: side("top"), bottom: side("bottom") };
        }
        font.add_glyph("caroncomb", vec![0x30C], 0.0).unwrap();
        let place = |x: f64, y: f64| Transform::translate(x, y);
        let of = |parts: &[(&str, Transform)]| {
            let mut glyph = Glyph::new("letter");
            let mut layer = Layer::new(font.masters.first().unwrap().id.as_str(), 1000.0);
            layer.shapes = parts
                .iter()
                .map(|(part, transform)| Shape::Component(Component { transform: *transform, ..Component::new(*part, 0.0, 0.0) }))
                .collect();
            glyph.layers.push(layer);
            let groups = groups_of(&font, &data, &glyph, &mut MasterMetrics::new());
            [groups.left, groups.right, groups.top, groups.bottom].map(Option::unwrap_or_default)
        };
        // The letters of the font are 600 wide.
        let (at, next, caron) = (place(0.0, 0.0), place(600.0, 0.0), ("caroncomb", place(0.0, 0.0)));
        let mirrored = Transform::Matrix([-1.0, 0.0, 0.0, 1.0, 600.0, 0.0]);
        let small = Transform::Matrix([0.5, 0.0, 0.0, 0.5, 600.0, 0.0]);
        #[allow(clippy::type_complexity)]
        let cases: [(&[(&str, Transform)], [&str; 4], &str); 11] = [
            (&[("d", at), ("z", next), caron], ["d.left", "z.right", "", ""], "side by side"),
            (&[("d", next), ("z", at)], ["z.left", "d.right", "", ""], "the first on the right, as letters written from right to left"),
            (&[("z", at), caron], ["z.left", "z.right", "z.top", "z.bottom"], "one letter"),
            (&[caron], [""; 4], "a mark alone is no letter"),
            (&[("d", at), ("d", place(0.0, 400.0))], [""; 4], "two that end at one side, one of them raised"),
            (&[("d", at), ("d", at)], ["d.left", "d.right", "", ""], "two that end at one side, in one group"),
            (&[("d", at), ("z", at)], [""; 4], "two that end at one side, in two groups"),
            (&[("d", mirrored)], [""; 4], "mirrored"),
            (&[("d", at), ("z", small)], ["d.left", "", "", ""], "the last one is scaled"),
            (&[("d", at), ("missing", place(100.0, 0.0))], ["d.left", "d.right", "", ""], "a part the font lacks, inside"),
            (&[("missing", at)], [""; 4], "a part the font lacks"),
        ];
        for (parts, wanted, what) in cases {
            assert_eq!(of(parts), wanted, "{what}");
        }
    }
}
