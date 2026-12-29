//! Component from Selection (`glyph.componentFromSelection`): the selected shapes become a glyph of their own and a component
//! of it stands where they were.
//!
//! - **Part of an outline** can be given as `points`: the nodes of one closed path that follow each other. A straight line
//!   between the two ends cuts them off as a closed path of their own, which becomes the component ([`cut`]). That is done on
//!   every layer that takes part, and only when every master does.
//! - **The glyph looks the same afterwards**, and the command proves it ([`keep_look`]): each layer that takes part is compared
//!   with what it was once the parts are aligned, and where it is more than [`CLOSE`] different anywhere, the command refuses
//!   and nothing changes. Automatic alignment is turned off on the components it would move, in the glyph and in the new one.
//! - The layers that take part are the masters and intermediate layers that are built like the edited one ([`layers`]).
//! - **Equal drawings are linked.** Closed paths of the glyph with the same drawing, moved or mirrored, become components in
//!   the same step ([`equal`]). Without a name, a `_part.` glyph that draws the same is used and no glyph is made.
//! - **An accent gets the name it has in the font** ([`accent_of`]): the stroke over the e in é becomes acutecomb. Where the
//!   font has drawn that one differently, it becomes a variant, acutecomb.001. An accent gets its anchors as Set Anchors
//!   gives them, with the attaching one where the letter holds it, and so does the letter below when it has none
//!   ([`give_anchors`]). Anchors placed by hand stay as they are. An accent stands once in a letter, so no equal drawings are
//!   looked for.
//! - **Other glyphs are named where they change**: letters that show the accent where nothing holds it ([`astray`]), and
//!   glyphs whose parts follow the new anchors ([`shifted`]).

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use glyphcraft_components::AnchorCache;
use glyphcraft_components::align::{anchored_place, anchored_places};
use glyphcraft_components::compose::{composition_of, is_mark, path_to};
use glyphcraft_components::default_anchors::{default_anchor_names, font_anchors};
use glyphcraft_components::first_places::{given_empty, moves_placed_parts};
use glyphcraft_components::own_names::OwnNames;
use glyphcraft_components::propagate::{BaseRead, base_read};
use glyphcraft_geom::{Affine, Line, Point, Rect, Shape as _, round_to_grid};
use glyphcraft_hinting::{RemapMode, RemapReport, Renumbered, Upkeep, remap_layer};
use glyphcraft_interp::labels::layer_title;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{
    Alignment, Anchor, Component, Font, Glyph, Layer, LayerSide, MAX_GLYPHS, Node, NodeId, NodeKind, Path, Shape, insertion_index,
};
use glyphcraft_pathops::Contour;
use glyphcraft_pathops::matcher::{Match, MatchOptions, match_outline_where};
use serde_json::{Value, json};

use super::common::grid;
use super::detect::{base_outline, component, contour, dressed, replace_paths, rounded, settle_alignment};
use super::every_master::blends_with;
use super::make_shape::CLOSE;
use super::node::differs;
use super::same_look::{Look, look};
use super::shared::hint_shapes_on;
use super::*;
use crate::params::{Params, Targets};
use crate::{Told, followed};

const PART: &str = "_part.";
/// Most equal drawings of a glyph that are linked in one step.
const MAX_EQUAL: usize = 256;
/// Node comparisons each step of a call may make: looking for a glyph that is there, and for equal drawings.
const MAX_EQUAL_WORK: usize = 200_000_000;
/// Work units the layers may take to be compared with what they were ([`look`]).
const MAX_LOOK_WORK: usize = 1_000_000_000;
/// How exactly a distance is measured, on the safe side.
pub const MEASURED: f64 = 1e-3;
/// Most letters named in one warning.
const MAX_NAMED: usize = 8;

// ── Names ───────────────────────────────────────────────────────────────────────────────────────

/// `base` with `.001`, `.002`… appended, the first that is free.
fn numbered(font: &Font, base: &str) -> Option<String> {
    (1..=MAX_GLYPHS).map(|n| format!("{base}.{n:03}")).find(|n| font.glyph(n).is_none())
}

/// `_part.` and the glyph's name, with `.001`, `.002`… appended while the name is taken.
pub fn part_name(font: &Font, glyph: &str) -> String {
    let base = format!("{PART}{glyph}");
    if font.glyph(&base).is_none() {
        return base;
    }
    numbered(font, &base).unwrap_or(base)
}

