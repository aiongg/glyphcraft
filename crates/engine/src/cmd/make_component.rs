//! Component from Selection (`glyph.componentFromSelection`): the selected shapes become a glyph of their own and a component
//! of it stands where they were.
//!
//! - **The glyph looks the same afterwards.** A component stands where its drawing was, within [`CLOSE`], in every layer that
//!   takes part. Automatic alignment is turned off on the components it would move ([`settle`]).
//! - The layers that take part are the masters and intermediate layers that are built like the edited one ([`layers`]).
//! - **Equal drawings are linked.** Closed paths of the glyph with the same drawing, moved or mirrored, become components in
//!   the same step ([`equal`]). Without a name, a `_part.` glyph that draws the same is used and no glyph is made.
//! - **An accent gets the name it has in the font** ([`accent_of`]): the stroke over the e in é becomes acutecomb. Where the
//!   font has drawn that one differently, it becomes a variant, acutecomb.001. An accent gets its anchors as Set Anchors
//!   gives them, with the attaching one where the letter holds it, and so does the letter below when it has none
//!   ([`give_anchors`]). An accent stands once in a letter, so no equal drawings are looked for.

use std::collections::{BTreeSet, HashSet};

use glyphcraft_components::AnchorCache;
use glyphcraft_components::align::{align_layer_cached, anchored_place};
use glyphcraft_components::compose::{composition_of, is_mark};
use glyphcraft_components::default_anchors::{default_anchor_names, font_anchors};
use glyphcraft_components::first_places::moves_placed_parts;
use glyphcraft_components::own_names::OwnNames;
use glyphcraft_components::propagate::{BaseRead, base_read};
use glyphcraft_geom::{Affine, Rect, Shape as _, round_to_grid};
use glyphcraft_hinting::Renumbered;
use glyphcraft_interp::labels::layer_title;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Alignment, Component, Font, Glyph, Hint, Layer, LayerSide, MAX_GLYPHS, Shape, insertion_index};
use glyphcraft_pathops::Contour;
use glyphcraft_pathops::matcher::{Match, MatchOptions, match_outline_where};
use serde_json::{Value, json};

use super::common::grid;
use super::detect::{base_outline, component, contour, dressed, replace_paths, rounded, settle_alignment};
use super::every_master::blends_with;
use super::make_shape::CLOSE;
use super::node::differs;
use super::shared::{hint_shapes_on, renumber_hints};
use super::*;
use crate::params::{Params, Targets};

const PART: &str = "_part.";
/// Most equal drawings of a glyph that are linked in one step.
const MAX_EQUAL: usize = 256;
/// Node comparisons one call may make to find equal drawings.
const MAX_EQUAL_WORK: usize = 200_000_000;

// ── Names ───────────────────────────────────────────────────────────────────────────────────────

/// `base` with `.001`, `.002`… appended, the first that is free.
fn numbered(font: &Font, base: &str) -> Option<String> {
    (1..=MAX_GLYPHS).map(|n| format!("{base}.{n:03}")).find(|n| font.glyph(n).is_none())
}

/// `_part.` and the glyph's name, with `.001`, `.002`… appended while the name is taken.
fn part_name(font: &Font, glyph: &str) -> String {
    let base = format!("{PART}{glyph}");
    if font.glyph(&base).is_none() {
        return base;
    }
    numbered(font, &base).unwrap_or(base)
}

/// The name `glyph.componentFromSelection` gives the new glyph for `shapes` of `glyph`'s layer `layer` (the first master's
/// without one): that of the accent they draw, else [`part_name`].
pub fn suggested_name(font: &Font, data: &GlyphData, glyph: &str, layer: Option<&str>, shapes: &[usize]) -> String {
    let accent = || {
        let g = font.glyph(glyph)?;
        let id = layer.or_else(|| font.masters.first().map(|m| m.id.as_str()))?;
        let layer = g.layers.iter().find(|l| l.id == id)?;
        let picked: BTreeSet<usize> = shapes.iter().copied().collect();
        if picked.is_empty() || !all_plain(&[layer], &picked) {
            return None;
        }
        accent_of(font, data, g, layer, &picked)
    };
    accent().map_or_else(|| part_name(font, glyph), |accent| new_accent(font, &accent).0)
}

