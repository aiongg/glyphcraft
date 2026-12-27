//! Kinks between the drawings: a point that is smooth in every drawing of a glyph and turns into a corner at the weights
//! in between.
//!
//! | Command | What it does |
//! |---|---|
//! | `interpolation.kinks` | the points that kink, each at the place where it is worst, and whether it can be put right |
//! | `interpolation.repairKinks` | puts them right in every drawing, where the drawings change by no more than a small amount |
//!
//! A smooth point divides the line between its two neighbours in some ratio. Where the ratio differs from one drawing to
//! the next and the line turns too, the three do not stay on one line between the drawings. With one ratio in every
//! drawing they do, at every place. The repair looks for that ratio: it slides the point along the line, or changes the
//! length of its handles, whichever changes the outlines less.
//!
//! Only neighbouring drawings along one axis are compared. Alternate layers, and glyphs whose points move along curves
//! (higher-order interpolation), are left out. For the tests between the masters that find other faults see
//! `check.variations.*`.

use std::sync::Arc;

use glyphcraft_geom::segment::{Segment, segment_ending_at};
use glyphcraft_geom::{NodePoint, NodeType, Point, Vec2, round_point};
use glyphcraft_interp::{Designspace, GlyphSources};
use glyphcraft_model::{Font, Glyph, Layer, Node, Shape};
use serde_json::{Map, Value, json};

use super::common::{grid, in_range};
use super::keep_marks::follow;
use super::*;
use crate::params::Params;

/// Most drawings of a glyph that are compared, and most nodes in one of them.
const MAX_DRAWINGS: usize = 64;
const MAX_NODES: usize = 5_000;
/// Most kinks told of one glyph.
const MAX_KINKS: usize = 200;
/// How far two places lie apart at least.
const APART: f64 = 1e-6;
/// A point turning by no more than this is smooth, in degrees.
const SMOOTH: f64 = 4.0;
/// A kink turns by at least this much more than the point does in the drawings, in degrees.
const TURN: f64 = 6.0;
/// What a repair may leave of a turn, in the same way: well under what counts as a kink.
const REST: f64 = 3.0;
/// The point of a kink stands out by at least this part of the em.
const STANDS_OUT: f64 = 0.001;
/// Places between two drawings that are looked at.
const PLACES: usize = 32;
/// A repair may turn a point by this much where it was straighter, in degrees: the grid does not allow less.
const SLACK: f64 = 1.0;
/// Ratios that are tried, from the smallest a drawing has to the largest.
const RATIOS: usize = 5;
/// No handle gets shorter than this part of the line.
const SHORTEST: f64 = 0.02;
/// Points on either side of a changed one whose smoothness is looked at.
const BESIDE: usize = 2;
/// Places of a segment that are measured.
const SAMPLES: usize = 12;
/// How far a repair may move an outline when nobody says: this part of the em.
const LIMIT: f64 = 0.002;
/// Most a caller may allow, as a part of the em.
const MOST: f64 = 0.05;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "interpolation.kinks",
            "Kinks between Masters",
            [],
            None,
            "{glyphs?: [name] (default all), repair?: bool (default false: say of each kink whether `interpolation.repairKinks` can put it right, which takes longer), limit?: units (how far a repair may move an outline; default 0.2% of the em, at most 5%)} the nodes that are smooth in every master and intermediate layer of a glyph and turn into a corner between two neighboring ones, each at the place where it is worst: `x` and `y` there, how far it turns in degrees, how far it stands out in units, the place in internal coordinates and the two layers. Glyphs without a kink are left out, and so are those whose layers do not match, or whose nodes move along curves → {limit, glyphs: [{glyph, kinks: [{shape, node, x, y, angle, deviation, location: {tag: number}, layers: [id, id], repair?: {moved: units} | null}]}]}",
            has_doc,
            kinks
        ),
        cmd!(
            "interpolation.repairKinks",
            "Smooth between Masters",
            [],
            None,
            "{glyph: name, point?: [shape, node] (default every kink of the glyph), limit?: units (default 0.2% of the em, at most 5%)} changes a kinking node, or the length of its handles, in every master and intermediate layer so that it stays smooth at every place between them. No outline moves by more than `limit` for one node; a kink that needs more, or has a locked node, is left as it is. One undo step. Refused when `point` names a node that does not kink or cannot be put right → {glyph, repaired: [{shape, node, moved: units}], left: [{shape, node}]}",
            has_doc,
            repair_kinks
        ),
    ]
}

