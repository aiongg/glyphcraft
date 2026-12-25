//! Weights by the thickness of a letter: how thick it is at a place of an axis, where it reaches a wanted thickness,
//! and where the styles between the drawings have to lie so that it grows in even steps.
//!
//! | Command | What it does |
//! |---|---|
//! | `interpolation.stems` | the letter's thickness at places of an axis, and the places where it has given ones |
//! | `interpolation.evenStems` | proposes places for the calculated styles between each two drawings, by equal units or an equal ratio |
//! | `font.instance.setPlaces` | moves styles along an axis with the points of its map, so that they keep their numbers |
//!
//! The thickness is [`crate::stem_width`]'s, of the letter asked for. Which strokes count, upright or lying, is
//! decided at the lightest drawing and stays the same along the axis.

use std::collections::HashMap;
use std::sync::Arc;

use glyphcraft_fontinfo::target;
use glyphcraft_interp::params::{self as iparams, AXIS_MAPPINGS};
use glyphcraft_model::{Font, Params as ModelParams, axes};
use serde_json::{Map, Value, json};

use super::common::in_range;
use super::*;
use crate::EngineError;
use crate::interp_cache::SessionInterpExt as _;
use crate::params::Params;
use crate::stem_width::{self, Strokes};

/// Most places, and most thicknesses, one question names.
pub const MAX_ASKED: usize = 64;
/// Most styles one step moves.
pub const MAX_MOVES: usize = 256;
/// How far two places lie apart at least.
const APART: f64 = 1e-6;
/// Stretches between two drawings that are looked at before a place is searched.
const STRETCHES: usize = 8;
/// Most drawings whose stretches are looked at.
const MAX_DRAWINGS: usize = 64;
/// Halvings of a stretch that find a place.
const HALVINGS: usize = 24;
/// An axis at least this long gets whole places, a shorter one places with two decimals.
const WHOLE_FROM: f64 = 20.0;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "interpolation.stems",
            "Stem Thickness along an Axis",
            [],
            None,
            "{glyph: name, axis?: tag (default `wght`, else the first axis), location?: {tag: number} (where the other axes stand; default the origin master's place), at?: [number] (at most 64), widths?: [units] (at most 64)} how thick the glyph's strokes are along an axis, in internal coordinates: at each place of `at`, and the place between the outermost masters of that line where it has each of `widths`. Upright strokes count, or lying ones for a glyph without upright strokes at the lightest master → {glyph, axis, strokes: \"upright\" | \"lying\", from, to, stems: [{at, width: units | null}], places: [{width, at: number | null (never that thick), reached?: units}]}. Refused for a glyph without strokes, and where the line has fewer than two masters",
            has_doc,
            stems
        ),
        cmd!(
            query "interpolation.evenStems",
            "Propose Even Weight Steps",
            [],
            None,
            "{glyph: name, by: \"units\" | \"ratio\", axis?: tag (default `wght`, else the first axis), location?: {tag: number} (where the other axes stand; default the origin master's place)} places for the static instances between each two neighbouring masters of the line at which the glyph's strokes grow by equal units, or by an equal ratio, from one master over the instances to the next. Instances at a master, and beyond the outermost ones, stay. Nothing is changed: `font.instance.setPlaces` takes `moves` → {glyph, axis, strokes, by, steps: [{instances: [index], names: [string], from, to: number | null (no such place), was: units | null, wanted: units, reached?: units}], moves: [{from, to}]}",
            has_doc,
            even_stems
        ),
        cmd!(
            "font.instance.setPlaces",
            "Move Styles along Axis",
            [],
            None,
            "{axis: tag, moves: [{from: number, to: number}] (at most 256, internal coordinates)} moves every static instance that lies at `from` on the axis to `to`, whatever its place on the other axes, in one undo step. A point of the axis's Axis Mappings at `from` moves along, the font's and those of the variable font settings, so the instance keeps its external number. Masters stay: a place where one lies is refused, and so is a move that takes an instance past another place of the axis → {axis, instances: [index], mapping: bool}",
            has_doc,
            set_places
        ),
    ]
}