/// Whether `name` is `accent` or a variant of it.
fn is_a(name: &str, accent: &str) -> bool {
    name.strip_prefix(accent).is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

fn has_drawing(glyph: &Glyph) -> bool {
    glyph.layers.iter().any(|l| !l.shapes.is_empty())
}

/// The glyph a new drawing of `accent` goes into: the accent itself while the font has none or an empty one, else a variant.
fn new_accent(font: &Font, accent: &str) -> (String, Make) {
    match font.glyph(accent) {
        None => (accent.to_string(), Make::New),
        Some(glyph) if !has_drawing(glyph) => (accent.to_string(), Make::Fill),
        Some(_) => (numbered(font, accent).unwrap_or_else(|| accent.to_string()), Make::New),
    }
}

/// The accent that the shapes `picked` of `layer` draw: the one mark of the glyph's composition that is not there as a
/// component, when the shapes stand on its side of everything else on the layer.
fn accent_of(font: &Font, data: &GlyphData, glyph: &Glyph, layer: &Layer, picked: &BTreeSet<usize>) -> Option<String> {
    let parts = composition_of(font, data, &glyph.name).ok()??;
    let stem = |name: &str| data.split_suffix(name).0.to_string();
    let mut there: Vec<String> = layer
        .shapes
        .iter()
        .filter_map(|s| if let Shape::Component(c) = s { font.glyph(&c.glyph) } else { None })
        .filter(|g| has_drawing(g))
        .map(|g| stem(&g.name))
        .collect();
    let mut missing = parts.iter().skip(1).filter(|part| is_mark(font, data, part)).filter(|part| {
        let at = there.iter().position(|name| *name == stem(part));
        at.map(|at| there.swap_remove(at)).is_none()
    });
    let accent = missing.next()?.clone();
    if missing.next().is_some() {
        return None;
    }
    let own = extent(font, glyph, layer, |i| picked.contains(&i))?;
    let rest = extent(font, glyph, layer, |i| !picked.contains(&i))?;
    let middle = own.center();
    let names = default_anchor_names(font, data, &accent);
    let side = names.iter().find_map(|n| n.strip_prefix('_'))?;
    let beside = match side {
        "top" => middle.y > rest.y1,
        "bottom" | "ogonek" => middle.y < rest.y0,
        "topright" | "topleft" => middle.y > rest.y1 || middle.x > rest.x1 || middle.x < rest.x0,
        _ => false,
    };
    beside.then_some(accent)
}

/// The box of the shapes of `layer` that `keep` names; `None` where they draw nothing.
fn extent(font: &Font, glyph: &Glyph, layer: &Layer, keep: impl Fn(usize) -> bool) -> Option<Rect> {
    let mut part = layer.clone();
    part.info.hints = Vec::new();
    part.shapes = layer.shapes.iter().enumerate().filter(|(i, _)| keep(*i)).map(|(_, s)| s.clone()).collect();
    let outline = font.layer_outline_of(glyph, &part).ok()?;
    if outline.elements().is_empty() {
        return None;
    }
    Some(outline.bounding_box()).filter(|r| r.x0.is_finite() && r.y0.is_finite() && r.x1.is_finite() && r.y1.is_finite())
}

// ── Layers ──────────────────────────────────────────────────────────────────────────────────────

/// The layers of `glyph` that change, `source` first, and those that stay as they are, each with the reason. `own`: `source`
/// alone changes.
fn layers<'g>(font: &Font, glyph: &'g Glyph, source: &'g Layer, own: bool) -> (Vec<&'g Layer>, Vec<Value>) {
    let mut take = vec![source];
    let mut skipped = Vec::new();
    if own {
        return (take, skipped);
    }
    let mut left = |id: &str, name: &str, why: &str| skipped.push(json!({"layer": id, "name": name, "reason": why}));
    for master in font.masters.iter().filter(|m| m.id != source.id) {
        let name = font.master_label(master);
        match glyph.layer(&master.id) {
            None => left(&master.id, name, "the glyph has no layer for this master"),
            Some(layer) => match differs(layer, source, true) {
                None => take.push(layer),
                Some(why) => left(&master.id, name, why.reason()),
            },
        }
    }
    for layer in blends_with(glyph, source).filter(|l| !l.is_master_layer()) {
        match differs(layer, source, true) {
            None => take.push(layer),
            Some(why) => left(&layer.id, &layer_title(font, layer), why.reason()),
        }
    }
    (take, skipped)
}

/// Whether the shape `at` is a closed path with nothing hung on it on each of `take`, so that its nodes say all it draws.
fn is_plain(take: &[&Layer], hung: &[HashSet<usize>], at: usize) -> bool {
    take.iter()
        .zip(hung)
        .all(|(layer, hung)| !hung.contains(&at) && matches!(layer.shapes.get(at), Some(Shape::Path(path)) if path.closed && !path.nodes.is_empty()))
}

fn all_plain(take: &[&Layer], picked: &BTreeSet<usize>) -> bool {
    let hung: Vec<_> = take.iter().map(|l| dressed(l)).collect();
    picked.iter().all(|&at| is_plain(take, &hung, at))
}

