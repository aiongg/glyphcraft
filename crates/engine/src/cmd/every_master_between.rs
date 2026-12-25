//! Whether the weights between two masters are still drawn right after a step that has worked out on each drawing how many nodes there
//! are ([`super::marks`]).
//!
//! The step is made on the drawing halfway between the two as well. That has to give about the shape that is halfway between its two
//! results: whatever nodes it made, only a wrong pairing makes these clearly differ. Shapes are compared, not nodes.
//!
//! A command can take a size from the master, such as its stems or what its corner shape looks like there. So a result that is far from the
//! halfway one is compared with that of the other master too, and counts only as far as it isn't between the two. Two masters that didn't
//! pair up before the step lose ink halfway already; that isn't the step's doing, and is taken off.
//!
//! The check runs the step again for each other master, so a preview leaves it out ([`Session::leaves_out_checks`]).

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use glyphcraft_geom::{Affine, BezPath, PathEl, Point, Rect, Shape as _, flatten};
use glyphcraft_model::{Font, Layer, Path, Shape};
use glyphcraft_pathops::coverage_difference;
use serde_json::{Map, Value, json};

use super::{holds, layer_of, on_layer, put_font};
use crate::{EngineError, Result, Session};

/// The box round two drawings is compared at this many pixels along its longer side at most.
const PIXELS: f64 = 400.0;
/// How exactly the length of an outline is measured, and a curve of an open path drawn as lines, in units.
const ACCURACY: f64 = 0.1;
/// Half the width an open path is compared with, in units: it has no ink of its own.
const HALF_LINE: f64 = 5.0;

/// How far the outline halfway may be from where the step draws it, on the mean over its length, in units. Of real letters, those from
/// 1.64 up were visibly dented and those up to 1.54 were not.
const FURTHEST: f64 = 1.6;
/// The commands whose drawing halfway was found to tell a right pairing from a wrong one, on real letters. For every other one what the
/// nodes themselves tell ([`super::order::is_sure`]) has to do: the lines of a hatch stand elsewhere halfway, and so does a cut or an
/// opening along a line, which can miss that drawing.
const HALFWAY: &[&str] = &[
    "filter.extrude",
    "filter.offsetCurve",
    "filter.roundCorners",
    "path.eraseOpenCorners",
    "path.removeOverlap",
    "transform.booleanIntersect",
    "transform.booleanSubtract",
];

#[cfg(test)]
thread_local! {
    pub(super) static LIMIT: std::cell::Cell<Option<f64>> = const { std::cell::Cell::new(Some(FURTHEST)) };
}

/// Whether the drawing halfway tells whether the command `id` left the masters paired.
pub(super) fn tells(id: &str) -> bool {
    limit().is_some() && HALFWAY.contains(&id)
}

/// Whether two masters that are `far` from each other's drawing halfway ([`far`]) are drawn wrong there.
pub(super) fn too_far(far: f64) -> bool {
    limit().is_some_and(|limit| far > limit)
}

#[cfg(not(test))]
fn limit() -> Option<f64> {
    Some(FURTHEST)
}
#[cfg(test)]
fn limit() -> Option<f64> {
    LIMIT.get()
}

/// A step, as it was made on the layer in hand.
#[derive(Default)]
pub(super) struct Step {
    pub id: String,
    pub params: Map<String, Value>,
}

/// Two layers of a glyph that match after a step: the one in hand and another.
pub(super) struct Pair {
    pub glyph: String,
    pub own: String,
    pub other: String,
}

/// The pairs that go in one run of the step, each with its place in the list that was asked for.
type Run<'p> = Vec<(usize, &'p Pair)>;

/// For each of `pairs`, how far the shape halfway between the two layers is from what `step` makes of the drawing halfway between those
/// in `before`: the area where only one of them has ink, by the length of the outline. What is [`too_far`] is compared with the
/// result in the other master too, and [`lost_halfway`] before the step is taken off it. `None` where the step can't be made halfway or
/// changes nothing there, and where the shapes can't be compared.
pub(super) fn far(s: &mut Session, before: &Arc<Font>, step: &Step, pairs: &[Pair]) -> Result<Vec<Option<f64>>> {
    let now = Arc::clone(&s.doc()?.font);
    let upkeep = std::mem::take(&mut s.upkeep);
    let out = far_of(s, before, &now, step, pairs);
    s.upkeep = upkeep;
    put_font(s, &now)?;
    out
}