/// One path of a glyph over all its drawings.
struct Contour {
    shape: usize,
    closed: bool,
    kinds: Vec<NodeType>,
    /// Locked in some drawing.
    locked: Vec<bool>,
    /// The points of each drawing.
    points: Vec<Vec<Point>>,
}

/// A glyph's drawings, all of one structure.
struct Drawings {
    layers: Vec<String>,
    at: Vec<Vec<f64>>,
    tags: Vec<String>,
    /// Neighbours along one axis.
    pairs: Vec<(usize, usize)>,
    contours: Vec<Contour>,
}

struct Kink {
    contour: usize,
    node: usize,
    pair: (usize, usize),
    /// How far from the first drawing of the pair to the second, 0 to 1.
    part: f64,
    point: Point,
    angle: f64,
    deviation: f64,
}

/// What a repair makes of a contour.
struct Repair {
    points: Vec<Vec<Point>>,
    moved: f64,
}

/// How far the way turns from `u` to `v`, in degrees; `None` when one has no length.
fn turn(u: Vec2, v: Vec2) -> Option<f64> {
    let angle = u.cross(v).abs().atan2(u.dot(v)).to_degrees();
    (u.hypot() > APART && v.hypot() > APART && angle.is_finite()).then_some(angle)
}

impl Contour {
    /// The node `by` places on; `None` past the end of an open path.
    fn beside(&self, node: usize, by: isize) -> Option<usize> {
        let count = self.kinds.len();
        let to = isize::try_from(node).ok()?.checked_add(by)?;
        if self.closed {
            usize::try_from(to.checked_rem_euclid(isize::try_from(count).ok()?)?).ok()
        } else {
            usize::try_from(to).ok().filter(|i| *i < count)
        }
    }

    fn is_handle(&self, node: usize) -> bool {
        self.kinds.get(node) == Some(&NodeType::OffCurve)
    }

    /// The neighbours of an on-curve node that has a handle on one side at least.
    fn sides(&self, node: usize) -> Option<(usize, usize)> {
        let (before, after) = (self.beside(node, -1)?, self.beside(node, 1)?);
        let known = self.kinds.len() > 2 && !self.is_handle(node);
        (known && (self.is_handle(before) || self.is_handle(after))).then_some((before, after))
    }

    /// The way into the node and out of it.
    fn ways(&self, points: &[Point], node: usize) -> Option<(Vec2, Vec2)> {
        let (before, after) = self.sides(node)?;
        let (a, here, b) = (*points.get(before)?, *points.get(node)?, *points.get(after)?);
        Some((here - a, b - here))
    }

    fn turn(&self, points: &[Point], node: usize) -> Option<f64> {
        let (u, v) = self.ways(points, node)?;
        turn(u, v)
    }

    /// Where the node kinks most, by at least `least` degrees more than in the drawings, if it is smooth in every one.
    fn kink(&self, points: &[Vec<Point>], pairs: &[(usize, usize)], em: f64, node: usize, least: f64) -> Option<((usize, usize), f64, f64, f64)> {
        let ways: Vec<(Vec2, Vec2)> = points.iter().map(|p| self.ways(p, node)).collect::<Option<_>>()?;
        let turns: Vec<f64> = ways.iter().map(|(u, v)| turn(*u, *v).filter(|a| *a <= SMOOTH)).collect::<Option<_>>()?;
        let mut worst: Option<((usize, usize), f64, f64, f64)> = None;
        for pair in pairs {
            let (Some(a), Some(b)) = (ways.get(pair.0), ways.get(pair.1)) else { continue };
            let own = turns.get(pair.0).copied().unwrap_or_default().max(turns.get(pair.1).copied().unwrap_or_default());
            for i in 1..PLACES {
                let part = i as f64 / PLACES as f64;
                let (u, v) = (a.0.lerp(b.0, part), a.1.lerp(b.1, part));
                let Some(angle) = turn(u, v) else { continue };
                let deviation = u.cross(v).abs() / (u + v).hypot().max(APART);
                if angle >= own + least && deviation >= em * STANDS_OUT && worst.is_none_or(|w| angle > w.2) {
                    worst = Some((*pair, part, angle, deviation));
                }
            }
        }
        worst
    }