/// A line of the designspace along one axis, with a glyph that is measured on it.
struct Meter {
    glyph: String,
    axis: usize,
    tag: String,
    /// The place on every axis; the line's own axis is written over.
    home: Vec<f64>,
    /// Where the masters of the line lie, lowest first.
    drawn: Vec<f64>,
    em: f64,
    strokes: Strokes,
    seen: HashMap<u64, Option<f64>>,
}

fn axis_of(p: &Params, font: &Font) -> Result<usize> {
    match p.opt_str("axis")? {
        Some(tag) => font.axes.iter().position(|a| a.tag == tag).ok_or_else(|| p.bad(format!("the font has no axis `{tag}`"))),
        None if font.axes.is_empty() => Err(p.bad("the font has no axes")),
        None => Ok(font.axes.iter().position(|a| a.tag == "wght").unwrap_or(0)),
    }
}

fn full(font: &Font, location: &[f64]) -> Vec<f64> {
    (0..font.axes.len()).map(|i| axes::design_value(location, i)).collect()
}

/// Whether `location` lies on the line along `axis` through `home`.
fn on_line(home: &[f64], location: &[f64], axis: usize) -> bool {
    home.iter().enumerate().all(|(i, v)| i == axis || (axes::design_value(location, i) - v).abs() < APART)
}

/// The values in order, each once.
fn sorted(mut values: Vec<f64>) -> Vec<f64> {
    values.retain(|v| in_range(*v));
    values.sort_by(f64::total_cmp);
    values.dedup_by(|a, b| (*a - *b).abs() < APART);
    values
}

impl Meter {
    fn new(s: &mut Session, p: &Params) -> Result<Meter> {
        let font = Arc::clone(&s.doc()?.font);
        let glyph = p.str("glyph")?.to_string();
        if font.glyph(&glyph).is_none() {
            return Err(p.bad(format!("there is no glyph called `{glyph}`")));
        }
        let axis = axis_of(p, &font)?;
        let tag = font.axes.get(axis).map(|a| a.tag.clone()).unwrap_or_default();
        let origin = axes::origin(&font).or(font.masters.first()).ok_or_else(|| p.bad("the font has no masters"))?;
        let mut home = full(&font, &origin.location);
        for (key, value) in p.opt_object("location")?.into_iter().flatten() {
            let i = font.axes.iter().position(|a| a.tag == *key).ok_or_else(|| p.bad(format!("`location`: the font has no axis `{key}`")))?;
            let v = value.as_f64().filter(|v| in_range(*v)).ok_or_else(|| p.bad(format!("`location`: the `{key}` value must be a number")))?;
            if let Some(slot) = home.get_mut(i) {
                *slot = v;
            }
        }
        let on = font.masters.iter().filter(|m| on_line(&home, &m.location, axis)).map(|m| axes::design_value(&m.location, axis));
        let drawn = sorted(on.collect());
        if drawn.len() < 2 {
            return Err(p.bad(format!("the line along `{tag}` has fewer than two masters, so the glyph is as thick everywhere")));
        }
        let em = f64::from(font.units_per_em.max(1));
        let mut meter = Meter { glyph, axis, tag, home, drawn, em, strokes: Strokes::Upright, seen: HashMap::new() };
        let first = meter.drawn.first().copied().unwrap_or_default();
        let outline = meter.outline(s, first)?.ok_or_else(|| p.bad(format!("glyph `{}` cannot be interpolated", meter.glyph)))?;
        let (strokes, _) = stem_width::usual(&outline, em).ok_or_else(|| p.bad(format!("glyph `{}` has no strokes to measure", meter.glyph)))?;
        meter.strokes = strokes;
        Ok(meter)
    }

    fn ends(&self) -> (f64, f64) {
        (self.drawn.first().copied().unwrap_or_default(), self.drawn.last().copied().unwrap_or_default())
    }

