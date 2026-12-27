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
use glyphcraft_interp::mapping::check_points;
use glyphcraft_interp::params as iparams;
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
            "{glyph: name, by: \"units\" | \"ratio\", axis?: tag (default `wght`, else the first axis), location?: {tag: number} (where the other axes stand; default the origin master's place)} places for the static instances between each two neighboring masters of the line at which the glyph's strokes grow by equal units, or by an equal ratio, from one master over the instances to the next. Instances at a master, and beyond the outermost ones, stay. Nothing is changed: `font.instance.setPlaces` takes `moves` → {glyph, axis, strokes, by, steps: [{instances: [index], names: [string], from, to: number | null (no such place, or `font.instance.setPlaces` would refuse the move), was: units | null, wanted: units, reached?: units}], moves: [{from, to}]}",
            has_doc,
            even_stems
        ),
        cmd!(
            "font.instance.setPlaces",
            "Move Instances along Axis",
            [],
            None,
            "{axis: tag, moves: [{from: number, to: number}] (at most 256, internal coordinates)} moves every static instance that lies at `from` on the axis to `to`, whatever its place on the other axes, in one undo step. A point of the axis's Axis Mappings at `from` moves along, the font's and those of the variable font settings, so the instance keeps its external number. Masters stay: a place where one lies is refused, and so is a move that takes an instance past another place of the axis, or leaves a map with a moved point neither rising nor falling throughout → {axis, instances: [index], mapping: bool}",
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
        let mut home = full(&font, &origin.location.in_order(&font.axes));
        for (key, value) in p.opt_object("location")?.into_iter().flatten() {
            let i = font.axes.iter().position(|a| a.tag == *key).ok_or_else(|| p.bad(format!("`location`: the font has no axis `{key}`")))?;
            let v = value.as_f64().filter(|v| in_range(*v)).ok_or_else(|| p.bad(format!("`location`: the `{key}` value must be a number")))?;
            if let Some(slot) = home.get_mut(i) {
                *slot = v;
            }
        }
        let on = font.masters.iter().filter(|m| on_line(&home, &m.location.in_order(&font.axes), axis)).map(|m| m.location.design(&font.axes, axis));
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

/// The styles at one place, and where they are to go.
struct Step {
    from: f64,
    /// The place with the wanted thickness, and the thickness there.
    found: Option<(f64, f64)>,
    /// What the reply says of it, without where it goes.
    shown: Map<String, Value>,
}

impl Step {
    /// The move, when the place is another one.
    fn goes(&self) -> Option<(f64, f64)> {
        self.found.map(|(to, _)| (self.from, to)).filter(|(from, to)| (to - from).abs() >= APART)
    }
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
        .filter(|(_, i)| i.kind.is_none() && on_line(&meter.home, &i.location.in_order(&font.axes), meter.axis))
        .map(|(i, instance)| (i, instance.location.design(&font.axes, meter.axis)))
        .collect();
    let mut proposed: Vec<Step> = Vec::new();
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
            let mut shown = Map::new();
            shown.insert("instances".into(), json!(here));
            shown.insert("names".into(), json!(names));
            shown.insert("from".into(), json!(from));
            shown.insert("was".into(), json!(was.map(hundredths)));
            shown.insert("wanted".into(), json!(hundredths(wanted)));
            before = found.map_or(from, |(to, _)| to);
            proposed.push(Step { from, found, shown });
        }
    }
    let mut kept: Vec<(f64, f64)> = proposed.iter().filter_map(Step::goes).collect();
    match AxisPlaces::new(&p, &font, meter.axis) {
        Ok(places) => places.settle(&mut kept)?,
        // Move Styles refuses every move while a map cannot be read.
        Err(_) => kept.clear(),
    }
    let (mut steps, mut moves) = (Vec::new(), Vec::new());
    for mut step in proposed {
        if step.goes().is_some() {
            match moved(&kept, step.from) {
                Some(to) => moves.push(json!({ "from": step.from, "to": to })),
                None => step.found = None,
            }
        }
        step.shown.insert("to".into(), json!(step.found.map(|(to, _)| to)));
        if let Some((_, reached)) = step.found {
            step.shown.insert("reached".into(), json!(hundredths(reached)));
        }
        steps.push(Value::Object(step.shown));
    }
    Ok(json!({ "glyph": meter.glyph, "axis": meter.tag, "strokes": meter.strokes(), "by": by, "steps": steps, "moves": moves }))
}

/// Why moves are refused.
struct Refusal {
    why: String,
    /// The place whose move is in the way.
    back: Option<f64>,
}

/// A map of the axis, as `(external, internal)` points.
struct AxisMap {
    /// The index of the instance whose parameters hold it; `None` for the font's.
    of: Option<usize>,
    points: Vec<(f64, f64)>,
}

