//! The usual places of the parts of a letter that is built: a letter and a mark that have no anchors for each other get
//! those of Set Anchors ([`crate::default_anchors`]), so that the mark stands where it was drawn.
//!
//! Contract:
//! - Where a mark meets no anchor of what stands before it, a letter of the font made of the same two parts says the place:
//!   [`as_in_other_letters`] puts the mark there. Fonts that were opened hold most of their marks this way. It does not
//!   serve a mark that follows another one of its side on the same letter, which the other letter knows nothing of. A
//!   letter that has the mark on the other side is not asked: one dot may be drawn for the letters with a dot above and
//!   for those with a dot below, and the mark's name, or else its drawing, says which is meant.
//! - [`ready_parts`] runs before a letter is built. Where no letter says the place, the mark gets its default anchors when
//!   it has none to attach by, and the letter gets the ones it lacks when the mark attaches by one of them. The attaching
//!   anchor goes where the letters built with the mark have it, over the usual places of their bases. Anchors that are
//!   there stay as they are; a locked glyph and a part without a drawing are left alone.
//! - Nothing is given where that would move a part of another letter which a person or the font placed.
//! - [`drawn_now`] and [`follow_drawings`] run after a command. A part of a built letter that had no drawing gets its
//!   default anchors with the first closed outline or component. While it has these and no others, they follow each shape
//!   that is added, so the second dot of a dieresis moves them to the middle of both.
//! - Both act on master layers only. A layer whose drawing cannot be read, such as one with a part the font lacks, is left
//!   as it is: no command and no letter fails for want of an anchor.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_geom::{Point, Rect, Shape as _};
use glyphcraft_glyphdata::GlyphData;
use glyphcraft_model::{Alignment, Anchor, Component, Font, Glyph, Layer, Shape};

use crate::compose::is_mark;
use crate::default_anchors::{PLACED, default_anchor_names, default_anchors, usual_place};
use crate::metrics::changed_glyphs;
use crate::propagate::effective_anchors_with;
use crate::{AnchorCache, ComponentIndex, ComponentsError, MAX_LAYER_COMPONENTS, align};