fn is_locked(layer: &Layer, at: usize) -> bool {
    matches!(layer.shapes.get(at), Some(Shape::Path(path)) if path.info.locked || path.nodes.iter().any(|n| n.locked))
}

fn outlines(layer: &Layer, shapes: &[usize]) -> Vec<Contour> {
    shapes.iter().filter_map(|&i| if let Some(Shape::Path(path)) = layer.shapes.get(i) { Some(contour(path)) } else { None }).collect()
}

// ── Equal drawings ──────────────────────────────────────────────────────────────────────────────

/// Paths that draw what the part draws: their shape indices, and how the part is placed there on each layer that takes part.
struct Place {
    shapes: Vec<usize>,
    at: Vec<Affine>,
}

/// Paths that draw it on the edited layer but can't be linked, and why.
type Refused = (Vec<usize>, String);

fn turned(m: &Match) -> [f64; 4] {
    let [a, b, c, d, ..] = m.transform.as_coeffs();
    [a, b, c, d]
}

/// What an equal drawing is looked for in.
struct Search<'a> {
    font: &'a Font,
    take: &'a [&'a Layer],
    /// The paths looked through, by their shape index.
    among: Vec<usize>,
    flips: bool,
    most: usize,
}

/// The places among the paths of `search` where `drawing`, a part on each layer that takes part, is drawn on every one of
/// them: within [`CLOSE`], by the same paths and mirrored the same way. `None` when `work` is spent.
fn equal(search: &Search<'_>, drawing: &[Vec<Contour>], work: &mut usize) -> Option<(Vec<Place>, Vec<Refused>)> {
    let Search { font, take, among, flips, most } = search;
    let targets: Vec<Vec<Contour>> = take.iter().map(|layer| outlines(layer, among)).collect();
    let (own, target) = (drawing.first()?, targets.first()?);
    let step = grid(font);
    let options = MatchOptions { tolerance: CLOSE, flips: *flips, max_matches: *most, ..MatchOptions::default() };
    let one = MatchOptions { max_matches: 1, ..options.clone() };
    let (mut places, mut refused): (Vec<Place>, Vec<Refused>) = (Vec::new(), Vec::new());
    let mut inner = *work / 2;
    let mut outer = *work - inner;
    match_outline_where(own, target, &options, &mut outer, &mut |m| {
        let Some(shapes) = m.runs.iter().map(|run| among.get(run.contour).copied()).collect::<Option<Vec<usize>>>() else { return false };
        if let Some(locked) = take.iter().find(|l| shapes.iter().any(|&i| is_locked(l, i))) {
            refused.push((shapes, format!("{}: the path is locked", layer_title(font, locked))));
            return false;
        }
        let mut at = vec![rounded(m, own, target, step, CLOSE, &mut inner)];
        for ((other, drawing), target) in take.iter().zip(drawing).zip(&targets).skip(1) {
            let same = match_outline_where(drawing, target, &one, &mut inner, &mut |o| o.runs == m.runs && turned(o) == turned(m));
            let Some(found) = same.first() else {
                refused.push((shapes, format!("{}: it is drawn differently there", layer_title(font, other))));
                return false;
            };
            at.push(rounded(found, drawing, target, step, CLOSE, &mut inner));
        }
        places.push(Place { shapes, at });
        true
    });
    *work = if inner == 0 || outer == 0 { 0 } else { inner + outer };
    if *work == 0 {
        return None;
    }
    // One that is refused as it stands may have been taken mirrored, or refused again.
    let mut seen: BTreeSet<usize> = places.iter().flat_map(|p| p.shapes.iter().copied()).collect();
    refused.retain(|(shapes, _)| {
        let new = !shapes.iter().any(|i| seen.contains(i));
        seen.extend(shapes.iter().copied());
        new
    });
    Some((places, refused))
}

/// A glyph of the font that draws the selection.
struct Known {
    name: String,
    drawing: Vec<Vec<Contour>>,
    at: Vec<Affine>,
}

/// What `glyph` draws where a component of it stands on each of `take`; `None` when it is more than closed paths on one.
fn drawing_of(font: &Font, glyph: &Glyph, take: &[&Layer]) -> Option<Vec<Vec<Contour>>> {
    let part = Component::new(glyph.name.as_str(), 0.0, 0.0);
    let read = |layer: &&Layer| match base_read(font, glyph, layer, &part)? {
        BaseRead::Layer(base) => base_outline(base).map(|(contours, _)| contours),
        BaseRead::Located { .. } => None,
    };
    take.iter().map(read).collect()
}

