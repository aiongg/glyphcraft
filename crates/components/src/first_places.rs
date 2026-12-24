//! The usual places of the parts of a letter that is built: a letter and a mark that have no anchors for each other get
//! those of Set Anchors ([`crate::default_anchors`]), so that the mark stands where it was drawn.
//!
//! Contract:
//! - [`ready_parts`] runs before a letter is built. Where a mark meets no anchor of what stands before it, the mark gets
//!   its default anchors when it has none to attach by, and the letter gets the ones it lacks when the mark attaches by
//!   one of them. Anchors that are there stay as they are; a locked glyph and a part without a drawing are left alone.
//! - Nothing is given where that would move a part of another letter which a person placed.
//! - [`drawn_now`] and [`follow_drawings`] run after a command. A part of a built letter that had no drawing gets its
//!   default anchors with the first closed outline or component. While it has these and no others, they follow each shape
//!   that is added, so the second dot of a dieresis moves them to the middle of both.
//! - Both act on master layers only.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_glyphdata::GlyphData;
use glyphcraft_model::{Anchor, Font, Glyph, Layer, Shape};

use crate::compose::is_mark;
use crate::default_anchors::{PLACED, default_anchor_names, default_anchors};
use crate::metrics::changed_glyphs;
use crate::propagate::effective_anchors_with;
use crate::{AnchorCache, ComponentIndex, ComponentsError, MAX_LAYER_COMPONENTS, align};

/// How many closed outlines and components `layer` has.
fn whole_shapes(layer: &Layer) -> usize {
    let whole = |s: &&Shape| match s {
        Shape::Path(p) => p.closed,
        Shape::Component(_) => true,
        _ => false,
    };
    layer.shapes.iter().filter(whole).count()
}

/// The name of the anchor `name`, one of a mark, attaches to.
fn target(name: &str) -> Option<&str> {
    name.strip_prefix('_').filter(|n| !n.is_empty())
}

/// The names of the anchors of `glyph` in `master`, those of its parts among them.
fn names(font: &Font, data: &GlyphData, glyph: &str, master: &str) -> Vec<String> {
    effective_anchors_with(font, Some(data), glyph, master).map(|all| all.into_iter().map(|a| a.name).collect()).unwrap_or_default()
}

/// The anchor a mark should attach by, one of `usual`, when those it has from its parts, `names`, are all of another kind
/// or it has none: a dot above right made of the dot above has only the place of that one. `None` when it has the right
/// one, or one the font has its own name for.
pub fn attaches_otherwise<'u>(names: &[String], usual: &'u [String]) -> Option<&'u String> {
    let fits = |n: &String| target(n).is_some() && (usual.contains(n) || !PLACED.contains(&n.as_str()));
    usual.iter().find(|n| target(n).is_some()).filter(|_| !names.iter().any(fits))
}

/// Whether a mark has nothing to attach by on `layer`: no attaching anchor of its own, and none of the kind it should have
/// from its parts.
fn mark_lacks(font: &Font, data: &GlyphData, glyph: &str, layer: &Layer, usual: &[String]) -> bool {
    !layer.anchors.iter().any(|a| target(&a.name).is_some()) && attaches_otherwise(&names(font, data, glyph, &layer.master), usual).is_some()
}

/// Adds `part` to `list` once.
fn note<'p>(list: &mut Vec<&'p str>, part: &'p str) {
    if !list.contains(&part) {
        list.push(part);
    }
}