impl AxisMap {
    /// The points after `moves`; `None` when none lies at a moved place.
    fn after(&self, moves: &[(f64, f64)]) -> Option<Vec<(f64, f64)>> {
        let moves_along = self.points.iter().any(|(_, v)| moved(moves, *v).is_some());
        moves_along.then(|| self.points.iter().map(|(external, v)| (*external, moved(moves, *v).unwrap_or(*v))).collect())
    }

    /// The moved place at the first two points that are not in the order they were in, else the first moved one.
    fn in_the_way(&self, after: &[(f64, f64)], moves: &[(f64, f64)]) -> Option<f64> {
        let goes = |v: &f64| moved(moves, *v).is_some();
        let turned = self.points.windows(2).zip(after.windows(2)).find_map(|(was, now)| {
            let ([a, b], [c, d]) = (was, now) else { return None };
            if (b.1 - a.1) * (d.1 - c.1) > 0.0 { None } else { [a.1, b.1].into_iter().find(goes) }
        });
        turned.or_else(|| self.points.iter().map(|(_, v)| *v).find(goes))
    }
}

/// What moves along an axis have to fit between.
struct AxisPlaces {
    tag: String,
    /// Where static styles lie, and where masters do, whatever their places on the other axes.
    styles: Vec<f64>,
    masters: Vec<f64>,
    /// The font's map and those of the variable font settings.
    maps: Vec<AxisMap>,
}

impl AxisPlaces {
    /// Fails for a map that cannot be read.
    fn new(p: &Params, font: &Font, axis: usize) -> Result<AxisPlaces> {
        let tag = font.axes.get(axis).map(|a| a.tag.clone()).unwrap_or_default();
        let settings = font.instances.iter().enumerate().map(|(i, instance)| (Some(i), &instance.params));
        let mut maps = Vec::new();
        for (of, params) in std::iter::once((None, &font.info.params)).chain(settings) {
            let mappings = iparams::axis_mappings_in(params).map_err(|e| p.bad(e.to_string()))?;
            if let Some((_, points)) = mappings.into_iter().find(|(t, _)| *t == tag) {
                maps.push(AxisMap { of, points });
            }
        }
        let styles = font.instances.iter().filter(|i| i.kind.is_none()).map(|i| i.location.design(&font.axes, axis)).collect();
        let masters = font.masters.iter().map(|m| m.location.design(&font.axes, axis)).collect();
        Ok(AxisPlaces { tag, styles, masters, maps })
    }

    /// Why Move Styles does not take `moves`; `None` when it does.
    fn refused(&self, moves: &[(f64, f64)]) -> Option<Refusal> {
        let tag = &self.tag;
        let holds = |places: &[f64], place: f64| places.iter().any(|v| (v - place).abs() < APART);
        for (from, _) in moves {
            let why = if holds(&self.masters, *from) {
                format!("a master lies at {from} on `{tag}`: an instance at a master does not move")
            } else if !holds(&self.styles, *from) {
                format!("no static instance lies at {from} on `{tag}`")
            } else {
                continue;
            };
            return Some(Refusal { why, back: Some(*from) });
        }
        let order = sorted(self.styles.iter().chain(&self.masters).copied().collect());
        let after: Vec<f64> = order.iter().map(|v| moved(moves, *v).unwrap_or(*v)).collect();
        for (was, now) in order.windows(2).zip(after.windows(2)) {
            if let [a, b] = now
                && b - a < APART
            {
                let why = format!("the places on `{tag}` must keep their order: {b} would not lie beyond {a}");
                return Some(Refusal { why, back: was.iter().copied().find(|v| moved(moves, *v).is_some()) });
            }
        }
        for map in &self.maps {
            let Some(after) = map.after(moves) else { continue };
            if let Err(e) = check_points(tag, &after) {
                return Some(Refusal { why: e.to_string(), back: map.in_the_way(&after, moves) });
            }
        }
        None
    }

    /// Takes moves back until Move Styles takes the rest.
    fn settle(&self, moves: &mut Vec<(f64, f64)>) -> Result<()> {
        moves.truncate(MAX_MOVES);
        while !moves.is_empty()
            && let Some(refusal) = self.refused(moves)
        {
            crate::work::check()?;
            match refusal.back {
                Some(place) => moves.retain(|(from, _)| (from - place).abs() >= APART),
                None => moves.clear(),
            }
        }
        Ok(())
    }
}

/// Where `v` goes.
fn moved(moves: &[(f64, f64)], v: f64) -> Option<f64> {
    moves.iter().find(|(from, _)| (from - v).abs() < APART).map(|(_, to)| *to)
}