/// Whether `name` is `accent` or a variant of it.
fn is_a(name: &str, accent: &str) -> bool {
    name.strip_prefix(accent).is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

fn has_drawing(glyph: &Glyph) -> bool {
    glyph.layers.iter().any(|l| !l.shapes.is_empty())
}

/// The glyph a new drawing of `accent` goes into: the accent itself while the font has none or an empty one that is not locked,
/// else a variant.
pub fn new_accent(font: &Font, accent: &str) -> (String, Make) {
    match font.glyph(accent) {
        None => (accent.to_string(), Make::New),
        Some(glyph) if !has_drawing(glyph) && !glyph.info.locked => (accent.to_string(), Make::Fill),
        Some(_) => (numbered(font, accent).unwrap_or_else(|| accent.to_string()), Make::New),
    }
}

/// The accent that the shapes `picked` of `layer` draw: the one mark of the glyph's composition that is not there as a
/// component, when the shapes stand on its side of everything else on the layer.
pub fn accent_of(font: &Font, data: &GlyphData, glyph: &Glyph, layer: &Layer, picked: &BTreeSet<usize>) -> Option<String> {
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
    let names = default_anchor_names(font, data, &accent);
    let side = names.iter().find_map(|n| n.strip_prefix('_'))?;
    (is_beside(side, own.center(), rest) == Some(true)).then_some(accent)
}

/// Whether the middle of a drawing lies on the side `side` of the box `rest`, by the name of the anchor there. `None` for a side that
/// does not lie beside the letter.
pub fn is_beside(side: &str, middle: Point, rest: Rect) -> Option<bool> {
    match side {
        "top" => Some(middle.y > rest.y1),
        "bottom" | "ogonek" => Some(middle.y < rest.y0),
        "topright" | "topleft" => Some(middle.y > rest.y1 || middle.x > rest.x1 || middle.x < rest.x0),
        _ => None,
    }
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

pub fn all_plain(take: &[&Layer], picked: &BTreeSet<usize>) -> bool {
    let hung: Vec<_> = take.iter().map(|l| dressed(l)).collect();
    picked.iter().all(|&at| is_plain(take, &hung, at))
}

pub fn is_locked(layer: &Layer, at: usize) -> bool {
    matches!(layer.shapes.get(at), Some(Shape::Path(path)) if path.info.locked || path.nodes.iter().any(|n| n.locked))
}

fn outlines(layer: &Layer, shapes: &[usize]) -> Vec<Contour> {
    shapes.iter().filter_map(|&i| if let Some(Shape::Path(path)) = layer.shapes.get(i) { Some(contour(path)) } else { None }).collect()
}

// ── Cutting a drawing off an outline ───────────────────────────────────────────────────────────

/// The paths that `points` name, when each is named with all its on-curve nodes.
fn whole_paths(layer: &Layer, points: &[(usize, usize)]) -> Option<BTreeSet<usize>> {
    let shapes: BTreeSet<usize> = points.iter().map(|&(shape, _)| shape).collect();
    let chosen: HashSet<(usize, usize)> = points.iter().copied().collect();
    let whole = |&shape: &usize| match layer.shapes.get(shape) {
        Some(Shape::Path(path)) => {
            let handles = !path.nodes.iter().any(Node::on_curve);
            path.nodes.iter().enumerate().all(|(i, n)| chosen.contains(&(shape, i)) || !(handles || n.on_curve()))
        }
        _ => false,
    };
    shapes.iter().all(whole).then_some(shapes)
}

/// The on-curve nodes at the two ends of the nodes `chosen` of `path`, in the direction of the path.
fn ends_of(path: &Path, chosen: &BTreeSet<usize>) -> std::result::Result<(usize, usize), &'static str> {
    const ONE: &str = "select nodes that follow each other";
    let on: Vec<(usize, bool)> = path.nodes.iter().enumerate().filter(|(_, n)| n.on_curve()).map(|(i, _)| (i, chosen.contains(&i))).collect();
    let picked = on.iter().filter(|(_, picked)| *picked).count();
    if picked < 2 || picked >= on.len() {
        return Err("select part of the outline, at least two nodes");
    }
    let before = |i: usize| if i > 0 { on.get(i - 1) } else { on.last() };
    let mut starts = on.iter().enumerate().filter(|(i, (_, picked))| *picked && !before(*i).is_some_and(|(_, picked)| *picked));
    let (Some((at, &(first, _))), None) = (starts.next(), starts.next()) else { return Err(ONE) };
    let last = on.get(at.saturating_add(picked - 1).checked_rem(on.len()).unwrap_or(0)).ok_or(ONE)?.0;
    Ok((first, last))
}

/// `path` cut by a straight line from the node `first` to the node `last`: what is left, and the nodes from `first` to `last`.
/// Both are closed, and together they fill what `path` filled.
fn halves(path: &Path, first: usize, last: usize) -> std::result::Result<(Path, Path), &'static str> {
    const LEAVES: &str = "a straight line between the two ends would leave the drawing";
    if !path.closed {
        return Err("the outline is open");
    }
    let drawn = path.to_drawn_bez().map_err(|_| "the outline cannot be drawn")?;
    let whole = path.to_bez().map_err(|_| "the outline cannot be drawn")?;
    if drawn != whole {
        return Err("the outline has nodes that place themselves");
    }
    let len = path.nodes.len();
    let around = |from: usize, to: usize| -> Vec<Node> {
        let count = if to >= from { to - from } else { len.saturating_sub(from).saturating_add(to) };
        let mut nodes: Vec<Node> = (0..=count).filter_map(|k| path.nodes.get(from.saturating_add(k).checked_rem(len)?)).cloned().collect();
        // The line that closes it ends at the first node: neither end is a smooth join any more.
        if let Some(node) = nodes.first_mut() {
            node.kind = NodeKind::Line;
            (node.smooth, node.tangent) = (false, false);
        }
        if let Some(node) = nodes.last_mut() {
            (node.smooth, node.tangent) = (false, false);
        }
        nodes
    };
    let mut rest = path.clone();
    rest.nodes = around(last, first);
    let mut part = path.clone();
    part.nodes = around(first, last);
    // The two ends stay the nodes they were in what is left.
    for node in [0, part.nodes.len().saturating_sub(1)] {
        if let Some(node) = part.nodes.get_mut(node) {
            node.id = NodeId::default();
        }
    }
    let (Some(a), Some(b)) = (path.nodes.get(first), path.nodes.get(last)) else { return Err(LEAVES) };
    let line = Line::new(a.point(), b.point());
    let crossed = whole.segments().any(|s| s.intersect_line(line).iter().any(|hit| hit.line_t > 1e-6 && hit.line_t < 1.0 - 1e-6));
    let side = whole.area().signum();
    let fills = |p: &Path| p.to_bez().is_ok_and(|b| b.area() * side > 1.0);
    if crossed || !fills(&part) || !fills(&rest) {
        return Err(LEAVES);
    }
    Ok((rest, part))
}