/// How many letters built with a mark are asked where it sits.
const MAX_ASKED: usize = 64;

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
    let said = said_places(font, data, name, parts, &marks);
    for master in font.masters.iter() {
        // The letter the next mark stands on, and the anchors it and its marks offer.
        let (mut base, mut offered): (&str, Vec<String>) = ("", Vec::new());
        for ((part, mark), said) in parts.iter().zip(&marks).zip(&said) {
            let mut own = names(font, data, part, &master.id);
            if !mark {
                (base, offered) = (part.as_str(), own);
                continue;
            }
            if said.is_some() {
                own.extend(default_anchor_names(font, data, part));
                offered.extend(own.into_iter().filter(|n| target(n).is_none()));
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
            let Ok(mut anchors) = default_anchors(font, data, part, &layer.id) else { continue };
            if let Some(a) = anchors.iter_mut().find(|a| target(&a.name).is_some())
                && let Some(at) = held_in_letters(font, data, part, &layer.id, &a.name)
            {
                (a.x, a.y) = (at.x, at.y);
            }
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

/// Where a mark stands from its letter, by master id.
type Said = HashMap<String, Point>;

/// The two components of `layer`, when it holds just `base` and `mark`, neither turned nor scaled: the index of the mark
/// and where it stands from the base.
fn pair(layer: &Layer, base: &str, mark: &str) -> Option<(usize, Point)> {
    let [Shape::Component(a), Shape::Component(b)] = layer.shapes.as_slice() else { return None };
    let (at, base, mark) = if a.glyph == base && b.glyph == mark {
        (1, a, b)
    } else if a.glyph == mark && b.glyph == base {
        (0, b, a)
    } else {
        return None;
    };
    let ([1.0, 0.0, 0.0, 1.0, base_x, base_y], [1.0, 0.0, 0.0, 1.0, x, y]) = (base.affine().as_coeffs(), mark.affine().as_coeffs()) else {
        return None;
    };
    Some((at, Point::new(x - base_x, y - base_y)))
}

/// The box of the component `at` of `layer`, where it stands; `None` without a drawing.
fn drawn_box(font: &Font, layer: &Layer, at: usize) -> Option<Rect> {
    let Some(Shape::Component(c)) = layer.shapes.get(at) else { return None };
    let outline = font.outline(&c.glyph, &layer.master).ok()?;
    if outline.elements().is_empty() {
        return None;
    }
    Some(c.affine().transform_rect_bbox(outline.bounding_box()))
}

/// The side of a letter the mark `mark` belongs to, as the anchor it attaches to: by its name, else above for one drawn
/// above the baseline and below for one drawn under it.
fn side_of(font: &Font, data: &GlyphData, mark: &str) -> Option<String> {
    if let Some(side) = default_anchor_names(font, data, mark).iter().find_map(|n| target(n)) {
        return Some(side.to_string());
    }
    let outline = font.outline(mark, &font.masters.first()?.id).ok().filter(|o| !o.elements().is_empty())?;
    let drawn = outline.bounding_box();
    let side = if drawn.y0 >= 0.0 {
        "top"
    } else if drawn.y1 <= 0.0 {
        "bottom"
    } else {
        return None;
    };
    Some(side.to_string())
}

/// Whether the mark `at` of `layer`, which holds a letter and a mark ([`pair`]), stands on the side `side` of the letter:
/// its middle above that of the letter for `top` and its like, below it for `bottom`. Other sides are not told apart.
fn on_side(font: &Font, layer: &Layer, at: usize, side: &str) -> bool {
    let middle = |i: usize| drawn_box(font, layer, i).map(|b| (b.y0 + b.y1) / 2.0);
    let (Some(mark), Some(letter)) = (middle(at), middle(usize::from(at == 0))) else { return true };
    match side {
        "top" | "topright" | "topleft" => mark > letter,
        "bottom" => mark < letter,
        _ => true,
    }
}

/// Whether the middle of the drawing of the component `at` of `layer` lies over the advance of a component before it.
fn over_an_earlier(font: &Font, layer: &Layer, at: usize) -> bool {
    let Some(drawn) = drawn_box(font, layer, at) else { return false };
    let middle = (drawn.x0 + drawn.x1) / 2.0;
    layer.shapes.iter().take(at).any(|s| {
        let Shape::Component(before) = s else { return false };
        let [.., x, _] = before.affine().as_coeffs();
        let width = font.glyph(&before.glyph).and_then(|g| g.layer(&layer.master)).map_or(0.0, |l| l.width);
        middle > x && middle < x + width
    })
}

/// Whether the component `at` of `layer` stands where a person or the font put it, no anchor holding it: one alignment
/// leaves alone, a mark without a place that was moved from the baseline, or one that lies over its letter although it
/// only follows the advance. One that alignment put beside its letter for want of an anchor was placed by nobody.
fn placed(font: &Font, glyph: &Glyph, layer: &Layer, at: usize, cache: &mut AnchorCache) -> bool {
    if align::component_alignment(font, layer, at).is_none() {
        return true;
    }
    let now = align::layer_alignment(font, glyph, layer, cache).unwrap_or_default();
    if now.unattached.contains(&at) {
        return match layer.shapes.get(at) {
            Some(Shape::Component(c)) => {
                let [.., y] = c.affine().as_coeffs();
                y != 0.0
            }
            _ => false,
        };
    }
    !now.attachments.iter().any(|a| a.shape == at) && over_an_earlier(font, layer, at)
}

/// Where the letters of the font made of `base` and `mark` alone have the mark, from the first that places it on the side
/// `side` in every master. The letter `name`, which is being built, is asked last.
fn said_place(font: &Font, name: &str, base: &str, mark: &str, side: Option<&str>) -> Option<Said> {
    let first = font.masters.first()?;
    let alike = |g: &&Arc<Glyph>| g.layer(&first.id).is_some_and(|l| pair(l, base, mark).is_some());
    let mut cache = AnchorCache::new();
    let mut of = |glyph: &Glyph| -> Option<Said> {
        font.masters
            .iter()
            .map(|master| {
                let layer = glyph.layer(&master.id)?;
                let (at, place) = pair(layer, base, mark)?;
                let there = side.is_none_or(|side| on_side(font, layer, at, side)) && placed(font, glyph, layer, at, &mut cache);
                there.then(|| (master.id.clone(), place))
            })
            .collect()
    };
    let others = font.glyphs.iter().filter(|g| g.name != name).filter(alike).take(MAX_ASKED).find_map(|g| of(g.as_ref()));
    others.or_else(|| of(font.glyph(name)?))
}

/// For each of `parts` of the letter `name`, the place another letter gives it ([`said_place`]), for the marks that meet no
/// anchor in one master or more. A mark that follows another one of its side on the same letter gets none.
fn said_places(font: &Font, data: &GlyphData, name: &str, parts: &[String], marks: &[bool]) -> Vec<Option<Said>> {
    let mut out: Vec<Option<Said>> = Vec::with_capacity(parts.len());
    // The letter the next mark stands on, the sides that are taken, and the anchors on offer in each master.
    let mut base = "";
    let mut taken: Vec<Option<String>> = Vec::new();
    let mut offered: Vec<Vec<String>> = Vec::new();
    for (part, mark) in parts.iter().zip(marks) {
        let own: Vec<Vec<String>> = font.masters.iter().map(|m| names(font, data, part, &m.id)).collect();
        if !mark {
            (base, taken, offered) = (part.as_str(), Vec::new(), own);
            out.push(None);
            continue;
        }
        let meets = |(own, on): (&Vec<String>, &Vec<String>)| own.iter().filter_map(|n| target(n)).any(|at| on.iter().any(|o| o == at));
        let held = own.iter().zip(&offered).all(meets);
        let side = side_of(font, data, part);
        let free = side.is_some() && !taken.iter().any(|t| t.is_none() || *t == side);
        let alone = taken.is_empty();
        out.push(if !held && (alone || free) { said_place(font, name, base, part, side.as_deref()) } else { None });
        taken.push(side);
        for (on, own) in offered.iter_mut().zip(own) {
            on.extend(own.into_iter().filter(|n| target(n).is_none()));
        }
    }
    out
}

/// `glyph`, just built from `parts` and aligned, with the marks that meet no anchor where another letter of the font has
/// them ([`said_places`]). Where alignment would move them again, the layer keeps its components in place, as the letters
/// of an opened font do.
pub(crate) fn as_in_other_letters(
    font: &Font,
    data: &GlyphData,
    mut glyph: Glyph,
    parts: &[String],
    marks: &[bool],
) -> Result<Glyph, ComponentsError> {
    if !marks.contains(&true) {
        return Ok(glyph);
    }
    let said = said_places(font, data, &glyph.name, parts, marks);
    if said.iter().all(Option::is_none) {
        return Ok(glyph);
    }
    let mut cache = AnchorCache::new();
    for master in font.masters.iter() {
        let Some(built) = glyph.layer(&master.id).filter(|l| l.shapes.len() == parts.len()).cloned() else { continue };
        // The bases alone, since a mark without an attaching anchor counts as one more base.
        let mut bases = built.clone();
        bases.shapes = built.shapes.iter().zip(marks).filter(|(_, mark)| !**mark).map(|(s, _)| s.clone()).collect();
        let bases = align::align_layer_cached(font, &glyph, &bases, &mut cache)?.unwrap_or(bases);
        let mut stand = bases.shapes.iter();
        let mut shapes = Vec::with_capacity(parts.len());
        let mut base = Point::ZERO;
        let mut offered: HashMap<String, Point> = HashMap::new();
        for ((part, mark), said) in parts.iter().zip(marks).zip(&said) {
            let has = effective_anchors_with(font, Some(data), part, &master.id).unwrap_or_default();
            let mut anchors: Vec<(String, Point)> = has.into_iter().map(|a| (a.name, Point::new(a.x, a.y))).collect();
            if said.is_some() {
                // What the next mark of its side stands on.
                let usual = default_anchors(font, data, part, &master.id).unwrap_or_default();
                let lacks = |a: &Anchor| target(&a.name).is_none() && !anchors.iter().any(|(name, _)| *name == a.name);
                let more: Vec<(String, Point)> = usual.into_iter().filter(lacks).map(|a| (a.name, Point::new(a.x, a.y))).collect();
                anchors.extend(more);
            }
            let at = if *mark {
                let held = || anchors.iter().find_map(|(name, a)| offered.get(target(name)?).map(|on| Point::new(on.x - a.x, on.y - a.y)));
                let at = match said.as_ref().and_then(|s| s.get(&master.id)) {
                    Some(from) => Point::new(base.x + from.x, base.y + from.y),
                    None => held().unwrap_or(base),
                };
                shapes.push(Shape::Component(Component::new(part.as_str(), at.x, at.y)));
                at
            } else {
                let Some(Shape::Component(c)) = stand.next() else { continue };
                let [.., x, y] = c.affine().as_coeffs();
                base = Point::new(x, y);
                offered.clear();
                shapes.push(Shape::Component(c.clone()));
                base
            };
            for (name, a) in anchors.into_iter().filter(|(name, _)| target(name).is_none()) {
                offered.insert(name, Point::new(at.x + a.x, at.y + a.y));
            }
        }
        let mut layer = Layer { shapes, ..bases };
        if align::align_layer_cached(font, &glyph, &layer, &mut cache)?.is_some() {
            for s in &mut layer.shapes {
                if let Shape::Component(c) = s {
                    c.info.alignment = Alignment::Disabled;
                }
            }
        }
        if let Some(slot) = glyph.layer_mut(&master.id) {
            *slot = layer;
        }
    }
    Ok(glyph)
}

/// Where the anchor `name`, by which the mark `mark` attaches, lies on its layer of `master` going by the letters built
/// with the mark alone on that side: each has it on its base's anchor of that name, or on the usual place of one. The
/// middle of what they say; `None` when there is no such letter.
fn held_in_letters(font: &Font, data: &GlyphData, mark: &str, master: &str, name: &str) -> Option<Point> {
    let at = target(name)?;
    let mut cache = AnchorCache::new();
    let (mut xs, mut ys) = (Vec::new(), Vec::new());
    for glyph in font.glyphs.iter() {
        let Some(layer) = glyph.layer(master) else { continue };
        let [Shape::Component(a), Shape::Component(b)] = layer.shapes.as_slice() else { continue };
        let base = if a.glyph == mark { &b.glyph } else { &a.glyph };
        let Some((i, from)) = pair(layer, base, mark).filter(|_| base != mark) else { continue };
        if !on_side(font, layer, i, at) || !placed(font, glyph, layer, i, &mut cache) {
            continue;
        }
        let own = effective_anchors_with(font, Some(data), base, master).unwrap_or_default();
        let Some((x, y)) = own.iter().find(|a| a.name == at).map(|a| (a.x, a.y)).or_else(|| usual_place(font, data, base, master, at)) else {
            continue;
        };
        xs.push(x - from.x);
        ys.push(y - from.y);
        if xs.len() >= MAX_ASKED {
            break;
        }
    }
    let middle = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v.get(v.len() / 2).copied().filter(|v| v.is_finite())
    };
    Some(Point::new(middle(xs)?.round(), middle(ys)?.round()))
}

/// Whether a letter other than `name` that uses one of `given` has a part which a person or the font placed ([`placed`]),
/// and which stands elsewhere in `next` than in `font`.
fn moves_placed_parts(font: &Font, next: &Font, given: &[String], name: &str) -> bool {
    let users = ComponentIndex::new(font).dependents(given.iter().map(String::as_str));
    let (mut before, mut after) = (AnchorCache::new(), AnchorCache::new());
    users.iter().filter(|user| *user != name).filter_map(|user| font.glyph(user)).any(|glyph| {
        glyph.layers.iter().filter(|l| l.shapes.len() <= MAX_LAYER_COMPONENTS).any(|layer| {
            let Ok(Some(new)) = align::align_layer_cached(next, glyph, layer, &mut after) else { return false };
            let moved = |i: &usize| layer.shapes.get(*i) != new.shapes.get(*i);
            let stated = align::align_layer_cached(font, glyph, layer, &mut before).ok().flatten().is_some_and(|l| l.shapes != layer.shapes);
            (0..layer.shapes.len()).filter(moved).any(|i| placed(font, glyph, layer, i, &mut before)) || (stated && layer.shapes != new.shapes)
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
pub fn follow_drawings(old: &Font, new: &Font, data: &GlyphData, drawn: &[Drawn]) -> Option<Font> {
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
        } else if !fresh(old, data, name, id).is_some_and(|usual| same_places(&layer.anchors, &usual)) {
            continue;
        }
        let Some(anchors) = fresh(new, data, name, id).filter(|a| !a.is_empty() && !same_places(&layer.anchors, a)) else { continue };
        if let Ok(mut glyph) = next.get_or_insert_with(|| new.clone()).glyph_mut(name)
            && let Some(l) = glyph.layer_mut(id)
        {
            l.anchors = anchors;
        }
    }
    next
}

/// The default anchors of a layer as if it had none; `None` where its drawing cannot be read.
fn fresh(font: &Font, data: &GlyphData, glyph: &str, layer: &str) -> Option<Vec<Anchor>> {
    let mut bare = font.clone();
    if let Some(l) = bare.glyph_mut(glyph).ok()?.layer_mut(layer) {
        l.anchors.clear();
    }
    default_anchors(&bare, data, glyph, layer).ok()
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
