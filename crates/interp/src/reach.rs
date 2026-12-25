//! Where the axes end, and the masters: an axis ends at its last master, and a style beyond it is not
//! exported.
//!
//! Rows: `font.master.remove`, `font.axes.setEnds`.
//!
//! A variable font has no drawing to go on to beyond the last master: its outlines turn back to the
//! default towards the end of the axis, and a static style there is extrapolated. So
//! - [`end_at_masters`], for an edit that removes masters, ends each axis at the masters that stay: the
//!   points of the Axis Mappings beyond them go, a stated range gets smaller, and the static styles that
//!   lie beyond now are switched off for export. No style is deleted;
//! - [`set_ends`] does the same for a minimum or maximum somebody types, also where the masters go on past it;
//! - [`go_on_to_masters`], for every edit, has an axis that ended at the last master go on to one that is
//!   placed further out, by the user values the styles there state. The styles stay switched off:
//!   [`reached_again`] names them, for whoever asks the person.
//!
//! What lay beyond the masters before the edit stays as it was: a source may extrapolate on purpose.

use std::collections::BTreeSet;
use std::sync::Arc;

use glyphcraft_model::axes::{self, Mapping, drawn_span};
use glyphcraft_model::{AxisRange, Font, Instance};

use crate::instance::instances_beyond_masters;
use crate::params::{self, AXIS_MAPPINGS};
use crate::{InterpError, MAX_COORDINATE, MAX_MAPPING_POINTS};

/// Coordinates closer than this are one place: a document writes user values with six decimals.
const SAME_PLACE: f64 = 0.001;

/// A point of a map: the user value and the design coordinate.
type Point = (f64, f64);

/// An end an axis got, in user coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct End {
    /// Index into `Font::axes`.
    pub axis: usize,
    /// It is the minimum.
    pub low: bool,
    pub user: f64,
}

/// What an edit did to the ends of the axes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reach {
    /// The ends that moved, of the axes with more than one place left.
    pub ends: Vec<End>,
    /// The axes with a single place left, and its user value.
    pub single: Vec<(usize, f64)>,
    /// The styles switched off for export: indexes into `Font::instances`.
    pub off: Vec<usize>,
    /// The id of the master the font starts from, where that is another one.
    pub start: Option<String>,
}

impl Reach {
    pub fn is_empty(&self) -> bool {
        *self == Reach::default()
    }
}

/// `v` with six decimals, as a document writes it.
fn written(v: f64) -> f64 {
    (v * 1e6).round() / 1e6
}

fn is_static(inst: &Instance) -> bool {
    inst.kind.as_deref() != Some("variable")
}

/// Whether axis `i` has a range (not a list of values) and a tag of its own, which its map goes by.
fn ranges(font: &Font, i: usize) -> bool {
    font.axes.get(i).is_some_and(|axis| axis.values.is_empty() && font.axes.iter().filter(|a| a.tag == axis.tag).count() == 1)
}

/// The points without those beyond the design coordinates `low` and `high`, where these are given. An end
/// that points were cut at gets one of its own, with the user value it had. `None` when no point goes.
fn cut(points: &[Point], low: Option<f64>, high: Option<f64>) -> Option<Vec<Point>> {
    let under = |d: f64| low.is_some_and(|end| d < end - SAME_PLACE);
    let over = |d: f64| high.is_some_and(|end| d > end + SAME_PLACE);
    let mut kept: Vec<Point> = points.iter().copied().filter(|(_, d)| !under(*d) && !over(*d)).collect();
    if kept.len() == points.len() {
        return None;
    }
    let map = Mapping::new(points.to_vec(), 0.0);
    let was_cut = [points.iter().any(|p| under(p.1)), points.iter().any(|p| over(p.1))];
    for (end, _) in [low, high].into_iter().zip(was_cut).filter(|(_, was)| *was) {
        let Some(end) = end else { continue };
        if !kept.iter().any(|(_, d)| (d - end).abs() <= SAME_PLACE) {
            kept.push((written(map.to_user(end)), end));
        }
    }
    kept.sort_by(|a, b| a.0.total_cmp(&b.0));
    Some(kept)
}

