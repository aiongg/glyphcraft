//! A serif or a stroke end that is only drawn gives way to a shared shape: `glyph.addShape` with `replace`.
//!
//! - The drawing goes out of the path, and the plain corner comes back: where the side of the stem, extended, meets the level
//!   edge, on each layer its own.
//! - The glyph without its drawings is then searched again ([`Planner::look`]), so that such a corner is held to the same rules
//!   as any other one: room, ink, and what hangs beside it.
//! - A drawing goes only where every layer has the same one, by its nodes ([`Place::unlike`]): the nodes that are a serif in one
//!   master are a part of the stem in another.
//! - Where the shape would not hang afterwards, on any layer, the drawing stays, and the others are tried without it.
//! - All layers that blend with each other change together, or none.

use std::collections::{HashMap, HashSet};

use glyphcraft_geom::{Point, round_to_grid};
use glyphcraft_hinting::{RemapMode, RemapReport, remap_layer};
use glyphcraft_model::{Glyph, Layer, NodeKind, Path, Shape};
use glyphcraft_pathops::stem_ends::NoEnd;

use super::drawn_shape::{Run, without};
use super::node::Differs;
use super::shape_places::{Found, Group, Place, Planner, State, Why, taking_part};

/// A glyph whose drawings gave way.
pub(super) struct Cleared {
    /// It has plain corners in their place, and its hints are on their nodes.
    pub glyph: Glyph,
    /// What it has for the shape.
    pub found: Found,
    /// The places of `found` that had a drawing.
    pub gave_way: HashSet<usize>,
    /// What became of the hints.
    pub report: RemapReport,
}

/// Takes the drawings out of `glyph` that the shape can take the place of, `step` being the font's grid. `found` is what the
/// glyph has as it is; those of its places that keep their drawing then say why. `None` where all do. With the work used up
/// ([`Planner::work`] is 0) the answer does not count.
pub(super) fn clear(planner: &mut Planner<'_>, step: f64, glyph: &Glyph, found: &mut Found) -> Option<Cleared> {
    let drawn: Vec<usize> = found.places.iter().enumerate().filter(|(_, p)| p.state == State::OwnDrawing).map(|(i, _)| i).collect();
    let apart = if drawn.is_empty() { None } else { left_behind(planner, glyph, found) };
    let mut chosen: Vec<usize> = Vec::new();
    for &i in &drawn {
        let Some(place) = found.places.get(i) else { continue };
        let fault = apart.clone().map(|layer| (Why::Unmatched, layer)).or_else(|| fault(glyph, &found.layers, place));
        let meets = |other: &Place| other.drawn.iter().flatten().any(|a| place.drawn.iter().flatten().any(|b| a.meets(b, place.len)));
        let shared = chosen.iter().filter_map(|c| found.places.get(*c)).any(meets);
        match (fault, found.places.get_mut(i)) {
            (Some((why, layer)), Some(place)) => place.state = State::No(why, Some(layer)),
            _ if shared => {}
            _ => chosen.push(i),
        }
    }
    while !chosen.is_empty() {
        let (plain, report) = plain(step, glyph, found, &chosen)?;
        let mut after = planner.look(&plain, true)?;
        if planner.work == 0 {
            return None;
        }
        let numbers = Numbers::of(found, &chosen);
        let place_of = |after: &Found, place: &Place| after.places.iter().position(|p| p.path == place.path && p.nodes == numbers.after(place));
        let mut gave_way = HashSet::new();
        let mut kept: Vec<(usize, State, Option<String>)> = Vec::new();
        for &i in &chosen {
            let at = found.places.get(i).and_then(|place| place_of(&after, place));
            match at.and_then(|at| Some((at, after.places.get(at)?))) {
                Some((at, place)) if place.takes(true) => {
                    gave_way.insert(at);
                }
                Some((_, place)) => kept.push((i, place.state.clone(), place.detail.clone())),
                None => {
                    let why = if let Group::NotPossible(why) = after.group { why } else { Why::End(NoEnd::NoStem) };
                    kept.push((i, State::No(why, None), None));
                }
            }
        }
        if kept.is_empty() {
            // The drawings that stay are found again, and say why.
            for place in drawn.iter().filter(|i| !chosen.contains(i)).filter_map(|i| found.places.get(*i)) {
                let at = place_of(&after, place);
                if let Some(again) = at.and_then(|at| after.places.get_mut(at)).filter(|p| p.state == State::OwnDrawing) {
                    (again.state, again.detail) = (place.state.clone(), place.detail.clone());
                }
            }
            return Some(Cleared { glyph: plain, found: after, gave_way, report });
        }
        for (i, state, detail) in kept {
            chosen.retain(|c| *c != i);
            if let Some(place) = found.places.get_mut(i) {
                (place.state, place.detail) = (state, detail);
            }
        }
    }
    None
}