    fn segments(&self, points: &[Point], node: usize) -> Option<[Segment; 2]> {
        let list: Vec<NodePoint> = points.iter().zip(&self.kinds).map(|(p, kind)| NodePoint::new(*p, *kind)).collect();
        let next = (1..=self.kinds.len()).find_map(|by| self.beside(node, isize::try_from(by).ok()?).filter(|i| !self.is_handle(*i)))?;
        Some([segment_ending_at(&list, self.closed, node)?, segment_ending_at(&list, self.closed, next)?])
    }

    /// How far the outline beside the node lies from where it was.
    fn moved(&self, before: &[Point], after: &[Point], node: usize) -> Option<f64> {
        let (old, new) = (self.segments(before, node)?, self.segments(after, node)?);
        let far = |from: &[Segment; 2], to: &[Segment; 2]| -> Option<f64> {
            let mut most: f64 = 0.0;
            for piece in from.iter().flat_map(|s| &s.pieces) {
                for i in 0..=SAMPLES {
                    let p = piece.eval(i as f64 / SAMPLES as f64);
                    let near = to.iter().filter_map(|s| s.nearest(p)).map(|n| n.distance).min_by(f64::total_cmp)?;
                    most = most.max(near);
                }
            }
            Some(most)
        };
        Some(far(&old, &new)?.max(far(&new, &old)?))
    }

    /// The points of a drawing with the node dividing its line at `ratio`: the node moved, or its handles changed.
    fn divided(&self, points: &[Point], node: usize, ratio: f64, slide: bool, grid: f64) -> Option<Vec<Point>> {
        let (before, after) = self.sides(node)?;
        let (a, here, b) = (*points.get(before)?, *points.get(node)?, *points.get(after)?);
        let (u, v) = (here - a, b - here);
        let now = u.hypot() / (u.hypot() + v.hypot());
        let mut out = points.to_vec();
        if (now - ratio).abs() < 1e-9 {
            return Some(out);
        }
        let mut put = |i: usize, p: Point| {
            let p = round_point(p, grid);
            let slot = out.get_mut(i).filter(|_| in_range(p.x) && in_range(p.y))?;
            *slot = p;
            Some(())
        };
        if slide {
            put(node, a.lerp(b, ratio))?;
            return Some(out);
        }
        let unit = |w: Vec2| (w.hypot() > APART).then(|| w / w.hypot());
        match (self.is_handle(before), self.is_handle(after)) {
            (true, true) => {
                let (along, length) = (unit(b - a)?, u.hypot() + v.hypot());
                put(before, here - along * (length * ratio))?;
                put(after, here + along * (length * (1.0 - ratio)))?;
            }
            // The straight side stays as it is.
            (true, false) => put(before, here - unit(v)? * (v.hypot() * ratio / (1.0 - ratio)))?,
            (false, true) => put(after, here + unit(u)? * (u.hypot() * (1.0 - ratio) / ratio))?,
            (false, false) => return None,
        }
        Some(out)
    }

    /// Whether the nodes around `node` are as smooth after a change as before it, and none kinks that did not.
    fn holds(&self, after: &[Vec<Point>], pairs: &[(usize, usize)], em: f64, node: usize) -> bool {
        if self.kink(after, pairs, em, node, REST).is_some() {
            return false;
        }
        let reach = isize::try_from(BESIDE).unwrap_or(1);
        let around: Vec<usize> = (-reach..=reach).filter_map(|by| self.beside(node, by)).collect();
        around.into_iter().all(|i| {
            let straight = self.points.iter().zip(after).all(|(old, new)| match (self.turn(old, i), self.turn(new, i)) {
                (Some(was), Some(is)) if was <= SMOOTH => is <= (was.max(SLACK) + SLACK).min(SMOOTH),
                (Some(_), None) => false,
                _ => true,
            });
            straight && (self.kink(&self.points, pairs, em, i, REST).is_some() || self.kink(after, pairs, em, i, REST).is_none())
        })
    }