/// The first `_part.` glyph, or with `accent` the first of its variants, that draws the shapes `picked` on every layer of
/// `take`. An accent is not mirrored: its anchors would change sides.
fn known(font: &Font, glyph: &Glyph, take: &[&Layer], picked: &BTreeSet<usize>, accent: Option<&str>, work: &mut usize) -> Result<Option<Known>> {
    let search = Search { font, take, among: picked.iter().copied().collect(), flips: accent.is_none(), most: 1 };
    let family = |name: &str| accent.map_or_else(|| name.starts_with(PART), |accent| is_a(name, accent));
    for other in font.glyphs.iter().filter(|g| g.name != glyph.name && family(&g.name)) {
        crate::work::check()?;
        let Some(drawing) = drawing_of(font, other, take) else { continue };
        if drawing.iter().any(|d| d.len() != picked.len()) {
            continue;
        }
        let Some((places, _)) = equal(&search, &drawing, work) else { return Ok(None) };
        if let Some(place) = places.into_iter().next() {
            return Ok(Some(Known { name: other.name.clone(), drawing, at: place.at }));
        }
    }
    Ok(None)
}

// ── Taking the shapes out ───────────────────────────────────────────────────────────────────────

/// What becomes of the glyph the component shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Make {
    New,
    /// It is there without a drawing and gets this one.
    Fill,
    /// It draws the selection already.
    Known,
}

/// One layer split by Component from Selection.
struct Split {
    /// The new glyph's layer: the moved shapes and the hints on them.
    part: Layer,
    /// The original layer with a component in their place.
    rest: Layer,
    /// Hints without node tracking (caps, segments…) that linked moved and kept shapes and were
    /// removed.
    dropped_hints: usize,
}

/// Moves the shapes of `layer` (of glyph `glyph`) at `picked` (sorted, all present) into a new
/// layer of glyph `name` and puts a component of `name` where the first of them was. Hints on
/// moved shapes only go with them; the others stay, kept on their nodes ([`renumber_hints`]): a
/// PostScript end on a moved path becomes a number, a TrueType instruction or corner component on
/// one is removed and reported in `done`. The original layer is added to `done`, so the session's
/// hint upkeep leaves it alone.
fn split(layer: &Layer, picked: &BTreeSet<usize>, name: &str, glyph: &str, done: &mut Renumbered) -> Split {
    let first = picked.first().copied().unwrap_or(0);
    let mut part = Layer::new(layer.master.as_str(), layer.width);
    let mut rest = layer.clone();
    rest.shapes = Vec::with_capacity(layer.shapes.len().saturating_sub(picked.len()).saturating_add(1));
    let mut moved: Vec<Option<usize>> = vec![None; layer.shapes.len()];
    let mut kept: Vec<Option<usize>> = vec![None; layer.shapes.len()];
    for (i, shape) in layer.shapes.iter().enumerate() {
        if i == first {
            rest.shapes.push(Shape::Component(Component::new(name, 0.0, 0.0)));
        }
        if picked.contains(&i) {
            if let Some(slot) = moved.get_mut(i) {
                *slot = Some(part.shapes.len());
            }
            part.shapes.push(shape.clone());
        } else {
            if let Some(slot) = kept.get_mut(i) {
                *slot = Some(rest.shapes.len());
            }
            rest.shapes.push(shape.clone());
        }
    }
    let mut dropped_hints = 0;
    if !layer.info.hints.is_empty() {
        let len = layer.shapes.len();
        let (mut stay, mut go) = (Vec::new(), Vec::new());
        let in_map = |map: &[Option<usize>], i: usize| map.get(i).is_some_and(Option::is_some);
        for h in layer.info.hints.iter() {
            let refs = hint_shapes_on(h, &layer.shapes);
            if refs.iter().all(|&i| i >= len || in_map(kept.as_slice(), i)) {
                stay.push(h.clone());
            } else if refs.iter().all(|&i| in_map(moved.as_slice(), i)) {
                go.push(h.clone());
            } else if glyphcraft_hinting::follows_nodes(h, &layer.shapes) {
                // Kept on its nodes on the kept shapes; what sits on moved ones is unlinked or reported.
                stay.push(h.clone());
            } else {
                dropped_hints += 1;
            }
        }
        // `renumber_hints` reads the hints from the layer before the edit and from the new one.
        let with_hints = |hints: &[Hint]| {
            let mut l = layer.clone();
            l.info.hints = hints.to_vec();
            l
        };
        // A reference past the old shapes pointed at nothing before and is left as it is.
        rest.info.hints = stay.clone();
        renumber_hints(&with_hints(&stay), &mut rest, LayerSide::Foreground, glyph, &|i| kept.get(i).map_or(Some(i), |m| *m), &mut done.report);
        done.insert(glyph, &layer.id, LayerSide::Foreground);
        if !go.is_empty() {
            part.info.hints = go.clone();
            renumber_hints(&with_hints(&go), &mut part, LayerSide::Foreground, name, &|i| moved.get(i).copied().flatten(), &mut done.report);
        }
    }
    Split { part, rest, dropped_hints }
}