/// Writes `points` as the font's map of the axis tagged `tag`. A map that breaks the rules, as a source
/// can have it, stays as it is.
fn write(font: &mut Font, tag: &str, points: &[Point]) {
    if let Ok(params) = params::set_axis_mappings(&font.info.params, tag, points) {
        Arc::make_mut(&mut font.info).params = params;
    }
}

/// Cuts the maps of axis `i` that a source states: the font's, and those of its variable font settings.
fn cut_stated_maps(font: &mut Font, i: usize, low: Option<f64>, high: Option<f64>) {
    let Some(tag) = font.axes.get(i).map(|a| a.tag.clone()) else { return };
    let cut_of = |params: &glyphcraft_model::Params| {
        let maps = params::axis_mappings_in(params).ok()?;
        let points = maps.into_iter().find(|(t, _)| *t == tag)?.1;
        params::set_axis_mappings(params, &tag, &cut(&points, low, high)?).ok()
    };
    if let Some(params) = cut_of(&font.info.params) {
        Arc::make_mut(&mut font.info).params = params;
    }
    let own: Vec<_> = font
        .instances
        .iter()
        .enumerate()
        .filter(|(_, inst)| !is_static(inst) && inst.params.get(AXIS_MAPPINGS).is_some())
        .filter_map(|(at, inst)| Some((at, cut_of(&inst.params)?)))
        .collect();
    for (at, params) in own {
        if let Some(inst) = Arc::make_mut(&mut font.instances).get_mut(at) {
            inst.params = params;
        }
    }
}

/// The range `r`, which a source states for axis `i` of `before`, ended at the design coordinates `low` and
/// `high`, where these are given; the masters reach over `now` now.
fn cut_range(before: &Font, i: usize, r: AxisRange, low: Option<f64>, high: Option<f64>, now: (f64, f64)) -> AxisRange {
    let user = |design: f64| written(axes::stated_range_value(before, i, design));
    let falls = drawn_span(before, i).is_some_and(|(lo, hi)| user(hi) < user(lo));
    let (to_min, to_max) = if falls { (high, low) } else { (low, high) };
    let mut minimum = to_min.map_or(r.minimum, |d| r.minimum.max(user(d)));
    let mut maximum = to_max.map_or(r.maximum, |d| r.maximum.min(user(d)));
    if minimum > maximum {
        // The stated range lay wholly beyond the masters that stay.
        let (a, b) = (user(now.0), user(now.1));
        (minimum, maximum) = (a.min(b), a.max(b));
    }
    AxisRange { minimum, default: r.default.max(minimum).min(maximum), maximum }
}

/// The exported static styles beyond the masters.
fn exported_beyond(font: &Font) -> Vec<usize> {
    let exported: Vec<usize> = font.instances.iter().enumerate().filter(|(_, inst)| inst.exports && is_static(inst)).map(|(i, _)| i).collect();
    let beyond = instances_beyond_masters(font, &exported);
    exported.into_iter().zip(beyond).filter(|(_, axes)| !axes.is_empty()).map(|(i, _)| i).collect()
}

/// The exported static styles past an end of axis `i`, whether or not a master is drawn there.
fn exported_past_ends(font: &Font, i: usize) -> Vec<usize> {
    let Some(axis) = font.axes.get(i) else { return Vec::new() };
    let (styles, designs): (Vec<usize>, Vec<f64>) = font
        .instances
        .iter()
        .enumerate()
        .filter(|(_, inst)| inst.exports && is_static(inst))
        .map(|(at, inst)| (at, axes::design_value(&inst.location, i)))
        .unzip();
    let own = axes::mapping_parameter(font, &axis.tag).is_some_and(|points| !points.is_empty());
    let (values, low, high) = if own || axis.range.is_some() {
        let range = axes::range(font, i);
        (axes::stated_range_values(font, i, designs), range.minimum, range.maximum)
    } else {
        // The map follows from the masters and styles: it ends at its outermost design coordinates.
        let map = axes::mapping(font, i);
        let (low, high) = map.pairs().iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), (_, d)| (lo.min(*d), hi.max(*d)));
        (designs, low, high)
    };
    styles.into_iter().zip(values).filter(|(_, v)| *v < low - SAME_PLACE || *v > high + SAME_PLACE).map(|(at, _)| at).collect()
}