    /// The change that keeps the node smooth between all drawings and is seen least; `None` when it is seen more than
    /// `limit`, or there is none.
    fn repair(&self, pairs: &[(usize, usize)], em: f64, node: usize, grid: f64, limit: f64) -> Option<Repair> {
        let (before, after) = self.sides(node)?;
        let locked = |i: usize| self.locked.get(i).copied().unwrap_or(true);
        let ratios: Vec<f64> = self
            .points
            .iter()
            .map(|p| {
                let (u, v) = self.ways(p, node)?;
                Some(u.hypot() / (u.hypot() + v.hypot())).filter(|r| r.is_finite())
            })
            .collect::<Option<_>>()?;
        let low = ratios.iter().copied().fold(f64::INFINITY, f64::min).max(SHORTEST);
        let high = ratios.iter().copied().fold(0.0, f64::max).min(1.0 - SHORTEST);
        let mut best: Option<Repair> = None;
        for slide in [true, false] {
            let shut = if slide { locked(node) } else { [before, after].into_iter().any(|i| self.is_handle(i) && locked(i)) };
            if shut || low > high {
                continue;
            }
            for i in 0..RATIOS {
                let ratio = low + (high - low) * i as f64 / (RATIOS - 1) as f64;
                let made: Option<Vec<Vec<Point>>> = self.points.iter().map(|p| self.divided(p, node, ratio, slide, grid)).collect();
                let Some(made) = made else { continue };
                let moved = self.points.iter().zip(&made).filter(|(old, new)| old != new).map(|(old, new)| self.moved(old, new, node));
                let Some(moved) = moved.collect::<Option<Vec<f64>>>().map(|all| all.into_iter().fold(0.0, f64::max)) else { continue };
                if moved <= limit && best.as_ref().is_none_or(|b| moved < b.moved) && self.holds(&made, pairs, em, node) {
                    best = Some(Repair { points: made, moved });
                }
            }
        }
        best
    }
}

/// The contour `shape` of `layers`, its nodes numbered as the first layer lists them; `None` when they differ in more
/// than where the points lie.
fn contour(layers: &[&Layer], shape: usize) -> Option<Contour> {
    let mut out: Option<Contour> = None;
    let Some(Shape::Path(lead)) = layers.first()?.shapes.get(shape) else { return None };
    for layer in layers {
        let Some(Shape::Path(path)) = layer.shapes.get(shape) else { return None };
        // What lies between the layers is made from their outlines.
        let mut path = path.resolved().into_owned();
        path.list_like(lead);
        // Points that move along curves are beyond this.
        if path.nodes.iter().any(|n| !n.info.hoi.0.is_empty()) {
            return None;
        }
        let nodes = path.node_points();
        let kinds: Vec<NodeType> = nodes.iter().map(|n| n.kind).collect();
        let first = out.get_or_insert_with(|| Contour {
            shape,
            closed: path.closed,
            locked: vec![false; kinds.len()],
            kinds: kinds.clone(),
            points: Vec::new(),
        });
        if first.closed != path.closed || first.kinds != kinds {
            return None;
        }
        first.locked.iter_mut().zip(&path.nodes).for_each(|(locked, n)| *locked |= n.locked);
        first.points.push(nodes.into_iter().map(|n| n.point).collect());
    }
    out
}

/// What the glyph is drawn from; `None` when its drawings do not match, or there is nothing between them.
fn drawings(font: &Font, space: &Designspace, glyph: &Glyph) -> Option<Drawings> {
    let sources = GlyphSources::of(font, space, &glyph.name).ok()?.main;
    if !(2..=MAX_DRAWINGS).contains(&sources.len()) {
        return None;
    }
    let layers: Vec<&Layer> = sources.iter().map(|s| glyph.layers.iter().find(|l| l.id == s.layer_id)).collect::<Option<_>>()?;
    let count = layers.first()?.shapes.len();
    let nodes = |l: &&Layer| l.shapes.iter().map(|s| if let Shape::Path(p) = s { p.nodes.len() } else { 0 }).sum::<usize>();
    if layers.iter().any(|l| l.shapes.len() != count || nodes(l) > MAX_NODES) {
        return None;
    }
    let mut contours = Vec::new();
    for shape in 0..count {
        let paths = layers.iter().filter(|l| matches!(l.shapes.get(shape), Some(Shape::Path(_)))).count();
        if paths == layers.len() {
            contours.push(contour(&layers, shape)?);
        } else if paths > 0 {
            return None;
        }
    }
    let at: Vec<Vec<f64>> = sources.iter().map(|s| s.location.0.clone()).collect();
    let mut pairs = Vec::new();
    for (axis, info) in space.axes().iter().enumerate() {
        // Between the values of a discrete axis there is nothing.
        if font.axes.get(info.font_axis).is_none_or(|a| !a.values.is_empty()) {
            continue;
        }
        for (i, from) in at.iter().enumerate() {
            let value = |place: &[f64]| place.get(axis).copied().unwrap_or_default();
            let beside = |to: &[f64]| from.iter().zip(to).enumerate().all(|(k, (a, b))| k == axis || (a - b).abs() < APART);
            let above = at.iter().enumerate().filter(|(_, to)| beside(to) && value(to) > value(from) + APART);
            if let Some((j, _)) = above.min_by(|a, b| value(a.1).total_cmp(&value(b.1))) {
                pairs.push((i, j));
            }
        }
    }
    let tags = space.axes().iter().map(|a| font.axes.get(a.font_axis).map_or(&a.tag, |own| &own.tag).clone()).collect();
    Some(Drawings { layers: sources.into_iter().map(|s| s.layer_id).collect(), at, tags, pairs, contours })
}