/// One layer with components in place of its drawings.
struct Taken {
    layer: Layer,
    /// The layer of the glyph they show; `None` for [`Make::Known`].
    part: Option<Layer>,
    /// The shape indices of the components, that of the selection first.
    placed: Vec<usize>,
    dropped_hints: usize,
}

/// Puts components of `part` on `layer` in place of the shapes `picked` and the paths of `places`; `k` is the layer's position
/// in [`Place::at`]. With [`Make::Fill`] the components of it that stood there without a drawing go.
fn take_out(layer: &Layer, k: usize, picked: &BTreeSet<usize>, glyph: &str, part: &Part, places: &[Place], done: &mut Renumbered) -> Taken {
    let at = |at: &[Affine]| component(&part.name, at.get(k).copied().unwrap_or(Affine::IDENTITY));
    if part.make == Make::Known {
        let own = (picked.iter().copied().collect(), at(&part.at));
        let entries: Vec<(Vec<usize>, Component)> = std::iter::once(own).chain(places.iter().map(|p| (p.shapes.clone(), at(&p.at)))).collect();
        let (layer, placed, more) = replace_paths(layer, glyph, &entries);
        done.extend(more);
        return Taken { layer, part: None, placed, dropped_hints: 0 };
    }
    let first = picked.first().copied().unwrap_or(0);
    let Split { part: mut drawn, rest, dropped_hints } = split(layer, picked, &part.name, glyph, done);
    if !layer.is_master_layer() {
        drawn.id.clone_from(&layer.id);
        drawn.info.name.clone_from(&layer.info.name);
        drawn.info.attrs.clone_from(&layer.info.attrs);
    }
    // Where a shape that stays is on `rest`.
    let now = |i: usize| i.saturating_sub(picked.range(..i).count()).saturating_add(usize::from(i > first));
    let empty = layer
        .shapes
        .iter()
        .enumerate()
        .filter(|(i, s)| part.make == Make::Fill && !picked.contains(i) && matches!(s, Shape::Component(c) if c.glyph == part.name));
    let own: Vec<usize> = std::iter::once(first).chain(empty.map(|(i, _)| now(i))).collect();
    if own.len() == 1 && places.is_empty() {
        return Taken { layer: rest, part: Some(drawn), placed: own, dropped_hints };
    }
    let own = (own, Component::new(part.name.as_str(), 0.0, 0.0));
    let others = places.iter().map(|p| (p.shapes.iter().map(|&i| now(i)).collect(), at(&p.at)));
    let entries: Vec<(Vec<usize>, Component)> = std::iter::once(own).chain(others).collect();
    let (layer, placed, more) = replace_paths(&rest, glyph, &entries);
    done.extend(more);
    Taken { layer, part: Some(drawn), placed, dropped_hints }
}

// ── The accent's anchors, alignment ─────────────────────────────────────────────────────────────

/// Adds the default anchors that the layers `ids` of `name` lack. A layer whose drawing can't be read stays as it is.
fn add_defaults(font: &mut Font, data: &GlyphData, own: &OwnNames, name: &str, ids: &[String]) -> Result<()> {
    for id in ids {
        let Ok(mut new) = font_anchors(font, data, own, name, id) else { continue };
        let step = grid(font);
        for anchor in &mut new {
            (anchor.x, anchor.y) = (round_to_grid(anchor.x, step), round_to_grid(anchor.y, step));
        }
        if let Some(layer) = font.glyph_mut(name)?.layers.iter_mut().find(|l| l.id == *id) {
            layer.anchors.extend(new);
        }
    }
    Ok(())
}