/// Switches off the styles `off` of `font` but for those in `already`, and says which these are.
fn switch_off(font: &mut Font, mut off: Vec<usize>, already: impl FnOnce() -> Vec<usize>) -> Vec<usize> {
    if !off.is_empty() {
        let already: BTreeSet<usize> = already().into_iter().collect();
        off.retain(|i| !already.contains(i));
    }
    if !off.is_empty() {
        let styles = Arc::make_mut(&mut font.instances);
        for i in &off {
            if let Some(inst) = styles.get_mut(*i) {
                inst.exports = false;
            }
        }
    }
    off
}

/// What an edit that made `font` from `before`, whose axes are the same, did to the ends of the axes; `off` it
/// switched off.
fn told(font: &Font, before: &Font, off: Vec<usize>) -> Reach {
    let mut out = Reach { off, ..Reach::default() };
    let wide = |r: &AxisRange| r.maximum - r.minimum > SAME_PLACE;
    for axis in 0..font.axes.len() {
        if font.axes.get(axis).is_none_or(|a| !a.values.is_empty()) {
            continue;
        }
        let (was, now) = (axes::range(before, axis), axes::range(font, axis));
        if wide(&was) && !wide(&now) {
            out.single.push((axis, now.default));
            continue;
        }
        for (low, from, to) in [(true, was.minimum, now.minimum), (false, was.maximum, now.maximum)] {
            if (from - to).abs() > SAME_PLACE {
                out.ends.push(End { axis, low, user: to });
            }
        }
    }
    let start = axes::origin(font).map(|m| &m.id);
    if start != axes::origin(before).map(|m| &m.id) {
        out.start = start.cloned();
    }
    out
}

/// Ends the axes of `font` at its masters, after an edit removed some of those `before` has; see the module.
/// The two fonts have the same axes and styles.
pub fn end_at_masters(font: &mut Font, before: &Font) -> Reach {
    let axes_now: Vec<usize> = (0..font.axes.len()).filter(|i| ranges(font, *i)).collect();
    let mut derived = Vec::new();
    for i in axes_now {
        let (Some(was), Some(now)) = (drawn_span(before, i), drawn_span(font, i)) else { continue };
        let low = (now.0 > was.0 + SAME_PLACE).then_some(now.0);
        let high = (now.1 < was.1 - SAME_PLACE).then_some(now.1);
        if low.is_none() && high.is_none() {
            continue;
        }
        let Some(axis) = font.axes.get(i) else { continue };
        if let Some(range) = axis.range {
            let range = cut_range(before, i, range, low, high, now);
            if let Some(axis) = Arc::make_mut(&mut font.axes).get_mut(i) {
                axis.range = Some(range);
            }
        } else if axes::mapping_parameter(font, &axis.tag).is_none_or(|own| own.is_empty()) {
            derived.push((i, low, high));
        }
        cut_stated_maps(font, i, low, high);
    }
    let beyond = exported_beyond(font);
    let off = switch_off(font, beyond, || exported_beyond(before));
    // A map that comes from the exported styles has fewer of them to come from. Where it would give the places
    // that stay other user values, the values they had are written down.
    for (i, low, high) in derived {
        let was = axes::mapping(before, i);
        let points = cut(was.pairs(), low, high).unwrap_or_else(|| was.pairs().to_vec());
        let now = axes::mapping(font, i);
        if points.iter().any(|(user, design)| (now.to_user(*design) - user).abs() > SAME_PLACE)
            && let Some(tag) = font.axes.get(i).map(|a| a.tag.clone())
        {
            write(font, &tag, &points);
        }
    }
    told(font, before, off)
}

/// How the end of a map takes another user value.
#[derive(Clone, Copy, PartialEq)]
enum Hold {
    /// It stands at the last master: up to the point beside it, it stays there and only gets the new number.
    Place,
    /// It goes past the last master, or the axis has no map and its numbers are design coordinates: every number
    /// inside it cuts the axis.
    Line,
    /// The stated range ends elsewhere than the map, which gives way only where the range ends inside it.
    Neither,
}