fn set_places(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.instance.setPlaces", v)?;
    p.str("axis")?;
    let font = Arc::clone(&s.doc()?.font);
    let axis = axis_of(&p, &font)?;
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
    let places = AxisPlaces::new(&p, &font, axis)?;
    if let Some(refusal) = places.refused(&moves) {
        return Err(p.bad(refusal.why));
    }
    let AxisPlaces { tag, maps, .. } = places;
    let mut mapped: Vec<(Option<usize>, ModelParams)> = Vec::new();
    for map in &maps {
        let Some(points) = map.after(&moves) else { continue };
        let params = match map.of {
            None => Some(&font.info.params),
            Some(i) => font.instances.get(i).map(|instance| &instance.params),
        };
        let Some(params) = params else { continue };
        mapped.push((map.of, iparams::set_axis_mappings(params, &tag, &points).map_err(|e| p.bad(e.to_string()))?));
    }
    let mapping = !mapped.is_empty();
    let count = font.axes.len();
    let changed = s.edit("Move Instances along Axis", |font| {
        let instances = Arc::make_mut(&mut font.instances);
        for (of, params) in mapped {
            match of {
                None => Arc::make_mut(&mut font.info).params = params,
                Some(i) => {
                    if let Some(instance) = instances.get_mut(i) {
                        instance.params = params;
                    }
                }
            }
        }
        let mut changed = Vec::new();
        for (i, instance) in instances.iter_mut().enumerate().filter(|(_, i)| i.kind.is_none()) {
            let Some(to) = moved(&moves, instance.location.design(&font.axes, axis)) else { continue };
            let place: Vec<f64> = (0..count).map(|k| if k == axis { to } else { instance.location.design(&font.axes, k) }).collect();
            instance.location = font.axes.at(place);
            changed.push(i);
        }
        // The names of the places go with the styles.
        glyphcraft_model::particles::move_places(font, &tag, |v| Ok::<_, EngineError>(moved(&moves, v).unwrap_or(v)))?;
        Ok(changed)
    })?;
    Ok(json!({ "axis": tag, "instances": changed, "mapping": mapping }))
}

#[cfg(test)]
mod tests {
    use super::{AxisMap, AxisPlaces, MAX_MOVES};

    /// Moves that are left of `proposed`.
    fn settled(places: &AxisPlaces, proposed: &[(f64, f64)]) -> Vec<(f64, f64)> {
        let mut moves = proposed.to_vec();
        places.settle(&mut moves).unwrap();
        assert!(places.refused(&moves).is_none(), "what is left is refused: {moves:?}");
        moves
    }

    fn axis(styles: &[f64], masters: &[f64], maps: Vec<AxisMap>) -> AxisPlaces {
        AxisPlaces { tag: "wght".into(), styles: styles.to_vec(), masters: masters.to_vec(), maps }
    }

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
            assert_eq!(settled(&axis(styles, masters, Vec::new()), proposed), kept, "{styles:?} {masters:?} {proposed:?}");
        }
    }

    #[test]
    fn a_proposed_move_keeps_every_map_of_the_axis_in_order() {
        type Case = (&'static [(f64, f64)], &'static [(f64, f64)]);
        const PROPOSED: [(f64, f64); 2] = [(300.0, 199.0), (500.0, 347.0)];
        let cases: [Case; 5] = [
            // The point at 300 would pass the one at 250, in a map that rises and in one that falls.
            (&[(100.0, 100.0), (300.0, 250.0), (400.0, 300.0), (900.0, 900.0)], &[(500.0, 347.0)]),
            (&[(100.0, 900.0), (300.0, 300.0), (400.0, 250.0), (900.0, 100.0)], &[(500.0, 347.0)]),
            // A point between two styles that move: only the one that would pass it stays.
            (&[(100.0, 100.0), (300.0, 300.0), (400.0, 400.0), (500.0, 500.0), (900.0, 900.0)], &[(300.0, 199.0)]),
            // Both go along.
            (&[(100.0, 100.0), (300.0, 300.0), (500.0, 500.0), (900.0, 900.0)], &PROPOSED),
            // No point goes along, so none is passed.
            (&[(100.0, 100.0), (300.0, 250.0), (900.0, 900.0)], &PROPOSED),
        ];
        for (points, kept) in cases {
            for of in [None, Some(0)] {
                let places = axis(&[300.0, 500.0], &[100.0, 900.0], vec![AxisMap { of, points: points.to_vec() }]);
                assert_eq!(settled(&places, &PROPOSED), kept, "{points:?} {of:?}");
            }
        }
    }

    #[test]
    fn no_more_moves_are_proposed_than_one_step_takes() {
        let styles: Vec<f64> = (0..300).map(|i| f64::from(i) * 10.0).collect();
        let proposed: Vec<(f64, f64)> = styles.iter().map(|v| (*v, v + 1.0)).collect();
        assert_eq!(settled(&axis(&styles, &[], Vec::new()), &proposed).len(), MAX_MOVES);
    }
}