/// Gives the parts of the letter `name`, which is about to be built from `parts` in `font`, the default anchors they need
/// to meet; see the module doc. Returns the glyphs that got some.
pub fn ready_parts(font: &mut Font, data: &GlyphData, name: &str, parts: &[String]) -> Result<Vec<String>, ComponentsError> {
    let mut lacking: Vec<&str> = Vec::new();
    let marks: Vec<bool> = parts.iter().enumerate().map(|(i, p)| i > 0 && is_mark(font, data, p)).collect();
    if !marks.contains(&true) {
        return Ok(Vec::new());
    }
    for master in font.masters.iter() {
        // The letter the next mark stands on, and the anchors it and its marks offer.
        let (mut base, mut offered): (&str, Vec<String>) = ("", Vec::new());
        for (part, mark) in parts.iter().zip(&marks) {
            let mut own = names(font, data, part, &master.id);
            if !mark {
                (base, offered) = (part.as_str(), own);
                continue;
            }
            let usual = default_anchor_names(font, data, part);
            if font.glyph(part).and_then(|g| g.layer(&master.id)).is_some_and(|l| mark_lacks(font, data, part, l, &usual)) {
                note(&mut lacking, part);
                own = usual;
            }
            let meets = |on: &[String]| own.iter().filter_map(|n| target(n)).any(|at| on.iter().any(|o| o == at));
            if !meets(&offered) {
                let given = default_anchor_names(font, data, base);
                if meets(&given) {
                    note(&mut lacking, base);
                    offered.extend(given);
                }
            }
            offered.extend(own.into_iter().filter(|n| target(n).is_none()));
        }
    }
    let mut next = font.clone();
    let mut given: Vec<String> = Vec::new();
    for part in lacking {
        let Some(glyph) = font.glyph(part).filter(|g| !g.info.locked) else { continue };
        let mut some = false;
        for layer in glyph.layers.iter().filter(|l| l.is_master_layer() && whole_shapes(l) > 0) {
            let anchors = default_anchors(font, data, part, &layer.id)?;
            if let Some(l) = next.glyph_mut(part)?.layer_mut(&layer.id).filter(|_| !anchors.is_empty()) {
                l.anchors.extend(anchors);
                some = true;
            }
        }
        if some {
            given.push(part.to_string());
        }
    }
    if given.is_empty() || moves_placed_parts(font, &next, &given, name) {
        return Ok(Vec::new());
    }
    *font = next;
    Ok(given)
}

/// Whether a letter other than `name` that uses one of `given` has a part which a person placed, and which stands elsewhere
/// in `next` than in `font`. A part alignment put beside the others for want of an anchor was not placed by a person.
fn moves_placed_parts(font: &Font, next: &Font, given: &[String], name: &str) -> bool {
    let users = ComponentIndex::new(font).dependents(given.iter().map(String::as_str));
    let (mut before, mut after) = (AnchorCache::new(), AnchorCache::new());
    users.iter().filter(|user| *user != name).filter_map(|user| font.glyph(user)).any(|glyph| {
        glyph.layers.iter().filter(|l| l.shapes.len() <= MAX_LAYER_COMPONENTS).any(|layer| {
            let Ok(Some(new)) = align::align_layer_cached(next, glyph, layer, &mut after) else { return false };
            let moved = |i: usize| layer.shapes.get(i) != new.shapes.get(i);
            let now = align::layer_alignment(font, glyph, layer, &mut before).unwrap_or_default();
            // A mark without a place is left where it was put: at the start of its letter, or by hand.
            let placed = |i: &usize| match layer.shapes.get(*i) {
                Some(Shape::Component(c)) => {
                    let [.., y] = c.affine().as_coeffs();
                    y != 0.0
                }
                _ => false,
            };
            let stated = align::align_layer_cached(font, glyph, layer, &mut before).ok().flatten().is_some_and(|l| l.shapes != layer.shapes);
            now.unattached.iter().filter(|i| placed(i)).any(|i| moved(*i)) || (stated && layer.shapes != new.shapes)
        })
    })
}

/// A master layer that got a shape: the glyph and the id of the layer.
pub type Drawn = (String, String);