/// The `points` (by user value, at least one) with their first (`low`) or last one at the user value `to`, as `hold`
/// says. Where the map is cut the points beyond go, and it ends on the line it had.
fn with_end(mut points: Vec<Point>, low: bool, to: f64, hold: Hold) -> Vec<Point> {
    let beyond = |user: f64| if low { user < to - SAME_PLACE } else { user > to + SAME_PLACE };
    if low {
        points.reverse();
    }
    // The end is the last one from here on.
    let beside = points.len().checked_sub(2).and_then(|at| points.get(at)).copied();
    let at_beside = beside.is_some_and(|p| beyond(p.0) || (p.0 - to).abs() <= SAME_PLACE);
    if at_beside || (hold != Hold::Place && points.last().is_some_and(|end| beyond(end.0))) {
        let mut sorted = points.clone();
        sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
        let design = written(Mapping::new(sorted, 0.0).to_design(to));
        points.retain(|p| !beyond(p.0));
        if !points.last().is_some_and(|p| (p.0 - to).abs() <= SAME_PLACE) {
            points.push((to, design));
        }
    } else if hold != Hold::Neither
        && let Some(end) = points.last_mut()
    {
        end.0 = to;
    }
    points.sort_by(|a, b| a.0.total_cmp(&b.0));
    points
}

/// Has axis `i` begin at the user value `minimum` and end at `maximum`, where these are given, and switches off
/// the styles that lie beyond the axis then. Refuses an axis with a list of values, a number that is no usable
/// one, a minimum that is not under the maximum, and an end that would leave out the place the font starts from.
pub fn set_ends(font: &mut Font, i: usize, minimum: Option<f64>, maximum: Option<f64>) -> Result<Reach, InterpError> {
    let axis = font.axes.get(i).ok_or_else(|| InterpError::UnknownAxis(format!("number {}", i + 1)))?;
    let (tag, stated) = (axis.tag.clone(), axis.range);
    let refuse = |reason: String| InterpError::BadMapping { axis: tag.clone(), reason };
    if !axis.values.is_empty() {
        return Err(refuse("it has a list of values, not a range".into()));
    }
    if !ranges(font, i) {
        return Err(refuse("another axis has the same tag".into()));
    }
    for v in [minimum, maximum].into_iter().flatten() {
        if !(v.is_finite() && v.abs() <= MAX_COORDINATE) {
            return Err(InterpError::BadNumber { what: format!("the value {v}") });
        }
    }
    let was = axes::range(font, i);
    let (low, high) = (minimum.unwrap_or(was.minimum), maximum.unwrap_or(was.maximum));
    if (low - was.minimum).abs() <= SAME_PLACE && (high - was.maximum).abs() <= SAME_PLACE {
        return Ok(Reach::default());
    }
    if was.maximum - was.minimum <= SAME_PLACE {
        return Err(refuse("all the masters stand at one place of it, which is both its ends".into()));
    }
    if low >= high {
        return Err(refuse(format!("its minimum, {low}, must be less than its maximum, {high}")));
    }
    if was.default < low - SAME_PLACE || was.default > high + SAME_PLACE {
        let start = axes::origin(font).map_or("its default", |m| font.master_name(m));
        return Err(refuse(format!("the font starts from {start} at {}, which must stay between the ends", written(was.default))));
    }
    let own = params::axis_mappings(font)?.into_iter().find(|(t, _)| *t == tag).map(|(_, points)| points).filter(|points| !points.is_empty());
    let mut points = match (&own, stated) {
        (Some(own), _) => own.clone(),
        // A stated range without a map is in design coordinates.
        (None, Some(r)) => {
            let mut points: Vec<Point> = [r.minimum, r.default, r.maximum].map(|v| (v, v)).to_vec();
            points.dedup();
            points
        }
        (None, None) => axes::mapping(font, i).into_pairs(),
    };
    for (is_low, to, old) in [(true, minimum, was.minimum), (false, maximum, was.maximum)] {
        let Some(to) = to else { continue };
        let end = if is_low { points.first() } else { points.last() };
        let within = |d: f64| drawn_span(font, i).is_some_and(|(a, b)| (a - SAME_PLACE..=b + SAME_PLACE).contains(&d));
        let hold = match end {
            Some(p) if stated.is_some() && (p.0 - old).abs() > SAME_PLACE => Hold::Neither,
            Some(p) if !within(p.1) || (own.is_none() && stated.is_some()) => Hold::Line,
            _ => Hold::Place,
        };
        points = with_end(points, is_low, to, hold);
    }
    crate::mapping::check_points(&tag, &points)?;
    let before = font.clone();
    let as_stated = own.is_none() && stated.is_some() && points.iter().all(|(user, design)| (user - design).abs() <= SAME_PLACE);
    if !as_stated {
        let params = params::set_axis_mappings(&font.info.params, &tag, &points)?;
        Arc::make_mut(&mut font.info).params = params;
    }
    if let Some(r) = stated
        && let Some(axis) = Arc::make_mut(&mut font.axes).get_mut(i)
    {
        axis.range = Some(AxisRange { minimum: low, default: r.default.max(low).min(high), maximum: high });
    }
    let past = exported_past_ends(font, i);
    let off = switch_off(font, past, || {
        let mut already = exported_past_ends(&before, i);
        already.extend(exported_beyond(&before));
        already
    });
    Ok(told(font, &before, off))
}

