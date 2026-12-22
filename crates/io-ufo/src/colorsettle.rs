//! Which colour layers of a glyph go to the font-wide colour layer list, settled before the list
//! is written so that every entry can be read back.
//!
//! The reader leaves an entry as user data when its glyph has palette layers from UFO layers too
//! (`colorLayerMapping`), and when the entry paints a glyph whose own entry it could not read. So,
//! per glyph and master:
//!
//! - a full-colour layer that paints another glyph's colour layers stays in the list only when
//!   that glyph has a full-colour layer in the list and the uses form no cycle; any other becomes
//!   a UFO layer, or for a master layer an outline without its colours;
//! - palette layers read from the list stay in it while the list can hold every palette layer of
//!   the glyph; when one no longer fits (it was drawn over, say), all of them become UFO layers of
//!   the mapping, which holds them as well;
//! - beside a full-colour layer in the list, palette layers go to the list too: as a pair where
//!   the list has a form for it, else painted by a `PaintGlyph` with their palette entry. One the
//!   list cannot hold (it has anchors, a stroke or no shapes) becomes a UFO layer without a
//!   palette entry, because the mapping would keep the entry from being read, and ufo2ft reads no
//!   mapping in a font with a list.
//!
//! What such a UFO layer was, a full-colour layer or a palette layer and its entry, is in our own
//! layer key ([`crate::ownkeys`]). A master layer has no such key: its full colour is lost.
//!
//! [`settle`] makes these changes on a copy of the font, so that [`crate::colorkeys::listed`] and
//! [`crate::colorglyphs::expand_glyph`] decide by the layer alone.

use std::collections::{HashMap, HashSet};

use glyphcraft_model::{Color, Family, Font, Glyph, Layer, PaletteEntry, Shape};
use glyphcraft_plist::Value;

use crate::colorglyphs::{full_color_in, full_color_layer, single_component, splits};
use crate::colorkeys::{MARK, MAX_COLR_DEPTH, Scope, paintable, pair};

/// `font` as [`settle`] leaves it, and how many layers it changed in a way a reader of the files
/// notices.
#[derive(Default)]
pub(crate) struct Settled {
    /// `None` when no layer changes.
    pub font: Option<Font>,
    /// Master layers taken off the list with the glyphs they paint.
    pub uncoloured: usize,
    /// Palette layers read from the list that become UFO layers.
    pub unlisted: usize,
}

/// Settles the colour layers of `font` for the list.
pub(crate) fn settle(font: &Font) -> Settled {
    let mut out = Settled::default();
    let coloured: Vec<usize> = (0..font.glyphs.len())
        .filter(|&i| font.glyphs.as_arcs().get(i).is_some_and(|g| g.layers.iter().any(|l| l.info.attrs.full_color || marked_palette(l))))
        .collect();
    if coloured.is_empty() {
        return out;
    }
    let uncoloured = unpaintable(font, &coloured);
    let mut copy: Option<Font> = None;
    for at in coloured {
        let Some(g) = font.glyphs.as_arcs().get(at) else { continue };
        if let Some(new) = settle_glyph(font, g, &|layer| uncoloured.contains(&(at, layer)), &mut out)
            && let Some(mut slot) = copy.get_or_insert_with(|| font.clone()).glyphs.get_mut_at(at)
        {
            *slot = new;
        }
    }
    out.font = copy;
    out
}

fn marked_palette(l: &Layer) -> bool {
    l.info.attrs.color_palette.is_some() && l.extra.get(Family::Ufo, MARK).is_some()
}

/// What the palette layers of one glyph in one master become.
#[derive(Default)]
struct Group {
    /// A full-colour layer is in the list.
    full: bool,
    /// A palette layer is in the list.
    marked: bool,
    /// A palette layer has no form as a pair.
    unpaired: bool,
}