impl Drawings {
    fn kinks(&self, em: f64) -> Vec<Kink> {
        let mut out = Vec::new();
        for (index, contour) in self.contours.iter().enumerate() {
            for node in 0..contour.kinds.len() {
                let Some((pair, part, angle, deviation)) = contour.kink(&contour.points, &self.pairs, em, node, TURN) else { continue };
                let at = |drawing: usize| contour.points.get(drawing).and_then(|p| p.get(node)).copied();
                let Some((a, b)) = at(pair.0).zip(at(pair.1)) else { continue };
                out.push(Kink { contour: index, node, pair, part, point: a.lerp(b, part), angle, deviation });
                if out.len() >= MAX_KINKS {
                    return out;
                }
            }
        }
        out
    }

    fn json(&self, kink: &Kink) -> Map<String, Value> {
        let (a, b) = kink.pair;
        let place = self.at.get(a).zip(self.at.get(b)).map(|(a, b)| a.iter().zip(b).map(|(a, b)| a + (b - a) * kink.part).collect::<Vec<f64>>());
        let location: Map<String, Value> = self.tags.iter().zip(place.unwrap_or_default()).map(|(tag, v)| (tag.clone(), json!(v))).collect();
        let mut out = Map::new();
        out.insert("shape".into(), json!(self.contours.get(kink.contour).map(|c| c.shape)));
        out.insert("node".into(), json!(kink.node));
        out.insert("x".into(), json!(hundredths(kink.point.x)));
        out.insert("y".into(), json!(hundredths(kink.point.y)));
        out.insert("angle".into(), json!(hundredths(kink.angle)));
        out.insert("deviation".into(), json!(hundredths(kink.deviation)));
        out.insert("location".into(), Value::Object(location));
        out.insert("layers".into(), json!([self.layers.get(a), self.layers.get(b)]));
        out
    }
}