/// The points that lead the map `points` (by user value, not empty) on to the design coordinate `end`, beyond the
/// highest (`high`) or the lowest one it has: the user values the static styles on the way and the master at `end`
/// state, where these go on the way the map goes, else the end alone on the line of the last two points. Whether a
/// style that is switched off gave a value, and whether the end is only on that line, stand beside them.
fn onward(font: &Font, i: usize, points: &[Point], end: f64, high: bool) -> Option<(Vec<Point>, bool, bool)> {
    let mut by_design = points.to_vec();
    by_design.sort_by(|a, b| if high { a.1.total_cmp(&b.1) } else { b.1.total_cmp(&a.1) });
    let edge = by_design.last().copied()?;
    let before_edge = by_design.len().checked_sub(2).and_then(|at| by_design.get(at)).copied();
    // How the user values go from the edge outwards.
    let rises = match before_edge {
        Some(inner) => edge.0 > inner.0,
        None => high,
    };
    let on = |from: f64, to: f64| if rises { to > from + SAME_PLACE } else { to < from - SAME_PLACE };
    let out = |d: f64| if high { d - edge.1 } else { edge.1 - d };
    let reach = out(end);
    if reach <= SAME_PLACE {
        return None;
    }
    let mut styles: Vec<(Point, bool)> = font
        .instances
        .iter()
        .filter(|inst| is_static(inst))
        .filter_map(|inst| {
            let design = axes::design_value(&inst.location, i);
            let within = out(design) > SAME_PLACE && out(design) <= reach + SAME_PLACE;
            Some(((axes::instance_stated_value(font, i, inst).filter(|_| within)?, design), !inst.exports))
        })
        .collect();
    styles.sort_by(|a, b| out(a.0.1).total_cmp(&out(b.0.1)));
    styles.dedup_by(|next, kept| (next.0.1 - kept.0.1).abs() <= SAME_PLACE);
    let line = |list: &[(Point, bool)]| {
        let mut from = edge.0;
        list.iter().all(|((user, _), _)| on(std::mem::replace(&mut from, *user), *user))
    };
    if !line(&styles) || points.len() + styles.len() >= MAX_MAPPING_POINTS {
        styles.clear();
    }
    let by_off = styles.iter().any(|(_, off)| *off);
    let mut new: Vec<Point> = styles.into_iter().map(|(p, _)| p).collect();
    let last = new.last().copied().unwrap_or(edge);
    let mut guessed = false;
    if (last.1 - end).abs() > SAME_PLACE {
        let there = |m: &&glyphcraft_model::Master| (axes::design_value(&m.location, i) - end).abs() <= SAME_PLACE;
        let stated = font.masters.iter().filter(there).find_map(|m| axes::master_stated_value(font, i, m)).filter(|user| on(last.0, *user));
        let inner = new.len().checked_sub(2).and_then(|at| new.get(at)).copied().or(if new.is_empty() { before_edge } else { Some(edge) });
        let user = stated.unwrap_or_else(|| {
            guessed = true;
            let slope = inner.map_or(1.0, |p| (last.0 - p.0) / (last.1 - p.1));
            written(last.0 + (end - last.1) * slope)
        });
        let tag = font.axes.get(i).map_or("", |a| a.tag.as_str());
        let usable = match tag {
            "wght" => (1.0..=1000.0).contains(&user),
            "wdth" => user > 0.0 && user <= MAX_COORDINATE,
            _ => user.abs() <= MAX_COORDINATE,
        };
        if !usable {
            return None;
        }
        new.push((user, end));
    }
    Some((new, by_off, guessed))
}