/// The font with the drawing on `t.points` of the edited layer cut off as a path of its own, on every layer built like it,
/// and the shape index of that path. Every master has to be built like it.
fn cut(font: &Font, p: &Params, t: &Targets, own: bool, told: &mut Told) -> Result<(Font, usize)> {
    let r = t.resolve(font)?;
    let shape = t.points.first().map_or(0, |&(shape, _)| shape);
    if !t.shapes.is_empty() || t.points.iter().any(|&(other, _)| other != shape) {
        return Err(p.bad("select nodes of one path, or whole paths"));
    }
    let Some(Shape::Path(path)) = r.layer.shapes.get(shape) else { return Err(p.bad(format!("shape {shape} is not a path"))) };
    let chosen: BTreeSet<usize> = t.points.iter().map(|&(_, node)| node).collect();
    let (first, last) = ends_of(path, &chosen).map_err(|why| p.bad(why))?;
    let (take, skipped) = layers(font, r.glyph, r.layer, own);
    if own || !skipped.is_empty() {
        let unlike = skipped.iter().filter_map(|s| s.get("name").and_then(Value::as_str)).collect::<Vec<_>>().join(", ");
        return Err(p.bad(if own { "all masters are cut or none".to_string() } else { format!("built differently: {unlike}") }));
    }
    let mut new = Vec::with_capacity(take.len());
    for layer in take {
        let title = || layer_title(font, layer);
        if dressed(layer).contains(&shape) {
            return Err(p.bad(format!("{}: the outline holds a corner or a cap", title())));
        }
        if is_locked(layer, shape) {
            return Err(p.bad(format!("{}: the path is locked", title())));
        }
        let Some(Shape::Path(path)) = layer.shapes.get(shape) else { return Err(p.bad(format!("{}: built differently", title()))) };
        let (rest, part) = halves(path, first, last).map_err(|why| p.bad(format!("{}: {why}", title())))?;
        let mut cut = layer.clone();
        if let Some(slot) = cut.shapes.get_mut(shape) {
            *slot = Shape::Path(rest);
        }
        cut.shapes.insert(shape.saturating_add(1).min(cut.shapes.len()), Shape::Path(part).anew());
        if !cut.info.hints.is_empty() {
            let mut report = RemapReport::default();
            if let Some(renumbered) = remap_layer(layer, &cut, &r.glyph.name, RemapMode::Edit, &mut report) {
                cut = renumbered;
            }
            told.upkeep.add(&r.glyph.name, &cut.id, report);
        }
        new.push(cut);
    }
    let name = r.glyph.name.clone();
    let mut next = font.clone();
    {
        let mut glyph = next.glyph_mut(&name)?;
        for layer in new {
            if let Some(slot) = glyph.layers.iter_mut().find(|l| l.id == layer.id) {
                *slot = layer;
            }
        }
    }
    Ok((next, shape.saturating_add(1)))
}