    /// The glyph's outline at `v`, components included; `None` when its layers do not blend.
    fn outline(&self, s: &mut Session, v: f64) -> Result<Option<glyphcraft_geom::BezPath>> {
        crate::work::check()?;
        let mut location = self.home.clone();
        if let Some(slot) = location.get_mut(self.axis) {
            *slot = v;
        }
        let view = match s.location_view(&location, std::slice::from_ref(&self.glyph)) {
            Ok(view) => view,
            Err(e) => {
                return match e.refusing(EngineError::Interaction) {
                    EngineError::Cancelled => Err(EngineError::Cancelled),
                    _ => Ok(None),
                };
            }
        };
        Ok(view.masters.first().zip(view.glyph(&self.glyph)).and_then(|(m, g)| view.outline_of(g, &m.id).ok()))
    }

    /// How thick the glyph is at `v`.
    fn at(&mut self, s: &mut Session, v: f64) -> Result<Option<f64>> {
        if let Some(known) = self.seen.get(&v.to_bits()) {
            return Ok(*known);
        }
        let width = self.outline(s, v)?.and_then(|outline| stem_width::width(&outline, self.em, self.strokes));
        self.seen.insert(v.to_bits(), width);
        Ok(width)
    }

    /// The first place from `from` to `to` where the glyph is `width` thick, with what it measures there.
    fn place(&mut self, s: &mut Session, width: f64, (from, to): (f64, f64)) -> Result<Option<(f64, f64)>> {
        let mut stops = vec![from];
        stops.extend(self.drawn.iter().copied().filter(|v| *v > from + APART && *v < to - APART).take(MAX_DRAWINGS));
        stops.push(to);
        let mut before: Option<(f64, f64)> = None;
        for pair in stops.windows(2) {
            let [a, b] = pair else { continue };
            for i in 0..=STRETCHES {
                let v = a + (b - a) * i as f64 / STRETCHES as f64;
                let Some(w) = self.at(s, v)? else {
                    before = None;
                    continue;
                };
                if let Some((low, was)) = before
                    && (was - width) * (w - width) <= 0.0
                {
                    return self.between(s, width, (low, was), (v, w), (from, to)).map(Some);
                }
                before = Some((v, w));
            }
        }
        Ok(None)
    }

    /// The place between two whose thicknesses lie on either side of `width`.
    fn between(&mut self, s: &mut Session, width: f64, a: (f64, f64), b: (f64, f64), (from, to): (f64, f64)) -> Result<(f64, f64)> {
        let ((mut low, mut was), (mut high, mut is)) = (a, b);
        let step = if to - from >= WHOLE_FROM { 1.0 } else { 0.01 };
        for _ in 0..HALVINGS {
            if high - low <= step / 2.0 {
                break;
            }
            let middle = f64::midpoint(low, high);
            let Some(w) = self.at(s, middle)? else { break };
            if (was - width) * (w - width) <= 0.0 {
                (high, is) = (middle, w);
            } else {
                (low, was) = (middle, w);
            }
        }
        let mut best = if (was - width).abs() <= (is - width).abs() { (low, was) } else { (high, is) };
        let nearer = best.0;
        // The round place beside it that comes nearest.
        let mut off = f64::INFINITY;
        for round in [(nearer / step).floor() * step, (nearer / step).ceil() * step] {
            let round = round.clamp(from, to);
            if let Some(w) = self.at(s, round)?
                && (w - width).abs() < off
            {
                off = (w - width).abs();
                best = (round, w);
            }
        }
        Ok(best)
    }

    fn strokes(&self) -> &'static str {
        match self.strokes {
            Strokes::Upright => "upright",
            Strokes::Lying => "lying",
        }
    }
}