/// Gives the accent `part`, whose component stands at the shape index `at` on each of those layers of `glyph`, the anchors
/// it lacks, and the letter below its own when nothing holds the accent. The attaching anchor of a new drawing goes where the
/// letter holds it, so that the accent stands where it was drawn. Nothing is given that would move a part of another letter.
fn give_anchors(font: &mut Font, data: &GlyphData, glyph: &str, part: &Part, at: &[(String, usize)]) -> Result<()> {
    let own = OwnNames::of(font, data);
    let name = part.name.as_str();
    let mut next = font.clone();
    if part.make == Make::Fill {
        // Those of an empty accent stand where its drawing was expected.
        let usual = default_anchor_names(font, data, name);
        for layer in &mut next.glyph_mut(name)?.layers {
            layer.anchors.retain(|a| a.info.locked || !usual.contains(&a.name));
        }
    }
    let attaches = |l: &Layer| l.anchors.iter().any(|a| a.name.len() > 1 && a.name.starts_with('_'));
    let ids = |font: &Font, name: &str, wanted: &dyn Fn(&Layer) -> bool| -> Vec<String> {
        font.glyph(name).map(|g| g.layers.iter().filter(|l| wanted(l)).map(|l| l.id.clone()).collect()).unwrap_or_default()
    };
    let lacking = ids(&next, name, &|l| part.make != Make::Known || !attaches(l));
    let locked = |name: &str| font.glyph(name).is_none_or(|g| g.info.locked);
    if part.make != Make::Known || !locked(name) {
        add_defaults(&mut next, data, &own, name, &lacking)?;
        if part.make != Make::Known || !moves_placed_parts(font, data, &next, &[part.name.clone()], glyph) {
            *font = next;
        }
    }

    let holds = |font: &Font| at.iter().any(|(layer, shape)| matches!(anchored_place(font, glyph, layer, *shape), Ok(Some(_))));
    if !holds(font) {
        let shapes = at.first().and_then(|(id, _)| font.glyph(glyph)?.layers.iter().find(|l| l.id == *id)).map(|l| l.shapes.clone());
        let letter = shapes.unwrap_or_default().into_iter().find_map(|s| match s {
            Shape::Component(c) if c.glyph != name && !is_mark(font, data, &c.glyph) => Some(c.glyph),
            _ => None,
        });
        if let Some(letter) = letter.filter(|letter| font.glyph(letter).is_some_and(|g| !g.info.locked)) {
            let mut next = font.clone();
            let drawn = ids(font, &letter, &|l| l.is_master_layer() && !l.shapes.is_empty());
            add_defaults(&mut next, data, &own, &letter, &drawn)?;
            if holds(&next) && !moves_placed_parts(font, data, &next, &[letter], glyph) {
                *font = next;
            }
        }
    }

    if part.make == Make::Known {
        return Ok(());
    }
    for (id, shape) in at {
        let Ok(Some(place)) = anchored_place(font, glyph, id, *shape) else { continue };
        if let Some(layer) = font.glyph_mut(name)?.layers.iter_mut().find(|l| l.id == *id) {
            for anchor in layer.anchors.iter_mut().filter(|a| a.name.starts_with('_') && !a.info.locked) {
                anchor.x += place.x;
                anchor.y += place.y;
            }
        }
    }
    Ok(())
}

/// Turns automatic alignment off on the components of `layer` that it would move: the new ones at `placed`, and those that
/// it leaves alone only while paths stand beside them, as they did on `before`. How many that are; `None` when the layer
/// would look different all the same.
fn settle(font: &Font, glyph: &Glyph, before: &Layer, layer: &mut Layer, placed: &[usize]) -> Option<usize> {
    let held = before.shapes.iter().any(|s| matches!(s, Shape::Path(_)));
    let loose: Vec<usize> = layer
        .shapes
        .iter()
        .enumerate()
        .filter(|(i, s)| matches!(s, Shape::Component(c) if placed.contains(i) || (held && c.info.alignment == Alignment::Default)))
        .map(|(i, _)| i)
        .collect();
    settle_alignment(font, glyph, layer, &loose, CLOSE, &mut AnchorCache::new());
    if let Some(aligned) = align_layer_cached(font, glyph, layer, &mut AnchorCache::new()).ok()? {
        let offset = |s: &Shape| if let Shape::Component(c) = s { c.affine().translation() } else { glyphcraft_geom::Vec2::ZERO };
        let moved = layer.shapes.iter().zip(&aligned.shapes).any(|(was, now)| (offset(now) - offset(was)).hypot() > CLOSE);
        if moved || (aligned.width - layer.width).abs() > CLOSE {
            return None;
        }
    }
    let off = |i: &&usize| matches!(layer.shapes.get(**i), Some(Shape::Component(c)) if c.info.alignment == Alignment::Disabled);
    Some(loose.iter().filter(off).count())
}

// ── The command ─────────────────────────────────────────────────────────────────────────────────

/// The glyph that the component shows.
struct Part {
    name: String,
    make: Make,
    accent: bool,
    /// Where the component stands on each layer that takes part.
    at: Vec<Affine>,
}

/// What the command did, for its reply.
struct Made {
    name: String,
    created: bool,
    layer: String,
    components: Vec<usize>,
    not_linked: Vec<Refused>,
    skipped: Vec<Value>,
    warnings: Vec<String>,
}