fn far_of(s: &mut Session, before: &Arc<Font>, now: &Font, step: &Step, pairs: &[Pair]) -> Result<Vec<Option<f64>>> {
    // Those with the same layer in hand go in one run, each glyph once in it.
    let mut runs: BTreeMap<(usize, &str), Run> = BTreeMap::new();
    let mut seen: HashMap<(&str, &str), usize> = HashMap::new();
    for (nth, pair) in pairs.iter().enumerate() {
        let round = seen.entry((pair.glyph.as_str(), pair.own.as_str())).or_default();
        runs.entry((*round, pair.own.as_str())).or_default().push((nth, pair));
        *round = round.saturating_add(1);
    }
    let mut out = vec![None; pairs.len()];
    for ((_, own), run) in runs {
        let list: Vec<&Pair> = run.iter().map(|(_, pair)| *pair).collect();
        for ((nth, pair), made) in run.iter().zip(made_halfway(s, before, step, own, &list)?) {
            let Some(blend) = both(now, pair).map(|(own, other)| halfway(own, other)) else { continue };
            let Some((made, length)) = made.as_ref().and_then(|made| Some((made, length(made)?))) else { continue };
            let Some(mut far) = between(made, &blend) else { continue };
            if too_far(far / length)
                && let Some(there) = made_there(s, before, step, pair)?
                && let Some((other, apart)) = between(&there, &blend).zip(between(made, &there))
            {
                far = far.min(((far + other - apart) / 2.0).max(0.0));
            }
            if let Some(slot) = out.get_mut(*nth) {
                let far = far / length;
                let lost = if too_far(far) { both(before, pair).and_then(|(own, other)| lost_halfway(own, other)).unwrap_or(0.0) } else { 0.0 };
                *slot = Some((far - lost).max(0.0));
            }
        }
    }
    Ok(out)
}

fn both<'f>(font: &'f Font, pair: &Pair) -> Option<(&'f Layer, &'f Layer)> {
    let glyph = font.glyph(&pair.glyph)?;
    layer_of(glyph, &pair.own).zip(layer_of(glyph, &pair.other))
}

/// What `step` makes of the drawings halfway between the layers of `pairs`, which have the layer `own` in hand: made there.
pub(super) fn made_halfway(s: &mut Session, before: &Arc<Font>, step: &Step, own: &str, pairs: &[&Pair]) -> Result<Vec<Option<Layer>>> {
    let drawn = |pair: &Pair| both(before, pair).map(|(own, other)| (pair.glyph.clone(), halfway(own, other)));
    let drawings: Option<Vec<(String, Layer)>> = pairs.iter().map(|pair| drawn(pair)).collect();
    if let Some(drawings) = drawings.filter(|list| list.len() == 1 || step.params.contains_key("glyphs"))
        && let Some(made) = made(s, before, step, own, drawings)?
    {
        return Ok(made);
    }
    if pairs.len() <= 1 {
        return Ok(vec![None; pairs.len()]);
    }
    // One that can't take the step fails it for all.
    let mut out = Vec::with_capacity(pairs.len());
    for pair in pairs {
        out.extend(made_halfway(s, before, step, own, &[*pair])?);
    }
    Ok(out)
}

/// What `step` makes of the drawing halfway in the other master of `pair`, with the hints that one has.
fn made_there(s: &mut Session, before: &Arc<Font>, step: &Step, pair: &Pair) -> Result<Option<Layer>> {
    let Some((own, other)) = both(before, pair) else { return Ok(None) };
    let drawing = halfway(other, own);
    let Ok(Some(params)) = on_layer(before, &pair.glyph, (&pair.own, &pair.other), &step.id, step.params.clone(), &Value::Null) else {
        return Ok(None);
    };
    let step = Step { id: step.id.clone(), params };
    Ok(made(s, before, &step, &pair.other, vec![(pair.glyph.clone(), drawing)])?.and_then(|made| made.into_iter().next().flatten()))
}

/// What `step` makes of each of `drawings`, by the names of their glyphs, in place of the layer `id` of `before`. `None` when it fails,
/// and for a drawing it leaves as it is: it had nothing to do there, or passed it over.
fn made(s: &mut Session, before: &Arc<Font>, step: &Step, id: &str, drawings: Vec<(String, Layer)>) -> Result<Option<Vec<Option<Layer>>>> {
    let names: Vec<String> = drawings.iter().map(|(name, _)| name.clone()).collect();
    let mut font = Font::clone(before);
    for (name, drawing) in drawings {
        let Ok(mut glyph) = font.glyph_mut(&name) else { return Ok(None) };
        let Some(layer) = glyph.layers.iter_mut().find(|layer| layer.id == id) else { return Ok(None) };
        *layer = drawing;
    }
    let drawn = Arc::new(font);
    put_font(s, &drawn)?;
    let mut params = step.params.clone();
    params.remove("matchLayers");
    if params.contains_key("glyphs") {
        params.insert("glyphs".into(), json!(names));
    } else if let Some(name) = names.first() {
        params.insert("glyph".into(), json!(name));
    }
    if params.contains_key("layers") {
        params.insert("layers".into(), json!([id]));
    } else {
        params.insert("layer".into(), json!(id));
    }
    match s.execute(&step.id, &Value::Object(params)) {
        // One that was left as it is doesn't show what the step makes of it.
        Ok(reply) if holds(&reply) => return Ok(None),
        Ok(_) => {}
        Err(EngineError::Cancelled) => return Err(EngineError::Cancelled),
        Err(_) => return Ok(None),
    }
    let font = s.font()?;
    let made = |name: &String| {
        let layer = layer_of(font.glyph(name)?, id)?;
        let was = layer_of(drawn.glyph(name)?, id)?;
        (layer.shapes != was.shapes).then(|| layer.clone())
    };
    Ok(Some(names.iter().map(made).collect()))
}