/// Has the axes of `font` go on to the masters an edit of `before` placed further out than any was, where the
/// map of the axis ends before them; see the module. Left alone: an axis whose map or range the edit changed
/// itself, one with a stated range where nothing says which user value the new master has
/// (`glyphcraft_model::axes::widen_stated_ranges` widens that one), and one without a map of its own whose
/// exported styles lead on to the new master.
pub fn go_on_to_masters(font: &mut Font, before: &Font) {
    if Arc::ptr_eq(&font.masters, &before.masters) {
        return;
    }
    for i in 0..font.axes.len() {
        let Some(axis) = font.axes.get(i).filter(|_| ranges(font, i)) else { continue };
        let same_axis = |k: &usize| before.axes.get(*k).is_some_and(|a| a.tag == axis.tag && a.name == axis.name && a.range == axis.range);
        let Some(was_at) = Some(i).filter(same_axis).or_else(|| (0..before.axes.len()).find(same_axis)) else { continue };
        let (Some(was), Some(now)) = (drawn_span(before, was_at), drawn_span(font, i)) else { continue };
        let ends = [(false, now.0, now.0 < was.0 - SAME_PLACE), (true, now.1, now.1 > was.1 + SAME_PLACE)];
        if !ends.iter().any(|(_, _, further)| *further) {
            continue;
        }
        let own = axes::mapping_parameter(font, &axis.tag).filter(|own| !own.is_empty());
        if own != axes::mapping_parameter(before, &axis.tag).filter(|own| !own.is_empty()) {
            continue;
        }
        let stated = axis.range.is_some();
        let has_own = own.is_some();
        let mut points = match own {
            Some(own) => own,
            None if stated => continue,
            None => {
                let map = axes::mapping(before, was_at);
                if map.is_identity() {
                    continue;
                }
                map.into_pairs()
            }
        };
        let had = points.len();
        for (high, end, _) in ends.into_iter().filter(|(_, _, further)| *further) {
            let Some((new, by_off, guessed)) = onward(font, i, &points, end, high) else { continue };
            let leads = |(user, design): &Point| (axes::mapping(font, i).to_user(*design) - user).abs() <= SAME_PLACE;
            if (stated && guessed) || (!has_own && (!by_off || new.iter().all(leads))) {
                continue;
            }
            points.extend(new);
        }
        if points.len() == had {
            continue;
        }
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        let tag = axis.tag.clone();
        write(font, &tag, &points);
    }
}

/// The static styles that are switched off and lie within the masters, but lay beyond them in `before`: an edit
/// that placed a master further out reached them. None when the masters are the same.
pub fn reached_again(font: &Font, before: &Font) -> Vec<usize> {
    if Arc::ptr_eq(&font.masters, &before.masters) {
        return Vec::new();
    }
    let is_off = |inst: &Instance| is_static(inst) && !inst.exports;
    let same = |i: usize, inst: &Instance| before.instances.get(i).is_some_and(|b| is_off(b) && b.name == inst.name && b.location == inst.location);
    let off: Vec<usize> = font.instances.iter().enumerate().filter(|(i, inst)| is_off(inst) && same(*i, inst)).map(|(i, _)| i).collect();
    if off.is_empty() {
        return off;
    }
    let (was, now) = (instances_beyond_masters(before, &off), instances_beyond_masters(font, &off));
    off.into_iter().zip(was.iter().zip(&now)).filter(|(_, (was, now))| !was.is_empty() && now.is_empty()).map(|(i, _)| i).collect()
}