pub(super) fn component_from_selection(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("glyph.componentFromSelection", value)?;
    let mut t = Targets::parse(&p)?;
    if t.side != LayerSide::Foreground {
        return Err(p.bad("works on the foreground of a layer"));
    }
    if !(t.points.is_empty() && t.segments.is_empty() && t.anchors.is_empty() && t.guides.is_empty() && t.annotations.is_empty()) {
        return Err(p.bad("takes `shapes` only"));
    }
    let own = match p.opt_str("masters")? {
        Some("own") => true,
        None | Some("matching") => p.get("matchLayers") == Some(&Value::Bool(false)),
        Some(_) => return Err(p.bad("`masters` must be \"matching\" or \"own\"")),
    };
    let data = s.glyph_data()?;
    let mut done = Renumbered::default();
    let made = s.edit("Component from Selection", |font| make(font, &data, &p, &t, own, &mut done))?;
    s.hints_renumbered(done);
    t.layer = Some(made.layer.clone());
    t.shapes = made.components.iter().take(1).copied().collect();
    let not_linked: Vec<Value> = made.not_linked.iter().map(|(shapes, why)| json!({"shapes": shapes, "reason": why})).collect();
    Ok(json!({
        "name": made.name,
        "created": made.created,
        "glyph": t.glyph,
        "layer": made.layer,
        "component": made.components.first(),
        "components": made.components,
        "linked": made.components.len().saturating_sub(1),
        "notLinked": not_linked,
        "skipped": made.skipped,
        "warnings": made.warnings,
        "selection": t.to_json(),
    }))
}

/// The selected shapes of `layer`: `t`'s, or every path and component.
fn picked(p: &Params, t: &Targets, layer: &Layer) -> Result<BTreeSet<usize>> {
    let takes = |s: &Shape| matches!(s, Shape::Path(_) | Shape::Component(_));
    if t.shapes.is_empty() {
        let all: BTreeSet<usize> = layer.shapes.iter().enumerate().filter(|(_, s)| takes(s)).map(|(i, _)| i).collect();
        return if all.is_empty() { Err(p.bad("the layer has no paths or components to move")) } else { Ok(all) };
    }
    if let Some(i) = t.shapes.iter().find(|&&i| !layer.shapes.get(i).is_some_and(takes)) {
        return Err(p.bad(format!("shape {i} is not a path or a component")));
    }
    Ok(t.shapes.iter().copied().collect())
}