/// The layer that blends with those of `found` and would no longer: one that is not looked at, as with `layer`, or that lists a
/// path from another node on.
fn left_behind(planner: &Planner<'_>, glyph: &Glyph, found: &Found) -> Option<String> {
    let own = glyph.layers.iter().find(|l| found.layers.first() == Some(&l.id))?;
    let (all, skipped) = taking_part(planner.font, glyph, own);
    let other = all.iter().map(|l| &l.id).find(|id| !found.layers.contains(id)).cloned();
    let text = |entry: &serde_json::Value, key: &str| entry.get(key).and_then(serde_json::Value::as_str).map(str::to_string);
    other.or_else(|| skipped.iter().find(|s| text(s, "why").as_deref() == Some(Differs::Start.word())).and_then(|s| text(s, "layer")))
}

fn path_of(layer: &Layer, shape: usize) -> Option<&Path> {
    layer.shapes.get(shape).and_then(|s| if let Shape::Path(path) = s { Some(path) } else { None })
}

/// The nodes of the stem's side at `run`: where the drawing leaves it, and the one that ends its segment.
fn side(run: &Run, len: usize) -> Option<(usize, usize)> {
    if run.leaves { Some((run.first, run.first)) } else { run.last(len).and_then(|last| Some((last, last.checked_add(1)?.checked_rem(len)?))) }
}

/// Why the drawing of `place` cannot go on one of `layers`, and which one that is.
fn fault(glyph: &Glyph, layers: &[String], place: &Place) -> Option<(Why, String)> {
    let of_layer = |id: &String| {
        let path = path_of(glyph.layers.iter().find(|l| l.id == *id)?, place.path)?;
        let node = |n: usize| path.nodes.get(n);
        let runs = || place.drawn.iter().flatten();
        // A curve that is only straight on the layer where the stem was found would be bent by its new end.
        let bent = |run: &Run| side(run, place.len).and_then(|(_, end)| node(end)).is_none_or(|n| n.kind != NodeKind::Line);
        if runs().flat_map(|run| run.nodes(place.len)).filter_map(node).any(|n| n.locked) {
            Some(Why::LockedNode)
        } else if runs().any(bent) {
            Some(Why::Bent)
        } else {
            None
        }
    };
    let found = layers.iter().find_map(|id| Some((of_layer(id)?, id.clone())));
    found.or_else(|| place.unlike.clone().map(|id| (Why::Unlike, id)))
}

/// `glyph` with plain corners in place of the drawings of `chosen`.
fn plain(step: f64, glyph: &Glyph, found: &Found, chosen: &[usize]) -> Option<(Glyph, RemapReport)> {
    let mut out = glyph.clone();
    let mut report = RemapReport::default();
    for id in &found.layers {
        let layer = out.layers.iter_mut().find(|l| l.id == *id)?;
        let (mut runs, mut hosts) = (Vec::new(), Vec::new());
        for place in chosen.iter().filter_map(|i| found.places.get(*i)) {
            let (_, points) = place.seats.iter().find(|(layer, _)| layer == id)?;
            for (run, at) in place.drawn.iter().zip(points).filter_map(|(run, at)| Some(((*run)?, *at))) {
                let from = path_of(layer, place.path)?.nodes.get(side(&run, place.len)?.0)?;
                // An upright side stays where it is, also between two grid lines.
                let x = if at.x == from.x { at.x } else { round_to_grid(at.x, step) };
                runs.push(run);
                hosts.push(vec![Point::new(x, at.y)]);
            }
        }
        let (mut new, _) = without(layer, &runs, &hosts)?;
        if let Some(moved) = remap_layer(layer, &new, &glyph.name, RemapMode::Edit, &mut report) {
            new = moved;
        }
        *layer = new;
    }
    Some((out, report))
}

/// The numbers the nodes have once the drawings of some places are gone, by path. The nodes of a drawing have that of its corner.
struct Numbers(HashMap<usize, Vec<usize>>);

impl Numbers {
    fn of(found: &Found, chosen: &[usize]) -> Numbers {
        let mut lengths: HashMap<usize, usize> = HashMap::new();
        let mut taken: HashMap<(usize, usize), usize> = HashMap::new();
        let places = chosen.iter().filter_map(|i| found.places.get(*i));
        for (k, (place, run)) in places.flat_map(|p| p.drawn.iter().flatten().map(move |run| (p, run))).enumerate() {
            lengths.insert(place.path, place.len);
            taken.extend(run.nodes(place.len).map(|n| ((place.path, n), k)));
        }
        let of_path = |(path, len): (usize, usize)| {
            let mut corners: HashMap<usize, usize> = HashMap::new();
            let mut next = 0usize;
            let mut number = || {
                next += 1;
                next - 1
            };
            let numbers = (0..len).map(|n| match taken.get(&(path, n)) {
                Some(k) => *corners.entry(*k).or_insert_with(&mut number),
                None => number(),
            });
            (path, numbers.collect())
        };
        Numbers(lengths.into_iter().map(of_path).collect())
    }

    /// The nodes of `place` afterwards.
    fn after(&self, place: &Place) -> Vec<usize> {
        let number = |n: &usize| self.0.get(&place.path).map_or(Some(*n), |numbers| numbers.get(*n).copied());
        place.nodes.iter().filter_map(number).collect()
    }
}