fn settle_glyph(font: &Font, g: &Glyph, uncoloured: &dyn Fn(usize) -> bool, out: &mut Settled) -> Option<Glyph> {
    // A pair of the glyph itself is an entry no reader takes.
    let paired = |l: &Layer| pair(font, l).is_some_and(|(name, _)| name != g.name);
    // An alternate layer is written as a glyph of its own, not as a layer of this one.
    let palette = |l: &Layer| !l.is_master_layer() && l.info.attrs.color_palette.is_some() && l.info.attrs.axis_rules.is_empty();
    let mut groups: HashMap<&str, Group> = HashMap::new();
    for (i, l) in g.layers.iter().enumerate() {
        if !uncoloured(i) && painted_glyphs(font, l).is_some() {
            groups.entry(&l.master).or_default().full = true;
        } else if palette(l) {
            let group = groups.entry(&l.master).or_default();
            if paired(l) {
                group.marked |= marked_palette(l);
            } else {
                group.unpaired = true;
            }
        }
    }
    let mut new = g.clone();
    let mut changed = false;
    for (i, (l, was)) in new.layers.iter_mut().zip(&g.layers).enumerate() {
        if uncoloured(i) {
            l.info.attrs.full_color = false;
            if was.is_master_layer() {
                out.uncoloured = out.uncoloured.saturating_add(1);
            }
            changed = true;
            continue;
        }
        let (Some(group), Some(entry)) = (groups.get(was.master.as_str()).filter(|_| palette(was)), was.info.attrs.color_palette) else { continue };
        if group.full || group.marked && !group.unpaired {
            if paired(was) {
                if !marked_palette(was) {
                    l.extra.insert(Family::Ufo, MARK, Value::Bool(true));
                    changed = true;
                }
                continue;
            }
            let index = match entry {
                PaletteEntry::Index(i) => i,
                PaletteEntry::Foreground => u16::MAX,
            };
            l.info.attrs.color_palette = None;
            changed = true;
            if paints(font, g, was) {
                l.info.attrs.full_color = true;
                for s in &mut l.shapes {
                    let fill = Some(Color::Palette { index, alpha: 1.0 });
                    match s {
                        Shape::Path(p) => p.info.attrs.fill_color = fill,
                        Shape::Component(c) => c.info.attrs.fill_color = fill,
                        Shape::Image(_) | Shape::Raw(_) => {}
                    }
                }
            } else {
                l.info.attrs.full_color = false;
                l.info.name = Some(format!("color.{index}"));
                l.extra.remove(Family::Ufo, MARK);
            }
        } else if group.marked && marked_palette(was) {
            l.extra.remove(Family::Ufo, MARK);
            out.unlisted = out.unlisted.saturating_add(1);
            changed = true;
        }
    }
    changed.then_some(new)
}

/// Whether the list can hold the palette layer `l` of `g` as shapes painted with its palette entry.
fn paints(font: &Font, g: &Glyph, l: &Layer) -> bool {
    let a = &l.info.attrs;
    !a.full_color
        && a.coordinates.is_empty()
        && l.anchors.is_empty()
        && match l.shapes.as_slice() {
            [] => false,
            // Painted in place; the glyph itself is painted by its master layer only.
            [Shape::Component(c)] => {
                c.info.attrs.is_empty() && c.glyph != g.name && font.glyph(&c.glyph).is_some() && c.transform.affine().is_finite()
            }
            shapes => shapes.iter().all(|s| match s {
                Shape::Path(p) => p.info.attrs.is_empty(),
                Shape::Component(c) => c.info.attrs.is_empty(),
                Shape::Image(_) | Shape::Raw(_) => false,
            }),
        }
}