/// `own` with each node of its paths halfway to the one at its place in `other`. A path that is built differently there stays as it is.
pub(super) fn halfway(own: &Layer, other: &Layer) -> Layer {
    let mut out = own.clone();
    for (shape, there) in out.shapes.iter_mut().zip(&other.shapes) {
        if let (Shape::Path(path), Shape::Path(there)) = (shape, there)
            && path.same_structure(there)
        {
            for (node, there) in path.from_start_mut().zip(there.from_start()) {
                let at = node.point().midpoint(there.point());
                (node.x, node.y) = (at.x, at.y);
            }
        }
    }
    out
}

/// How much ink the drawing halfway between two layers has less than the one of them with less, by the length of its outline: none when
/// their nodes pair up, as between a light and a bold stem.
pub(super) fn lost_halfway(own: &Layer, other: &Layer) -> Option<f64> {
    let blend = halfway(own, other);
    let mut blank = blend.clone();
    blank.shapes.clear();
    let ink = |layer: &Layer| between(layer, &blank);
    Some((ink(own)?.min(ink(other)?) - ink(&blend)?).max(0.0) / length(&blend)?)
}

/// The outlines of the closed paths of `layer`, or of the open ones; `None` when one can't be drawn.
pub(super) fn outlines(layer: &Layer, closed: bool) -> Option<Vec<BezPath>> {
    let paths = layer.shapes.iter().filter_map(|shape| if let Shape::Path(path) = shape { Some(path) } else { None });
    paths.filter(|path| path.closed == closed).map(|path: &Path| path.to_bez().ok()).collect()
}

/// The length of all outlines of `layer`, at least one unit.
fn length(layer: &Layer) -> Option<f64> {
    let all = outlines(layer, true)?.into_iter().chain(outlines(layer, false)?);
    Some(all.map(|path| path.perimeter(ACCURACY)).sum::<f64>().max(1.0)).filter(|length| length.is_finite())
}

/// The area where only one of two drawings has ink, an open path drawn as a thin line, in square units.
pub(super) fn between(a: &Layer, b: &Layer) -> Option<f64> {
    let thin = |layer: &Layer| Some(outlines(layer, false)?.iter().flat_map(thin_line).collect::<Vec<_>>());
    Some(only_one(&outlines(a, true)?, &outlines(b, true)?)? + only_one(&thin(a)?, &thin(b)?)?)
}

fn only_one(a: &[BezPath], b: &[BezPath]) -> Option<f64> {
    let boxes = a.iter().chain(b).filter(|path| !path.elements().is_empty()).map(|path| path.bounding_box());
    let Some(all) = boxes.reduce(|a: Rect, b| a.union(b)) else { return Some(0.0) };
    let scale = (PIXELS / all.width().max(all.height()).max(1.0)).min(1.0);
    let small = |paths: &[BezPath]| paths.iter().map(|path| Affine::scale(scale) * path).collect::<Vec<_>>();
    let diff = coverage_difference(&small(a), &small(b)).ok()?;
    Some(diff.total / (scale * scale))
}

/// The lines of an open path, each as a bar that runs counter-clockwise, so that those that cross add up.
fn thin_line(path: &BezPath) -> Vec<BezPath> {
    let mut out = Vec::new();
    let mut last = Point::ZERO;
    flatten(path.elements().iter().copied(), ACCURACY, |el| match el {
        PathEl::MoveTo(to) => last = to,
        PathEl::LineTo(to) => {
            let along = to - last;
            let long = along.hypot();
            if long > 0.0 {
                let side = along.turn_90() * (HALF_LINE / long);
                let mut bar = BezPath::new();
                bar.move_to(last - side);
                bar.line_to(to - side);
                bar.line_to(to + side);
                bar.line_to(last + side);
                bar.close_path();
                out.push(bar);
            }
            last = to;
        }
        _ => {}
    });
    out
}