// ── Equal drawings ──────────────────────────────────────────────────────────────────────────────

/// Paths that draw what the part draws: their shape indices, and how the part is placed there on each layer that takes part.
struct Place {
    shapes: Vec<usize>,
    at: Vec<Affine>,
}

/// Paths that draw it on the edited layer but can't be linked, and why.
pub type Refused = (Vec<usize>, String);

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
/// `take`, and holds no component of `glyph` on another one. An accent is not mirrored: its anchors would change sides. `None`
/// also when `work` is spent, which is then 0.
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
        if let Some(place) = places.into_iter().next()
            && path_to(font, &other.name, &glyph.name).is_none()
        {
            return Ok(Some(Known { name: other.name.clone(), drawing, at: place.at }));
        }
    }
    Ok(None)
}

// ── Taking the shapes out ───────────────────────────────────────────────────────────────────────

/// What becomes of the glyph the component shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Make {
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

/// Moves the shapes of `layer` at `picked` (sorted, all present) into a new
/// layer of glyph `name` and puts a component of `name` where the first of them was. Hints on
/// moved shapes only go with them, renumbered for the new layer; the others stay, and the end of the edit keeps them on their
/// nodes.
fn split(layer: &Layer, picked: &BTreeSet<usize>, name: &str, upkeep: &mut Upkeep) -> Split {
    let first = picked.first().copied().unwrap_or(0);
    let mut part = Layer::new(layer.master.as_str(), layer.width);
    let mut rest = layer.clone();
    rest.shapes = Vec::with_capacity(layer.shapes.len().saturating_sub(picked.len()).saturating_add(1));
    for (i, shape) in layer.shapes.iter().enumerate() {
        if i == first {
            rest.shapes.push(Shape::Component(Component::new(name, 0.0, 0.0)).anew());
        }
        if picked.contains(&i) {
            part.shapes.push(shape.clone());
        } else {
            rest.shapes.push(shape.clone());
        }
    }
    let mut dropped_hints = 0;
    if !layer.info.hints.is_empty() {
        let len = layer.shapes.len();
        let (mut stay, mut go) = (Vec::new(), Vec::new());
        for h in layer.info.hints.iter() {
            let refs = hint_shapes_on(h, &layer.shapes);
            if refs.iter().all(|i| *i >= len || !picked.contains(i)) {
                stay.push(h.clone());
            } else if refs.iter().all(|i| picked.contains(i)) {
                go.push(h.clone());
            } else if glyphcraft_hinting::follows_nodes(h, &layer.shapes) {
                // Kept on its nodes on the kept shapes; what sits on moved ones is unlinked or reported.
                stay.push(h.clone());
            } else {
                dropped_hints += 1;
            }
        }
        rest.info.hints = stay;
        if !go.is_empty() {
            part.info.hints = go;
            let mut report = RemapReport::default();
            if let Some(renumbered) = remap_layer(layer, &part, name, RemapMode::Edit, &mut report) {
                part = renumbered;
            }
            upkeep.add(name, &part.id, report);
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
fn take_out(layer: &Layer, k: usize, picked: &BTreeSet<usize>, part: &Part, places: &[Place], upkeep: &mut Upkeep) -> Taken {
    let at = |at: &[Affine]| component(&part.name, at.get(k).copied().unwrap_or(Affine::IDENTITY));
    if part.make == Make::Known {
        let own = (picked.iter().copied().collect(), at(&part.at));
        let entries: Vec<(Vec<usize>, Component)> = std::iter::once(own).chain(places.iter().map(|p| (p.shapes.clone(), at(&p.at)))).collect();
        let (layer, placed) = replace_paths(layer, &entries);
        return Taken { layer, part: None, placed, dropped_hints: 0 };
    }
    let first = picked.first().copied().unwrap_or(0);
    let Split { part: mut drawn, rest, dropped_hints } = split(layer, picked, &part.name, upkeep);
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
    let (layer, placed) = replace_paths(&rest, &entries);
    Taken { layer, part: Some(drawn), placed, dropped_hints }
}

// ── The accent's anchors, alignment ─────────────────────────────────────────────────────────────

/// Adds the default anchors that the layers `ids` of `name` lack, and returns them as (layer, anchor). A layer whose drawing
/// can't be read stays as it is.
fn add_defaults(font: &mut Font, data: &GlyphData, own: &OwnNames, name: &str, ids: &[String]) -> Result<HashSet<(String, String)>> {
    let mut given = HashSet::new();
    for id in ids {
        let Ok(mut new) = font_anchors(font, data, own, name, id) else { continue };
        let step = grid(font);
        for anchor in &mut new {
            (anchor.x, anchor.y) = (round_to_grid(anchor.x, step), round_to_grid(anchor.y, step));
        }
        if let Some(layer) = font.glyph_mut(name)?.layers.iter_mut().find(|l| l.id == *id) {
            given.extend(new.iter().map(|a| (id.clone(), a.name.clone())));
            layer.anchors.extend(new);
        }
    }
    Ok(given)
}

fn attaches(layer: &Layer) -> bool {
    layer.anchors.iter().any(is_attaching)
}

fn is_attaching(anchor: &Anchor) -> bool {
    anchor.name.len() > 1 && anchor.name.starts_with('_')
}

/// Gives the accent `part`, whose component stands at the shape index `at` on each of those layers of `glyph`, the anchors
/// it lacks, and the letter below its own on the layers where nothing holds the accent. Where all anchors a new drawing
/// attaches by are given here, they go where the letter holds them, so that the accent stands where it was drawn. A letter, and
/// an accent that was drawn already, get nothing that would move a part of another letter. `old`: the font before the command.
fn give_anchors(font: &mut Font, old: &Font, data: &GlyphData, glyph: &str, part: &Part, at: &[(String, usize)]) -> Result<()> {
    let own = OwnNames::of(font, data);
    let name = part.name.as_str();
    let mut next = font.clone();
    if part.make == Make::Fill {
        // Those a layer got while it was empty stand where a drawing was expected. Others were placed by hand.
        let usual = default_anchor_names(font, data, name);
        for layer in &mut next.glyph_mut(name)?.layers {
            if given_empty(old, data, name, &layer.id) {
                layer.anchors.retain(|a| a.info.locked || !usual.contains(&a.name));
            }
        }
    }
    let ids = |font: &Font, name: &str, wanted: &dyn Fn(&Layer) -> bool| -> Vec<String> {
        let Some(glyph) = font.glyph(name) else { return Vec::new() };
        glyph.layers.iter().filter(|l| l.is_source_layer() && wanted(l)).map(|l| l.id.clone()).collect()
    };
    let lacking = ids(&next, name, &|l| part.make != Make::Known || !attaches(l));
    let locked = |name: &str| font.glyph(name).is_none_or(|g| g.info.locked);
    let mut given = HashSet::new();
    if part.make != Make::Known || !locked(name) {
        let more = add_defaults(&mut next, data, &own, name, &lacking)?;
        if part.make != Make::Known || !moves_placed_parts(font, data, &next, std::slice::from_ref(&part.name), glyph) {
            *font = next;
            given = more;
        }
    }

    // The layers on which an anchor holds the accent.
    let held = |font: &Font| -> HashSet<String> {
        at.iter().filter(|(id, shape)| matches!(anchored_place(font, data, glyph, id, *shape), Ok(Some(_)))).map(|(id, _)| id.clone()).collect()
    };
    let before = held(font);
    if before.len() < at.len() {
        let shapes = at.first().and_then(|(id, _)| font.glyph(glyph)?.layers.iter().find(|l| l.id == *id)).map(|l| l.shapes.clone());
        let letter = shapes.unwrap_or_default().into_iter().find_map(|s| match s {
            Shape::Component(c) if c.glyph != name && !is_mark(font, data, &c.glyph) => Some(c.glyph),
            _ => None,
        });
        if let Some(letter) = letter.filter(|letter| font.glyph(letter).is_some_and(|g| !g.info.locked)) {
            let mut next = font.clone();
            let drawn = ids(font, &letter, &|l| !l.shapes.is_empty() && !before.contains(&l.id));
            add_defaults(&mut next, data, &own, &letter, &drawn)?;
            if held(&next).len() > before.len() && !moves_placed_parts(font, data, &next, &[letter], glyph) {
                *font = next;
            }
        }
    }

    if part.make == Make::Known {
        return Ok(());
    }
    for (id, shape) in at {
        let Ok(Some(place)) = anchored_place(font, data, glyph, id, *shape) else { continue };
        let is_given = |a: &Anchor| given.contains(&(id.clone(), a.name.clone()));
        if let Some(layer) = font.glyph_mut(name)?.layers.iter_mut().find(|l| l.id == *id)
            && layer.anchors.iter().filter(|a| is_attaching(a)).all(is_given)
        {
            for anchor in layer.anchors.iter_mut().filter(|a| is_attaching(a)) {
                anchor.x += place.x;
                anchor.y += place.y;
            }
        }
    }
    Ok(())
}

/// Turns automatic alignment off on the components of `glyph`'s layers `ids` that it would move by more than `tol`, or on all
/// of a layer that would get another width. Adds the layers, with how many components that are, to `off`.
fn settle(font: &mut Font, data: &GlyphData, glyph: &str, ids: &[String], tol: f64, off: &mut Vec<String>) -> Result<()> {
    let Some(now) = font.glyph(glyph).map(|g| Glyph::clone(g)) else { return Ok(()) };
    let mut cache = AnchorCache::new(data);
    for layer in now.layers.iter().filter(|l| ids.contains(&l.id)) {
        let is_on = |s: &Shape| matches!(s, Shape::Component(c) if c.info.alignment != Alignment::Disabled);
        let on: Vec<usize> = layer.shapes.iter().enumerate().filter(|(_, s)| is_on(s)).map(|(i, _)| i).collect();
        let mut held = layer.clone();
        settle_alignment(font, &now, &mut held, &on, tol, &mut cache);
        let left = held.shapes.iter().filter(|s| is_on(s)).count();
        if left == on.len() {
            continue;
        }
        off.push(format!("`{glyph}`, layer `{}`: automatic alignment is off for parts it would move: {}", layer.id, on.len().saturating_sub(left)));
        if let Some(slot) = font.glyph_mut(glyph)?.layers.iter_mut().find(|l| l.id == layer.id) {
            *slot = held;
        }
    }
    Ok(())
}

/// The layers `ids` of `glyph` drawn as they were in `old`, with the parts in `font` as they are when they can stay aligned: that
/// is tried first, then with alignment off where it moves a part more than [`CLOSE`], then where it moves one at all. The font as
/// the command leaves it once the parts are aligned, or why the glyph would look different.
fn keep_look(
    font: &mut Font,
    old: &Font,
    data: &GlyphData,
    glyph: &str,
    part: &Part,
    ids: &[String],
    warnings: &mut Vec<String>,
) -> Result<std::result::Result<Font, String>> {
    let mut why = String::new();
    for tol in [None, Some(CLOSE), Some(0.0)] {
        let mut next = font.clone();
        let mut off = Vec::new();
        if let Some(tol) = tol {
            if part.make != Make::Known {
                // What is taken out keeps its place in the new glyph exactly, since the letter adds what it is off.
                let all: Vec<String> = next.glyph(&part.name).map(|g| g.layers.iter().map(|l| l.id.clone()).collect()).unwrap_or_default();
                settle(&mut next, data, &part.name, &all, 0.0, &mut off)?;
            }
            settle(&mut next, data, glyph, ids, tol, &mut off)?;
        }
        let done = match followed(old, &next, data) {
            Ok(done) => done,
            Err(e) => return Ok(Err(format!("the parts cannot be aligned: {e}"))),
        };
        let mut work = MAX_LOOK_WORK;
        let (mut other, mut unseen) = (None, false);
        for id in ids {
            match look(old, &done, glyph, id, CLOSE + MEASURED, &mut work) {
                Look::Same => {}
                Look::Unknown => unseen = true,
                Look::Other(reason) => {
                    other = Some((id, reason));
                    break;
                }
            }
        }
        if let Some((id, reason)) = other {
            if why.is_empty() {
                let layer = old.glyph(glyph).and_then(|g| g.layers.iter().find(|l| l.id == *id));
                why = format!("{}: {reason}", layer.map_or_else(|| id.clone(), |l| layer_title(old, l)));
            }
            continue;
        }
        if unseen {
            if tol != Some(0.0) {
                // Not seen, so the way that moves the least.
                continue;
            }
            off.push("the glyph has too many points to compare it with what it was: check how it looks".to_string());
        }
        warnings.append(&mut off);
        *font = next;
        return Ok(Ok(done));
    }
    Ok(Err(why))
}

/// The letters of `new` that show the new drawing of the accent `name` where no anchor holds it; the layers `ids` of `glyph`
/// are left out.
fn astray(new: &Font, data: &GlyphData, name: &str, glyph: &str, ids: &[String]) -> Vec<String> {
    let mut cache = AnchorCache::new(data);
    let mut is_off = |user: &Glyph, layer: &Layer| {
        let parts = layer.shapes.iter().enumerate().filter_map(|(i, s)| if let Shape::Component(c) = s { Some((i, c)) } else { None });
        let shown: Vec<(usize, &Component)> = parts.filter(|(_, c)| c.glyph == name).collect();
        if !layer.is_source_layer() || (user.name == glyph && ids.contains(&layer.id)) || shown.is_empty() {
            return false;
        }
        let places = anchored_places(new, user, layer, &mut cache).unwrap_or_default();
        let stands = |i: usize, c: &Component| {
            let place = places.iter().find(|(shape, _)| *shape == i);
            place.is_some_and(|(_, at)| (at.to_vec2() - c.affine().translation()).hypot() <= CLOSE)
        };
        shown.into_iter().any(|(i, c)| !stands(i, c))
    };
    new.glyphs.iter().filter(|user| user.layers.iter().any(|l| is_off(user, l))).map(|user| user.name.clone()).collect()
}

/// The glyphs in which a part stands elsewhere in `new` than in `old`, or whose width is another one: they are built on what got
/// anchors. A part that drew nothing in `old` may move. The glyph `part` and the layers `ids` of `glyph` are left out.
fn shifted(old: &Font, new: &Font, part: &str, glyph: &str, ids: &[String]) -> Vec<String> {
    let drew = |c: &Component| old.glyph(&c.glyph).is_some_and(|g| has_drawing(g));
    let moved = |a: &Component, b: &Component| {
        let apart = |(a, b): (f64, f64)| (a - b).abs() > MEASURED;
        a.glyph == b.glyph && drew(a) && a.affine().as_coeffs().into_iter().zip(b.affine().as_coeffs()).any(apart)
    };
    let differs = |was: &Layer, now: &Layer| {
        let parts = |(a, b): (&Shape, &Shape)| matches!((a, b), (Shape::Component(a), Shape::Component(b)) if moved(a, b));
        (was.width - now.width).abs() > MEASURED || was.shapes.iter().zip(&now.shapes).any(parts)
    };
    let is_shifted = |now: &Arc<Glyph>| {
        let Some(was) = old.glyph(&now.name).filter(|was| now.name != part && !Arc::ptr_eq(was, now)) else { return false };
        let others = now.layers.iter().filter(|l| now.name != glyph || !ids.contains(&l.id));
        others.filter_map(|l| Some((was.layers.iter().find(|w| w.id == l.id)?, l))).any(|(was, now)| differs(was, now))
    };
    new.glyphs.iter().filter(|g| is_shifted(g)).map(|g| g.name.clone()).collect()
}

/// The first of `names`, and how many more there are.
fn some_of(names: &[String]) -> String {
    let named = names.iter().take(MAX_NAMED).map(String::as_str).collect::<Vec<_>>().join(", ");
    let more = names.len().saturating_sub(MAX_NAMED);
    if more > 0 { format!("{named} and {more} more") } else { named }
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
pub struct Made {
    pub name: String,
    pub created: bool,
    pub layer: String,
    pub components: Vec<usize>,
    pub not_linked: Vec<Refused>,
    pub skipped: Vec<Value>,
    pub warnings: Vec<String>,
}

/// What the command would do with `t` and answer, `params` being those of the command; the font stays as it is.
pub fn trial(font: &Font, data: &GlyphData, t: &Targets, params: &Value) -> Result<Value> {
    let p = Params::new("glyph.componentFromSelection", params)?;
    let made = make(&mut font.clone(), data, &p, t, false, &mut Told::default())?;
    Ok(json!({
        "name": made.name,
        "created": made.created,
        "linked": made.components.len().saturating_sub(1),
        "notLinked": refusals(&made.not_linked),
        "skipped": made.skipped,
    }))
}

pub fn refusals(not_linked: &[Refused]) -> Vec<Value> {
    not_linked.iter().map(|(shapes, why)| json!({"shapes": shapes, "reason": why})).collect()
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

pub fn make(font: &mut Font, data: &GlyphData, p: &Params, t: &Targets, own: bool, told: &mut Told) -> Result<Made> {
    if !t.points.is_empty() {
        let r = t.resolve(font)?;
        crate::check_unlocked(r.glyph)?;
        // Nodes that are all of their paths stand for those paths.
        if let Some(shapes) = whole_paths(r.layer, &t.points) {
            let mut whole = t.clone();
            whole.points = Vec::new();
            whole.shapes.extend(shapes);
            whole.shapes.sort_unstable();
            whole.shapes.dedup();
            return make(font, data, p, &whole, own, told);
        }
        let (next, part) = cut(font, p, t, own, told)?;
        let mut whole = t.clone();
        whole.points = Vec::new();
        whole.shapes = vec![part];
        // What follows looks the same as the cut font, which fills what the font filled.
        let mut done = next;
        let made = make(&mut done, data, p, &whole, own, told)?;
        *font = done;
        return Ok(made);
    }
    let r = t.resolve(font)?;
    crate::check_unlocked(r.glyph)?;
    let id = r.layer.id.clone();
    if !r.layer.is_master_layer() {
        return Err(p.bad(format!("layer `{id}` is not a master layer: Component from Selection works on master layers")));
    }
    let picked = picked(p, t, r.layer)?;
    let old = font.clone();
    let glyph = Glyph::clone(r.glyph);
    let source = glyph.layers.iter().find(|l| l.id == id).ok_or_else(|| p.bad(format!("there is no layer `{id}`")))?;
    let (take, skipped) = layers(font, &glyph, source, own);
    let mut warnings = Vec::new();

    let plain = all_plain(&take, &picked);
    let accent = if plain { accent_of(font, data, &glyph, source, &picked) } else { None };
    let wanted = p.opt_str("name")?;
    let mut work = MAX_EQUAL_WORK;
    let found = if plain && wanted.is_none() { known(font, &glyph, &take, &picked, accent.as_deref(), &mut work)? } else { None };
    if work == 0 {
        warnings.push("the font has too many parts to compare them all: one that draws the same may be there already".to_string());
    }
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
        let search = Search { font, take: &take, among, flips: true, most: MAX_EQUAL + 1 };
        work = MAX_EQUAL_WORK;
        match equal(&search, &drawing, &mut work) {
            Some(found) => {
                (places, not_linked) = found;
                if places.len() > MAX_EQUAL {
                    places.truncate(MAX_EQUAL);
                    warnings.push(format!("more than {MAX_EQUAL} drawings are equal: only the first {MAX_EQUAL} are linked"));
                }
            }
            None => warnings.push("the glyph has too many points to look for equal drawings: only the selected one is linked".to_string()),
        }
    }

    let mut taken = Vec::with_capacity(take.len());
    for (k, layer) in take.iter().enumerate() {
        let out = take_out(layer, k, &picked, &part, &places, &mut told.upkeep);
        if out.dropped_hints > 0 {
            warnings.push(format!(
                "layer `{}`: {} {hints} removed",
                layer.id,
                out.dropped_hints,
                hints = glyphcraft_model::noun(
                    out.dropped_hints,
                    "hint linked moved and kept shapes and was",
                    "hints linked moved and kept shapes and were"
                )
            ));
        }
        taken.push(out);
    }
    if part.make != Make::Known {
        store(font, data, &glyph, source, &part, taken.iter_mut().filter_map(|t| t.part.take()).collect(), &mut told.done)?;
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
        give_anchors(font, &old, data, &glyph.name, &part, &at)?;
    }
    let ids: Vec<String> = taken.iter().map(|t| t.layer.id.clone()).collect();
    let settled = keep_look(font, &old, data, &glyph.name, &part, &ids, &mut warnings)?.map_err(|why| p.bad(why))?;
    if part.accent && part.make != Make::Known {
        let letters = astray(&settled, data, &part.name, &glyph.name, &ids);
        if !letters.is_empty() {
            warnings.push(format!("`{}` shows where no anchor holds it in {}", part.name, some_of(&letters)));
        }
    }
    let others = shifted(&old, &settled, &part.name, &glyph.name, &ids);
    if !others.is_empty() {
        warnings.push(format!("parts move, or the width changes, in {}", some_of(&others)));
    }
    if part.make == Make::New {
        crate::base_groups::join(font, data, std::slice::from_ref(&part.name))?;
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
    for mut new in parts {
        // The layer it goes into numbers its own shapes and hints.
        new.forget_ids();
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