fn make(font: &mut Font, data: &GlyphData, p: &Params, t: &Targets, own: bool, done: &mut Renumbered) -> Result<Made> {
    let r = t.resolve(font)?;
    crate::check_unlocked(r.glyph)?;
    let id = r.layer.id.clone();
    if !r.layer.is_master_layer() {
        return Err(p.bad(format!("layer `{id}` is not a master layer: Component from Selection works on master layers")));
    }
    let picked = picked(p, t, r.layer)?;
    let glyph = Glyph::clone(r.glyph);
    let source = glyph.layers.iter().find(|l| l.id == id).ok_or_else(|| p.bad(format!("there is no layer `{id}`")))?;
    let (take, skipped) = layers(font, &glyph, source, own);
    let mut warnings = Vec::new();

    let plain = all_plain(&take, &picked);
    let accent = if plain { accent_of(font, data, &glyph, source, &picked) } else { None };
    let mut work = MAX_EQUAL_WORK;
    let wanted = p.opt_str("name")?;
    let found = if plain && wanted.is_none() { known(font, &glyph, &take, &picked, accent.as_deref(), &mut work)? } else { None };
    let (part, drawing) = match found {
        Some(Known { name, drawing, at }) => (Part { name, make: Make::Known, accent: accent.is_some(), at }, drawing),
        None => {
            let (name, make) = match (wanted, &accent) {
                (Some(name), _) if font.glyph(name).is_none() => (name.to_string(), Make::New),
                (None, None) => (part_name(font, &glyph.name), Make::New),
                (None, Some(accent)) => new_accent(font, accent),
                (Some(name), accent) => match accent.as_ref().map(|accent| new_accent(font, accent)) {
                    Some(new) if new.0 == name => new,
                    _ => return Err(p.bad(format!("there is already a glyph `{name}`: choose another name"))),
                },
            };
            let accent = accent.as_deref().is_some_and(|accent| is_a(&name, accent));
            let shapes: Vec<usize> = picked.iter().copied().collect();
            let drawing = if plain { take.iter().map(|l| outlines(l, &shapes)).collect() } else { Vec::new() };
            (Part { name, make, accent, at: Vec::new() }, drawing)
        }
    };

    let (mut places, mut not_linked) = (Vec::new(), Vec::new());
    if plain && !part.accent {
        let hung: Vec<_> = take.iter().map(|l| dressed(l)).collect();
        let among = (0..source.shapes.len()).filter(|i| !picked.contains(i) && is_plain(&take, &hung, *i)).collect();
        let search = Search { font, take: &take, among, flips: true, most: MAX_EQUAL };
        match equal(&search, &drawing, &mut work) {
            Some(found) => (places, not_linked) = found,
            None => warnings.push("the glyph has too many points to look for equal drawings: only the selected one is linked".to_string()),
        }
    }

    let mut taken = Vec::with_capacity(take.len());
    for (k, layer) in take.iter().enumerate() {
        let out = take_out(layer, k, &picked, &glyph.name, &part, &places, done);
        if out.dropped_hints > 0 {
            warnings.push(format!("layer `{}`: {} hints linked moved and kept shapes and were removed", layer.id, out.dropped_hints));
        }
        taken.push(out);
    }
    if part.make != Make::Known {
        store(font, data, &glyph, source, &part, taken.iter_mut().filter_map(|t| t.part.take()).collect(), done)?;
    }
    {
        let mut target = font.glyph_mut(&glyph.name)?;
        for out in &taken {
            if let Some(slot) = target.layers.iter_mut().find(|l| l.id == out.layer.id) {
                slot.clone_from(&out.layer);
            }
        }
    }
    if part.accent {
        let at: Vec<(String, usize)> = taken.iter().filter_map(|t| Some((t.layer.id.clone(), *t.placed.first()?))).collect();
        give_anchors(font, data, &glyph.name, &part, &at)?;
    }
    for (before, out) in take.iter().zip(&mut taken) {
        let now = Glyph::clone(font.glyph(&glyph.name).ok_or_else(|| p.bad("the glyph is gone"))?);
        let off = settle(font, &now, before, &mut out.layer, &out.placed)
            .ok_or_else(|| p.bad(format!("{}: automatic alignment would make the glyph look different", layer_title(font, before))))?;
        if off > 0 {
            warnings.push(format!("layer `{}`: automatic alignment is off for parts it would move: {off}", before.id));
            if let Some(slot) = font.glyph_mut(&glyph.name)?.layers.iter_mut().find(|l| l.id == out.layer.id) {
                slot.clone_from(&out.layer);
            }
        }
    }
    let components = taken.into_iter().next().map(|t| t.placed).unwrap_or_default();
    Ok(Made { created: part.make == Make::New, name: part.name, layer: id, components, not_linked, skipped, warnings })
}

/// Puts the drawings `parts` into the glyph `part`, which is made when it is not there.
fn store(font: &mut Font, data: &GlyphData, from: &Glyph, source: &Layer, part: &Part, parts: Vec<Layer>, done: &mut Renumbered) -> Result<()> {
    let name = part.name.as_str();
    if part.make == Make::New {
        let index = insertion_index(font, data, &Glyph::new(name));
        // A new accent stands for its character, as one added by its name does.
        let code = if part.accent && data.split_suffix(name).1.is_none() { data.lookup(name, &[]).unicode.map(|u| u.value) } else { None };
        let unicodes = code.filter(|code| !font.glyphs.iter().any(|g| g.unicodes.contains(code))).into_iter().collect();
        let empty: Vec<Layer> = font.masters.iter().map(|m| Layer::new(m.id.as_str(), from.layer(&m.id).map_or(source.width, |l| l.width))).collect();
        font.add_glyph_at(index, name, unicodes, source.width)?;
        let mut glyph = font.glyph_mut(name)?;
        glyph.layers = empty;
        // An underscore name makes a part that does not export (`components.underscoreNameNotExported`).
        glyph.export = !name.starts_with('_');
    }
    let mut glyph = font.glyph_mut(name)?;
    for new in parts {
        let place = |l: &Layer| l.master == new.master && l.info.attrs == new.info.attrs && l.is_master_layer() == new.is_master_layer();
        let at = glyph.layers.iter().position(|l| l.id == new.id).or_else(|| glyph.layers.iter().position(place));
        let Some(at) = at else {
            glyph.layers.push(new);
            continue;
        };
        if let Some(slot) = glyph.layers.get_mut(at) {
            slot.shapes = new.shapes;
            if !(slot.info.hints.is_empty() && new.info.hints.is_empty()) {
                slot.info.hints.clone_from(&new.info.hints);
                done.insert(name, &slot.id, LayerSide::Foreground);
            }
        }
    }
    Ok(())
}