/// The glyphs whose colour layers the full-colour layer `l` paints (`PaintColrGlyph`), as
/// [`crate::colorkeys`] and [`crate::colorglyphs`] write it; `None` when `l` is not a full-colour
/// layer that goes to the list.
fn painted_glyphs<'a>(font: &Font, l: &'a Layer) -> Option<Vec<&'a str>> {
    if !full_color_layer(l) || !l.is_master_layer() && !l.anchors.is_empty() {
        return None;
    }
    let coloured = |name: &str| font.glyph(name).is_some_and(|g| full_color_in(g, &l.master));
    if !l.is_master_layer() && single_component(l) {
        let Some(Shape::Component(c)) = l.shapes.first() else { return None };
        font.glyph(&c.glyph)?;
        let plain = c.info.attrs.fill_color.is_none() && c.info.attrs.gradient.is_none();
        return Some(if plain && coloured(&c.glyph) { vec![c.glyph.as_str()] } else { Vec::new() });
    }
    splits(l).then(|| {
        l.shapes
            .iter()
            .filter_map(|s| match s {
                Shape::Component(c) if c.info.attrs.is_empty() && coloured(&c.glyph) => Some(c.glyph.as_str()),
                _ => None,
            })
            .collect()
    })
}

/// The full-colour layers, by the positions of glyph and layer, that paint a glyph without a
/// full-colour layer in the list, or lead back to their own glyph. `glyphs` are the glyphs with
/// colour layers.
fn unpaintable(font: &Font, glyphs: &[usize]) -> HashSet<(usize, usize)> {
    let _boxes = Scope::enter();
    let mut painted: HashSet<usize> = HashSet::new();
    for l in glyphs.iter().filter_map(|&i| font.glyphs.as_arcs().get(i)).flat_map(|g| g.layers.iter()) {
        painted.extend(painted_glyphs(font, l).into_iter().flatten().filter_map(|name| font.glyphs.position(name)));
    }
    let mut out = HashSet::new();
    if painted.is_empty() {
        return out;
    }
    for m in font.masters.iter() {
        let mut walk = Walk { font, master: &m.id, painted: &painted, heights: HashMap::new(), refused: HashSet::new() };
        for &i in glyphs {
            walk.visit(i, 0);
        }
        out.extend(walk.refused);
    }
    out
}

/// One master's walk over the glyphs that paint each other.
struct Walk<'a> {
    font: &'a Font,
    master: &'a str,
    painted: &'a HashSet<usize>,
    /// Per glyph seen, the length of the longest chain of glyphs painted from it, itself
    /// included; `None` when it has no full-colour layer in the list, or none yet.
    heights: HashMap<usize, Option<usize>>,
    refused: HashSet<(usize, usize)>,
}

impl Walk<'_> {
    /// The glyph's entry of [`Walk::heights`], worked out on its first visit. Each layer is looked
    /// at once, and the recursion is no deeper than the chains the reader follows.
    fn visit(&mut self, at: usize, depth: usize) -> Option<usize> {
        if let Some(h) = self.heights.get(&at) {
            return *h;
        }
        if depth > MAX_COLR_DEPTH {
            return None;
        }
        let (font, master) = (self.font, self.master);
        let g = font.glyphs.as_arcs().get(at)?;
        self.heights.insert(at, None);
        let mut height: Option<usize> = None;
        for (i, l) in g.layers.iter().enumerate().filter(|(_, l)| l.master == master) {
            let Some(names) = painted_glyphs(font, l) else { continue };
            let mut longest = Some(0usize);
            for name in names {
                let below = font.glyphs.position(name).and_then(|p| self.visit(p, depth.saturating_add(1))).filter(|h| *h <= MAX_COLR_DEPTH);
                let Some(below) = below else {
                    longest = None;
                    break;
                };
                longest = longest.map(|h| h.max(below));
            }
            match longest {
                // A glyph that others paint needs a layer the list can really hold.
                Some(h) if !self.painted.contains(&at) || paintable(font, l) => height = height.max(Some(h.saturating_add(1))),
                Some(_) => {}
                None => {
                    self.refused.insert((at, i));
                }
            }
        }
        self.heights.insert(at, height);
        height
    }
}

#[cfg(test)]
#[path = "colorsettle_tests.rs"]
mod tests;