/// The master layers of `new` that hold more whole shapes than in `old`, and whose anchors are the same as there. This is
/// quick and gives nothing for most commands; [`follow_drawings`] looks closer.
pub fn drawn_now(old: &Font, new: &Font) -> Vec<Drawn> {
    if std::ptr::eq(old.glyphs.as_arcs(), new.glyphs.as_arcs()) || !Arc::ptr_eq(&old.masters, &new.masters) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for name in changed_glyphs(old, new) {
        let (Some(was), Some(now)) = (old.glyph(&name), new.glyph(&name)) else { continue };
        if now.info.locked {
            continue;
        }
        for layer in now.layers.iter().filter(|l| l.is_master_layer()) {
            let Some(before) = was.layer(&layer.id) else { continue };
            let first = whole_shapes(before) == 0;
            if whole_shapes(layer) > whole_shapes(before) && before.anchors == layer.anchors && (first || !layer.anchors.is_empty()) {
                out.push((name.clone(), layer.id.clone()));
            }
        }
    }
    out
}

/// `new` with the default anchors on those of `drawn` ([`drawn_now`]) that are parts of a built letter and had either no
/// drawing and no anchors, or just the default ones of the drawing they had in `old`. `None` when nothing changes.
pub fn follow_drawings(old: &Font, new: &Font, data: &GlyphData, drawn: &[Drawn]) -> Result<Option<Font>, ComponentsError> {
    let used = parts_of_built(new, &drawn.iter().map(|(glyph, _)| glyph.as_str()).collect());
    let mut next: Option<Font> = None;
    for (name, id) in drawn.iter().filter(|(glyph, _)| used.contains(glyph.as_str())) {
        let Some(layer) = new.glyph(name).and_then(|g| g.layer(id)) else { continue };
        if layer.anchors.is_empty() {
            let usual = default_anchor_names(new, data, name);
            let mark = usual.iter().any(|n| target(n).is_some());
            // A part made of parts may have what it needs from them.
            let has = if mark { !mark_lacks(new, data, name, layer, &usual) } else { !names(new, data, name, id).is_empty() };
            if has {
                continue;
            }
        } else if !same_places(&layer.anchors, &fresh(old, data, name, id)?) {
            continue;
        }
        let anchors = fresh(new, data, name, id)?;
        if anchors.is_empty() || same_places(&layer.anchors, &anchors) {
            continue;
        }
        if let Some(l) = next.get_or_insert_with(|| new.clone()).glyph_mut(name)?.layer_mut(id) {
            l.anchors = anchors;
        }
    }
    Ok(next)
}

/// The default anchors of a layer as if it had none.
fn fresh(font: &Font, data: &GlyphData, glyph: &str, layer: &str) -> Result<Vec<Anchor>, ComponentsError> {
    let mut bare = font.clone();
    if let Some(l) = bare.glyph_mut(glyph)?.layer_mut(layer) {
        l.anchors.clear();
    }
    default_anchors(&bare, data, glyph, layer)
}

/// The same names at the same places, in whatever order.
fn same_places(a: &[Anchor], b: &[Anchor]) -> bool {
    let at: HashMap<&str, (f64, f64)> = a.iter().map(|a| (a.name.as_str(), (a.x, a.y))).collect();
    let same = |b: &Anchor| at.get(b.name.as_str()).is_some_and(|(x, y)| (x - b.x).abs() < 1.0 && (y - b.y).abs() < 1.0);
    a.len() == b.len() && b.iter().all(same)
}

/// Those of `names` that a glyph of several parts uses.
fn parts_of_built<'n>(font: &Font, names: &HashSet<&'n str>) -> HashSet<&'n str> {
    let mut out = HashSet::new();
    let built = |g: &&Arc<Glyph>| g.layers.iter().any(|l| l.shapes.len() > 1);
    for glyph in font.glyphs.iter().filter(built) {
        for shape in glyph.layers.iter().filter(|l| l.shapes.len() > 1).flat_map(|l| &l.shapes) {
            if let Shape::Component(c) = shape
                && let Some(name) = names.get(c.glyph.as_str())
            {
                out.insert(*name);
            }
        }
    }
    out
}