fn hundredths(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn numbers(p: &Params, key: &str) -> Result<Vec<f64>> {
    let list = p.opt_array(key)?.map(Vec::as_slice).unwrap_or_default();
    if list.len() > MAX_ASKED {
        return Err(p.bad(format!("`{key}` holds {} numbers; at most {MAX_ASKED}", list.len())));
    }
    list.iter().map(|v| v.as_f64().filter(|v| in_range(*v)).ok_or_else(|| p.bad(format!("`{key}` holds something that is no number")))).collect()
}

fn stems(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("interpolation.stems", v)?;
    let (at, widths) = (numbers(&p, "at")?, numbers(&p, "widths")?);
    let mut meter = Meter::new(s, &p)?;
    let ends = meter.ends();
    let mut stems = Vec::with_capacity(at.len());
    for v in at {
        stems.push(json!({ "at": v, "width": meter.at(s, v)?.map(hundredths) }));
    }
    let mut places = Vec::with_capacity(widths.len());
    for width in widths {
        places.push(match meter.place(s, width, ends)? {
            Some((at, reached)) => json!({ "width": width, "at": at, "reached": hundredths(reached) }),
            None => json!({ "width": width, "at": null }),
        });
    }
    Ok(json!({
        "glyph": meter.glyph, "axis": meter.tag, "strokes": meter.strokes(), "from": ends.0, "to": ends.1, "stems": stems, "places": places,
    }))
}

fn even_stems(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("interpolation.evenStems", v)?;
    let by = p.str("by")?;
    if !["units", "ratio"].contains(&by) {
        return Err(p.bad(format!("`by` is \"units\" or \"ratio\", not `{by}`")));
    }
    let mut meter = Meter::new(s, &p)?;
    let font = Arc::clone(&s.doc()?.font);
    let styles: Vec<(usize, f64)> = font
        .instances
        .iter()
        .enumerate()
        .filter(|(_, i)| i.kind.is_none() && on_line(&meter.home, &i.location, meter.axis))
        .map(|(i, instance)| (i, axes::design_value(&instance.location, meter.axis)))
        .collect();
    let mut proposed: Vec<(f64, Option<(f64, f64)>, Map<String, Value>)> = Vec::new();
    let drawn = meter.drawn.clone();
    for pair in drawn.windows(2) {
        let [low, high] = pair else { continue };
        let inside = sorted(styles.iter().map(|(_, v)| *v).filter(|v| *v > low + APART && *v < high - APART).collect());
        if inside.is_empty() {
            continue;
        }
        let (Some(first), Some(last)) = (meter.at(s, *low)?, meter.at(s, *high)?) else { continue };
        if first <= 0.0 || last <= 0.0 {
            continue;
        }
        let count = inside.len() as f64 + 1.0;
        let mut before = *low;
        for (i, from) in inside.iter().copied().enumerate() {
            let part = (i as f64 + 1.0) / count;
            let wanted = if by == "units" { first + (last - first) * part } else { first * (last / first).powf(part) };
            let was = meter.at(s, from)?;
            // Drawings that are as thick as each other have no steps between them.
            let found = if (last - first).abs() < 1.0 { None } else { meter.place(s, wanted, (*low, *high))? };
            let found = found.filter(|(to, _)| *to > before + APART && *to < high - APART);
            let here: Vec<usize> = styles.iter().filter(|(_, v)| (v - from).abs() < APART).map(|(i, _)| *i).collect();
            let names: Vec<&str> = here.iter().filter_map(|i| font.instances.get(*i)).map(target::instance_name).collect();
            let mut step = Map::new();
            step.insert("instances".into(), json!(here));
            step.insert("names".into(), json!(names));
            step.insert("from".into(), json!(from));
            step.insert("was".into(), json!(was.map(hundredths)));
            step.insert("wanted".into(), json!(hundredths(wanted)));
            before = found.map_or(from, |(to, _)| to);
            proposed.push((from, found, step));
        }
    }
    let real = |from: f64, found: Option<(f64, f64)>| found.map(|(to, _)| (from, to)).filter(|(from, to)| (to - from).abs() >= APART);
    let mut kept: Vec<(f64, f64)> = proposed.iter().filter_map(|(from, found, _)| real(*from, *found)).collect();
    let (all_styles, masters) = places(&font, meter.axis);
    keep_order(&all_styles, &masters, &mut kept);
    let (mut steps, mut moves) = (Vec::new(), Vec::new());
    for (from, mut found, mut step) in proposed {
        if real(from, found).is_some() {
            match moved(&kept, from) {
                Some(to) => moves.push(json!({ "from": from, "to": to })),
                None => found = None,
            }
        }
        step.insert("to".into(), json!(found.map(|(to, _)| to)));
        if let Some((_, reached)) = found {
            step.insert("reached".into(), json!(hundredths(reached)));
        }
        steps.push(Value::Object(step));
    }
    Ok(json!({ "glyph": meter.glyph, "axis": meter.tag, "strokes": meter.strokes(), "by": by, "steps": steps, "moves": moves }))
}

/// The places on `axis` that static styles hold, and those that masters hold.
fn places(font: &Font, axis: usize) -> (Vec<f64>, Vec<f64>) {
    let styles = font.instances.iter().filter(|i| i.kind.is_none()).map(|i| axes::design_value(&i.location, axis)).collect();
    let masters = font.masters.iter().map(|m| axes::design_value(&m.location, axis)).collect();
    (styles, masters)
}

/// Takes back the moves that `font.instance.setPlaces` refuses: one from a master's place, and one that puts two
/// places of the axis out of order, wherever their styles and masters lie on the other axes.
fn keep_order(styles: &[f64], masters: &[f64], moves: &mut Vec<(f64, f64)>) {
    moves.retain(|(from, _)| !masters.iter().any(|v| (v - from).abs() < APART));
    let order = sorted(styles.iter().chain(masters).copied().collect());
    let mut now: Vec<f64> = order.iter().map(|v| moved(moves, *v).unwrap_or(*v)).collect();
    let mut i = 0;
    while let Some(&[a, b]) = now.get(i..i + 2) {
        if b - a >= APART {
            i += 1;
            continue;
        }
        // Back goes whichever of the two has moved; the pair below may then be out of order.
        let back = if order.get(i) == Some(&a) { i + 1 } else { i };
        let (Some(was), Some(place)) = (order.get(back).copied(), now.get_mut(back)) else { break };
        *place = was;
        moves.retain(|(from, _)| (from - was).abs() >= APART);
        i = i.saturating_sub(1);
    }
}

/// Where `v` goes.
fn moved(moves: &[(f64, f64)], v: f64) -> Option<f64> {
    moves.iter().find(|(from, _)| (from - v).abs() < APART).map(|(_, to)| *to)
}

/// `params` with the points of the axis's map that lie at a moved place moved along; `None` when there are none.
fn moved_points(p: &Params, font: &Font, params: &ModelParams, tag: &str, moves: &[(f64, f64)]) -> Result<Option<ModelParams>> {
    if params.get(AXIS_MAPPINGS).is_none() {
        return Ok(None);
    }
    let mut lite = font.clone();
    Arc::make_mut(&mut lite.info).params = params.clone();
    let mappings = iparams::axis_mappings(&lite).map_err(|e| p.bad(e.to_string()))?;
    let Some((_, points)) = mappings.iter().find(|(t, _)| t == tag) else { return Ok(None) };
    if points.iter().all(|(_, internal)| moved(moves, *internal).is_none()) {
        return Ok(None);
    }
    let points: Vec<(f64, f64)> = points.iter().map(|(external, internal)| (*external, moved(moves, *internal).unwrap_or(*internal))).collect();
    iparams::set_axis_mappings(params, tag, &points).map(Some).map_err(|e| p.bad(e.to_string()))
}

fn set_places(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.instance.setPlaces", v)?;
    p.str("axis")?;
    let font = Arc::clone(&s.doc()?.font);
    let axis = axis_of(&p, &font)?;
    let tag = font.axes.get(axis).map(|a| a.tag.clone()).unwrap_or_default();
    let list = p.array("moves")?;
    if list.is_empty() || list.len() > MAX_MOVES {
        return Err(p.bad(format!("`moves` holds 1 to {MAX_MOVES} entries, got {}", list.len())));
    }
    let mut moves: Vec<(f64, f64)> = Vec::with_capacity(list.len());
    for (i, item) in list.iter().enumerate() {
        let number = |key: &str| item.get(key).and_then(Value::as_f64).filter(|v| in_range(*v));
        let (Some(from), Some(to)) = (number("from"), number("to")) else {
            return Err(p.bad(format!("`moves[{i}]` needs `from` and `to`, two numbers")));
        };
        if moved(&moves, from).is_some() {
            return Err(p.bad(format!("`moves` names the place {from} twice")));
        }
        moves.push((from, to));
    }
    let (styles, masters) = places(&font, axis);
    for (from, _) in &moves {
        if masters.iter().any(|v| (v - from).abs() < APART) {
            return Err(p.bad(format!("a master lies at {from} on `{tag}`: only calculated styles move")));
        }
        if !styles.iter().any(|v| (v - from).abs() < APART) {
            return Err(p.bad(format!("no static instance lies at {from} on `{tag}`")));
        }
    }
    let order = sorted(styles.iter().chain(&masters).copied().collect());
    let after: Vec<f64> = order.iter().map(|v| moved(&moves, *v).unwrap_or(*v)).collect();
    if let Some([a, b]) = after.windows(2).find(|w| matches!(w, [a, b] if b - a < APART)) {
        return Err(p.bad(format!("the places on `{tag}` must keep their order: {b} would not lie beyond {a}")));
    }
    let own = moved_points(&p, &font, &font.info.params, &tag, &moves)?;
    let settings: Vec<(usize, ModelParams)> = font
        .instances
        .iter()
        .enumerate()
        .map(|(i, instance)| Ok(moved_points(&p, &font, &instance.params, &tag, &moves)?.map(|params| (i, params))))
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .flatten()
        .collect();
    let mapping = own.is_some() || !settings.is_empty();
    let count = font.axes.len();
    let changed = s.edit("Move Styles along Axis", |font| {
        if let Some(params) = own {
            Arc::make_mut(&mut font.info).params = params;
        }
        let instances = Arc::make_mut(&mut font.instances);
        for (i, params) in settings {
            if let Some(instance) = instances.get_mut(i) {
                instance.params = params;
            }
        }
        let mut changed = Vec::new();
        for (i, instance) in instances.iter_mut().enumerate().filter(|(_, i)| i.kind.is_none()) {
            let Some(to) = moved(&moves, axes::design_value(&instance.location, axis)) else { continue };
            instance.location = (0..count).map(|k| if k == axis { to } else { axes::design_value(&instance.location, k) }).collect();
            changed.push(i);
        }
        Ok(changed)
    })?;
    Ok(json!({ "axis": tag, "instances": changed, "mapping": mapping }))
}

#[cfg(test)]
mod tests {
    use super::keep_order;

    /// What is left is what Move Styles takes.
    #[test]
    fn a_proposed_move_keeps_every_place_of_the_axis_in_order() {
        type Case = (&'static [f64], &'static [f64], &'static [(f64, f64)], &'static [(f64, f64)]);
        let cases: [Case; 9] = [
            // Onto a style that stays, and past it, going up and going down.
            (&[300.0, 400.0], &[], &[(300.0, 400.0)], &[]),
            (&[300.0, 400.0], &[], &[(300.0, 450.0)], &[]),
            (&[300.0, 400.0, 500.0], &[], &[(500.0, 350.0)], &[]),
            // The next one goes on: the place is free.
            (&[300.0, 400.0], &[], &[(300.0, 400.0), (400.0, 500.0)], &[(300.0, 400.0), (400.0, 500.0)]),
            // Short of it.
            (&[300.0, 400.0], &[], &[(300.0, 250.0)], &[(300.0, 250.0)]),
            // Both counted on the top style moving.
            (&[300.0, 400.0, 500.0], &[], &[(300.0, 400.0), (400.0, 500.0)], &[]),
            // A style off the line stands between.
            (&[300.0, 500.0, 350.0], &[], &[(300.0, 400.0), (500.0, 600.0)], &[(500.0, 600.0)]),
            // A master off the line: in the way, and at the place a style would leave.
            (&[300.0], &[100.0, 350.0], &[(300.0, 400.0)], &[]),
            (&[300.0], &[100.0, 300.0], &[(300.0, 320.0)], &[]),
        ];
        for (styles, masters, proposed, kept) in cases {
            let mut moves = proposed.to_vec();
            keep_order(styles, masters, &mut moves);
            assert_eq!(moves, kept, "{styles:?} {masters:?} {proposed:?}");
        }
    }
}