fn hundredths(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn em_of(font: &Font) -> f64 {
    f64::from(font.units_per_em.max(1))
}

fn limit(p: &Params, em: f64) -> Result<f64> {
    match p.opt_f64("limit")? {
        None => Ok(em * LIMIT),
        Some(v) if v >= 0.0 && v <= em * MOST => Ok(v),
        Some(v) => Err(p.bad(format!("`limit` is from 0 to {} units, got {v}", em * MOST))),
    }
}

fn space(p: &Params, font: &Font) -> Result<Designspace> {
    Designspace::new(font).map_err(|e| p.bad(format!("the font's axes and masters cannot interpolate: {e}")))
}

fn kinks(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("interpolation.kinks", v)?;
    let font = Arc::clone(&s.doc()?.font);
    let asked = p.opt_glyphs("glyphs", &font)?;
    let (em, repair) = (em_of(&font), p.bool_or("repair", false)?);
    let limit = limit(&p, em)?;
    let mut glyphs = Vec::new();
    // Without two masters on an axis nothing lies between them.
    if font.masters.len() > 1 && !font.axes.is_empty() {
        let space = space(&p, &font)?;
        let list: Vec<&Arc<Glyph>> = match &asked {
            Some(names) => names.iter().filter_map(|n| font.glyph(n)).collect(),
            None => font.glyphs.as_arcs().iter().collect(),
        };
        for glyph in list {
            crate::work::check()?;
            let Some(drawings) = drawings(&font, &space, glyph) else { continue };
            let mut found = Vec::new();
            for kink in drawings.kinks(em) {
                let mut told = drawings.json(&kink);
                if repair {
                    crate::work::check()?;
                    let made = drawings.contours.get(kink.contour).and_then(|c| c.repair(&drawings.pairs, em, kink.node, grid(&font), limit));
                    told.insert("repair".into(), made.map_or(Value::Null, |r| json!({ "moved": hundredths(r.moved) })));
                }
                found.push(Value::Object(told));
            }
            if !found.is_empty() {
                glyphs.push(json!({ "glyph": glyph.name, "kinks": found }));
            }
        }
    }
    Ok(json!({ "limit": limit, "glyphs": glyphs }))
}

/// `[shape, node]`.
fn point(p: &Params) -> Result<Option<(usize, usize)>> {
    let Some(list) = p.opt_array("point")? else { return Ok(None) };
    let index = |v: &Value| v.as_u64().and_then(|n| usize::try_from(n).ok());
    match list.as_slice() {
        [shape, node] => index(shape).zip(index(node)).map(Some).ok_or_else(|| p.bad("`point` is [shape, node], two indices")),
        _ => Err(p.bad("`point` is [shape, node], two indices")),
    }
}

fn repair_kinks(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("interpolation.repairKinks", v)?;
    let font = Arc::clone(&s.doc()?.font);
    let name = p.str("glyph")?;
    let glyph = font.glyph(name).ok_or_else(|| p.bad(format!("there is no glyph called `{name}`")))?;
    let (em, only) = (em_of(&font), point(&p)?);
    let limit = limit(&p, em)?;
    crate::check_unlocked(glyph)?;
    let none = || p.bad(format!("the layers of glyph `{name}` do not match, or nothing lies between them"));
    let mut drawings = drawings(&font, &space(&p, &font)?, glyph).ok_or_else(none)?;
    let is_asked =
        |d: &Drawings, k: &Kink| only.is_none_or(|(shape, node)| node == k.node && d.contours.get(k.contour).is_some_and(|c| c.shape == shape));
    let found: Vec<(usize, usize)> = drawings.kinks(em).iter().filter(|k| is_asked(&drawings, k)).map(|k| (k.contour, k.node)).collect();
    if let Some((shape, node)) = only.filter(|_| found.is_empty()) {
        return Err(p.bad(format!("node {node} of shape {shape} of glyph `{name}` does not kink between its layers")));
    }
    let (mut repaired, mut left) = (Vec::new(), Vec::new());
    let mut changed: Vec<usize> = Vec::new();
    for (index, node) in found {
        crate::work::check()?;
        let Some(contour) = drawings.contours.get_mut(index) else { continue };
        // The repair of a node beside it may have put this one right.
        if contour.kink(&contour.points, &drawings.pairs, em, node, TURN).is_none() {
            repaired.push(json!({ "shape": contour.shape, "node": node, "moved": 0.0 }));
            continue;
        }
        let Some(made) = contour.repair(&drawings.pairs, em, node, grid(&font), limit) else {
            left.push(json!({ "shape": contour.shape, "node": node }));
            continue;
        };
        repaired.push(json!({ "shape": contour.shape, "node": node, "moved": hundredths(made.moved) }));
        contour.points = made.points;
        changed.push(index);
    }
    if let Some((shape, node)) = only.filter(|_| repaired.is_empty()) {
        return Err(p.bad(format!(
            "this node cannot be smooth in every master: an outline would move by more than {limit} units (node {node} of shape {shape} of `{name}`)"
        )));
    }
    if !changed.is_empty() {
        let lead = drawings.layers.first().and_then(|id| glyph.layers.iter().find(|l| l.id == *id)).ok_or_else(none)?;
        let step = grid(&font);
        s.edit("Smooth between Masters", |font| {
            let mut glyph = font.glyph_mut(name)?;
            for (drawing, id) in drawings.layers.iter().enumerate() {
                let Some(layer) = glyph.layers.iter_mut().find(|l| l.id == *id) else { continue };
                for contour in changed.iter().filter_map(|i| drawings.contours.get(*i)) {
                    let (Some(Shape::Path(path)), Some(points)) = (layer.shapes.get_mut(contour.shape), contour.points.get(drawing)) else {
                        continue;
                    };
                    let Some(Shape::Path(listed)) = lead.shapes.get(contour.shape) else { continue };
                    let places: Vec<Point> = listed.indices_from_start().filter_map(|i| points.get(i).copied()).collect();
                    let were: Vec<Point> = path.resolved().from_start().map(Node::point).collect();
                    for ((node, from), to) in path.from_start_mut().zip(were).zip(places) {
                        follow(node, from, to, step);
                    }
                }
            }
            Ok(())
        })?;
    }
    Ok(json!({ "glyph": name, "repaired": repaired, "left": left }))
}
