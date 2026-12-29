//! The Fit Curve section of the Palette (`docs/spec/04-palette.md` § Fit Curve): handle lengths
//! of curve segments as percentages.
//!
//! A handle's percentage is its length over the distance from its node to the point where the
//! two handles' lines cross; when they do not cross ahead of both nodes (parallel handles), or
//! cross more than [`MAX_CROSSING_CHORDS`] chords from one of them (nearly parallel ones) or almost
//! in one of them, over the chord. A handle of length zero points along the line or handle at the
//! other side of its node when that is smooth, else along the chord. A segment counts as named when one of its handles is among the points, when both
//! its end nodes are, or when it is in `segments`; both handles change together. Only cubic
//! segments have handles to fit. The eight steps spread evenly between the lower and upper
//! percentage of the range: the `Fit Curve Panel Settings` parameter, else 48 and 74, unless
//! `min` and `max` are given.

use std::collections::BTreeSet;

use glyphcraft_geom::{Point, Vec2, round_point};
use glyphcraft_model::{Font, LayerParts, NodeKind, Path};
use serde_json::{Value, json};

use super::common::grid;
use super::keep_marks::{handles_for, outline_place};
use super::node::group;
use super::*;
use crate::params::{Params, TargetKind as K, Targets};

/// The range of the eight steps when the font does not set one (the handbook's example).
pub const DEFAULT_RANGE: (f64, f64) = (48.0, 74.0);
/// The font parameter that sets the range: two numbers, as text ("52, 78") or a list.
const RANGE_PARAMETER: &str = "Fit Curve Panel Settings";
/// How far a percentage may be from a step and still count as on it, for plus and minus.
const STEP_TOLERANCE: f64 = 0.5;
/// The farthest from either node, in chords, that the handles' lines may cross for the crossing to count as 100 %.
const MAX_CROSSING_CHORDS: f64 = 3.0;
/// The nearest to either node, in chords, that they may cross: a handle on the chord crosses the other's line in the other's node.
const MIN_CROSSING_CHORDS: f64 = 0.02;

pub fn specs() -> Vec<CommandSpec> {
    const TARGETS: &[K] = &[K::Layer, K::Points, K::Segments];
    vec![
        cmd!(
            "fitCurve.setRange",
            "Set Fit Curve Range",
            [],
            None,
            "{min?: percent, max?: percent} the Fit Curve range fields, each held to 1..100; step 1 applies min, step 8 max. In a font with the parameter `Fit Curve Panel Settings` it is written there, as one undo step → {min, max}",
            has_doc,
            set_range
        ),
        cmd!(
            "fitCurve.applyStep",
            "Fit Curve",
            [],
            Some("Ctrl+Alt+1"),
            "{glyph: name, layer?: id, side?, points?: [[shape, node]], segments?: [[shape, node]], step: 1..8, min?: percent, max?: percent} sets both handles of each named curve segment to step 1 to 8 of the range (step 1 is min, step 8 max, the others evenly between; the range defaults to the font's Fit Curve parameter, else 48 to 74) → {segments: count, percent, selection}",
            has_doc,
            apply_step
        )
        .targets(TARGETS)
        .when("editView"),
        cmd!(
            "fitCurve.setHandleLength",
            "Set Handle Length",
            [],
            None,
            "{glyph: name, layer?: id, side?, points?: [[shape, node]], segments?: [[shape, node]], percent: number (clamped to 1..100), handle?: \"first\" | \"second\"} sets both handles of each named curve segment, or the one named (the first and second in path order), to the percentage → {segments: count, percent, selection}",
            has_doc,
            set_handle_length
        )
        .targets(TARGETS),
        cmd!(
            "fitCurve.increase",
            "Increase Handle Length",
            [],
            None,
            "{glyph: name, layer?: id, side?, points?: [[shape, node]], segments?: [[shape, node]], min?: percent, max?: percent} moves each named curve segment to the next of the eight steps above its mean percentage (at most the top of the range; handles longer than that keep their mean length) → {segments: count, selection}",
            has_doc,
            increase
        )
        .targets(TARGETS),
        cmd!(
            "fitCurve.decrease",
            "Decrease Handle Length",
            [],
            None,
            "{glyph: name, layer?: id, side?, points?: [[shape, node]], segments?: [[shape, node]], min?: percent, max?: percent} moves each named curve segment to the step below its mean percentage (at least the bottom of the range; handles shorter than that keep their mean length) → {segments: count, selection}",
            has_doc,
            decrease
        )
        .targets(TARGETS),
        cmd!(
            "fitCurve.balanceHandles",
            "Balance Handles",
            ["Path", "Curves"],
            None,
            "{glyph: name, layer?: id, side?, points?: [[shape, node]], segments?: [[shape, node]]} sets both handles of each named curve segment to their mean percentage → {segments: count, selection}",
            has_doc,
            balance
        )
        .targets(TARGETS),
        cmd!(
            query "fitCurve.getHandleLength",
            "Get Handle Length",
            [],
            None,
            "{glyph: name, layer?: id, side?, points?: [[shape, node]], segments?: [[shape, node]]} the handle percentages of each named curve segment → {segments: [{segment: [shape, node], percents: [first, second]}], percent: mean of all}",
            has_doc,
            get_handle_length
        )
        .targets(TARGETS),
    ]
}

/// One cubic segment's geometry: its ends, its handles, and for each handle the direction it
/// points in and the length that counts as 100 %.
#[derive(Clone, Copy, Debug)]
struct Frame {
    p0: Point,
    p3: Point,
    u1: Vec2,
    u2: Vec2,
    full1: f64,
    full2: f64,
    h1: Point,
    h2: Point,
}

const EPS: f64 = 1e-9;

fn unit(v: Vec2) -> Option<Vec2> {
    let len = v.hypot();
    (len > EPS && len.is_finite()).then(|| v / len)
}

impl Frame {
    /// `before` and `after`: the directions in which smooth nodes at the start and at the end go on.
    fn new([p0, h1, h2, p3]: [Point; 4], before: Option<Vec2>, after: Option<Vec2>) -> Option<Self> {
        let chord = p3 - p0;
        let u1 = unit(h1 - p0).or(before).or_else(|| unit(chord))?;
        let u2 = unit(h2 - p3).or(after).or_else(|| unit(-chord))?;
        let cross = u1.cross(u2);
        let (s, r) = if cross.abs() > 1e-9 { (chord.cross(u2) / cross, -u1.cross(chord) / cross) } else { (-1.0, -1.0) };
        let len = chord.hypot();
        let reach = len * MIN_CROSSING_CHORDS..=len * MAX_CROSSING_CHORDS;
        let (full1, full2) = if reach.contains(&s) && reach.contains(&r) { (s, r) } else { (len, len) };
        (full1 > EPS && full2 > EPS).then_some(Frame { p0, p3, u1, u2, full1, full2, h1, h2 })
    }

    fn percents(&self) -> (f64, f64) {
        ((self.h1 - self.p0).hypot() * 100.0 / self.full1, (self.h2 - self.p3).hypot() * 100.0 / self.full2)
    }

    /// The two handles at the given percentages.
    fn handles(&self, a: f64, b: f64) -> (Point, Point) {
        (self.p0 + self.u1 * (self.full1 * a / 100.0), self.p3 + self.u2 * (self.full2 * b / 100.0))
    }
}

/// A named curve segment: its path, the indices of its handles, and its geometry.
struct Named {
    shape: usize,
    start: usize,
    end: usize,
    handles: (usize, usize),
    frame: Frame,
}

/// The geometry of the cubic segment from the node `start` to the node `end` of `path`, as the outline has it.
fn frame(path: &Path, start: usize, handles: (usize, usize), end: usize) -> Option<Frame> {
    let at = |i: usize| outline_place(path, i);
    let last = path.nodes.len().checked_sub(1)?;
    let previous = start.checked_sub(1).or(path.closed.then_some(last));
    let next = if end < last { Some(end + 1) } else { path.closed.then_some(0) };
    let goes_on = |node: usize, from: Option<usize>| {
        let smooth = path.nodes.get(node).is_some_and(|node| node.smooth);
        from.filter(|_| smooth).and_then(|from| unit(at(node)? - at(from)?))
    };
    Frame::new([at(start)?, at(handles.0)?, at(handles.1)?, at(end)?], goes_on(start, previous), goes_on(end, next))
}

/// Why [`named`] finds nothing: `t` names quadratic segments, or no curve.
fn nothing_named(parts: LayerParts, t: &Targets) -> &'static str {
    let on = t.points.iter().chain(&t.segments).map(|&(s, _)| s).collect::<BTreeSet<_>>();
    let quadratic = on.into_iter().filter_map(|s| parts.path(s)).flat_map(|p| &p.nodes).any(|n| n.kind == NodeKind::QCurve);
    if quadratic {
        "the targets are on quadratic segments, whose off-curve points have no lengths to fit: Fit Curve changes cubic segments"
    } else {
        "none of the targets is on a curve segment"
    }
}

/// The cubic segments `t` names in `parts`, in path order.
fn named(parts: LayerParts, t: &Targets) -> Vec<Named> {
    let points = group(&t.points);
    let ends = group(&t.segments);
    let shapes: BTreeSet<usize> = points.keys().chain(ends.keys()).copied().collect();
    let mut out = Vec::new();
    for s in shapes {
        let Some(path) = parts.path(s) else { continue };
        let empty = BTreeSet::new();
        let pts = points.get(&s).unwrap_or(&empty);
        let named_ends = ends.get(&s).unwrap_or(&empty);
        for seg in path.segments() {
            let &[a, b] = seg.handles.as_slice() else { continue };
            if path.nodes.get(seg.end).map(|n| n.kind) != Some(NodeKind::Curve) {
                continue;
            }
            let chosen =
                pts.contains(&a) || pts.contains(&b) || (pts.contains(&seg.start) && pts.contains(&seg.end)) || named_ends.contains(&seg.end);
            if !chosen {
                continue;
            }
            if let Some(frame) = frame(path, seg.start, (a, b), seg.end) {
                out.push(Named { shape: s, start: seg.start, end: seg.end, handles: (a, b), frame });
            }
        }
    }
    out
}

/// A percentage from 1 to 100.
fn percent_value(v: f64) -> f64 {
    v.clamp(1.0, 100.0)
}

/// The range of the eight steps: `min` and `max` when given, else the font's parameter, else
/// the default.
fn range(p: &Params, font: &Font) -> Result<(f64, f64)> {
    let (dmin, dmax) = font_range(font).unwrap_or(DEFAULT_RANGE);
    let min = p.opt_f64("min")?.map_or(dmin, percent_value);
    let max = p.opt_f64("max")?.map_or(dmax, percent_value);
    Ok(if min <= max { (min, max) } else { (max, min) })
}

/// The range the Fit Curve fields show for the active document: the font parameter's, else the one set in the
/// session, else the default; none without a document.
pub(super) fn session_range(s: &Session) -> Option<[f64; 2]> {
    let doc = s.active()?;
    if let Some((min, max)) = stored_range(&doc.font) {
        return Some([min, max]);
    }
    let set = s.tool_state().palette.fit_curve_range.filter(|(of, _)| *of == doc.id).map(|(_, range)| range);
    Some(set.unwrap_or([DEFAULT_RANGE.0, DEFAULT_RANGE.1]))
}

fn set_range(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("fitCurve.setRange", v)?;
    let (min, max) = (p.opt_f64("min")?, p.opt_f64("max")?);
    if min.is_none() && max.is_none() {
        return Err(p.bad("give `min`, `max` or both"));
    }
    if [min, max].iter().flatten().any(|n| !n.is_finite()) {
        return Err(p.bad("`min` and `max` must be numbers"));
    }
    let [old_min, old_max] = session_range(s).ok_or_else(|| p.bad("no document open"))?;
    let hold = |n: f64| n.clamp(1.0, 100.0);
    let (min, max) = (hold(min.unwrap_or(old_min)), hold(max.unwrap_or(old_max)));
    let doc = s.active().ok_or_else(|| p.bad("no document open"))?;
    let (id, stored) = (doc.id, doc.font.info.params.get(RANGE_PARAMETER).is_some());
    if stored {
        s.edit("Set Fit Curve Range", |font| {
            let text = format!("{min}, {max}");
            std::sync::Arc::make_mut(&mut font.info).params.set(RANGE_PARAMETER, glyphcraft_model::plist::Value::String(text.into()));
            Ok(())
        })?;
        s.tool_state.palette.fit_curve_range = None;
    } else {
        s.tool_state.palette.fit_curve_range = Some((id, [min, max]));
    }
    Ok(json!({"min": min, "max": max}))
}

/// The range the font's `Fit Curve Panel Settings` parameter sets, held to 1..100 and ordered;
/// `None` when the font has no such parameter or it is not two numbers.
pub fn font_range(font: &Font) -> Option<(f64, f64)> {
    stored_range(font).map(|(a, b)| if a <= b { (a, b) } else { (b, a) })
}

/// [`font_range`] in the order it is written, so a field set past the other one keeps its value.
fn stored_range(font: &Font) -> Option<(f64, f64)> {
    use glyphcraft_model::plist::Value as Plist;
    let v = font.info.params.get(RANGE_PARAMETER)?;
    let numbers: Vec<f64> = match v {
        Plist::String(_) => v.as_str()?.split(',').filter_map(|s| s.trim().parse::<f64>().ok()).collect(),
        Plist::Array(a) => {
            a.items.iter().filter_map(|i| i.as_num().map(|n| n.as_f64()).or_else(|| i.as_str().and_then(|s| s.trim().parse().ok()))).collect()
        }
        _ => return None,
    };
    let &[a, b] = numbers.as_slice() else { return None };
    if !(a.is_finite() && b.is_finite()) {
        return None;
    }
    Some((percent_value(a), percent_value(b)))
}

/// The percentage of step `k` (1 to 8) in `range`.
fn step_value((min, max): (f64, f64), k: u8) -> f64 {
    min + f64::from(k.saturating_sub(1)) * (max - min) / 7.0
}

/// Applies `new` (the two percentages a segment gets from its current ones) to every segment `t`
/// names, as one undo step. Returns the result with the count.
fn change(s: &mut Session, p: &Params, label: &str, t: &Targets, new: impl Fn(f64, f64) -> (f64, f64)) -> Result<Value> {
    let step = grid(s.font()?);
    let count = s.edit(label, |font| {
        t.edit_layer(font, |layer| {
            let list = named(layer.parts(t.side), t);
            if list.is_empty() {
                return Err(p.bad(nothing_named(layer.parts(t.side), t)));
            }
            let mut parts = layer.parts_mut(t.side);
            for named in list.chunk_by(|a, b| a.shape == b.shape) {
                let Some(path) = named.first().and_then(|n| parts.path_mut(n.shape)) else { continue };
                let wanted: Vec<(&Named, (f64, f64))> = named
                    .iter()
                    .map(|n| {
                        let (a, b) = n.frame.percents();
                        (n, new(a, b))
                    })
                    .collect();
                let handles = handles_for(path, |path| {
                    let of = |(n, (a, b)): &(&Named, (f64, f64))| {
                        let (h1, h2) = frame(path, n.start, n.handles, n.end)?.handles(percent_value(*a), percent_value(*b));
                        Some([(n.handles.0, h1), (n.handles.1, h2)])
                    };
                    wanted.iter().filter_map(of).flatten().collect()
                });
                for (i, to) in handles {
                    set(path, i, round_point(to, step));
                }
            }
            Ok(list.len())
        })
    })?;
    Ok(json!({ "segments": count, "selection": t.to_json() }))
}

fn set(path: &mut Path, i: usize, p: Point) {
    if let Some(n) = path.nodes.get_mut(i) {
        (n.x, n.y) = (p.x, p.y);
    }
}

fn targets(p: &Params) -> Result<Targets> {
    let t = Targets::parse(p)?;
    if t.points.is_empty() && t.segments.is_empty() {
        return Err(p.bad("give the curve segments: `points` (their handles or both end nodes) or `segments`"));
    }
    Ok(t)
}

fn with_percent(mut v: Value, percent: f64) -> Value {
    if let Some(o) = v.as_object_mut() {
        o.insert("percent".into(), json!(percent));
    }
    v
}

fn apply_step(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("fitCurve.applyStep", v)?;
    let k = p.opt_int("step", 1, 8)?.ok_or_else(|| p.bad("`step` is required"))?;
    let k = u8::try_from(k).map_err(|_| p.bad("`step` must be 1 to 8"))?;
    let t = targets(&p)?;
    let value = step_value(range(&p, s.font()?)?, k);
    let out = change(s, &p, "Fit Curve", &t, |_, _| (value, value))?;
    Ok(with_percent(out, value))
}

fn set_handle_length(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("fitCurve.setHandleLength", v)?;
    let value = percent_value(p.f64("percent")?);
    let (first, second) = match p.opt_str("handle")? {
        None => (true, true),
        Some("first") => (true, false),
        Some("second") => (false, true),
        Some(_) => return Err(p.bad("`handle` must be \"first\" or \"second\"")),
    };
    let t = targets(&p)?;
    let out = change(s, &p, "Set Handle Length", &t, |a, b| (if first { value } else { a }, if second { value } else { b }))?;
    Ok(with_percent(out, value))
}

fn increase(s: &mut Session, v: &Value) -> Result<Value> {
    shift_step(s, v, "fitCurve.increase", true)
}

fn decrease(s: &mut Session, v: &Value) -> Result<Value> {
    shift_step(s, v, "fitCurve.decrease", false)
}

fn shift_step(s: &mut Session, v: &Value, command: &'static str, up: bool) -> Result<Value> {
    let p = Params::new(command, v)?;
    let t = targets(&p)?;
    let r = range(&p, s.font()?)?;
    let steps: Vec<f64> = (1..=8).map(|k| step_value(r, k)).collect();
    let next = |a: f64, b: f64| {
        let mean = (a + b) / 2.0;
        let to = if up {
            steps.iter().copied().find(|v| *v > mean + STEP_TOLERANCE).unwrap_or(mean.max(r.1))
        } else {
            steps.iter().rev().copied().find(|v| *v < mean - STEP_TOLERANCE).unwrap_or(mean.min(r.0))
        };
        (to, to)
    };
    change(s, &p, if up { "Increase Handle Length" } else { "Decrease Handle Length" }, &t, next)
}

fn balance(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("fitCurve.balanceHandles", v)?;
    let t = targets(&p)?;
    change(s, &p, "Balance Handles", &t, |a, b| ((a + b) / 2.0, (a + b) / 2.0))
}

fn get_handle_length(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("fitCurve.getHandleLength", v)?;
    let t = targets(&p)?;
    let r = t.resolve(s.font()?)?;
    let list = named(r.parts, &t);
    if list.is_empty() {
        return Err(p.bad(nothing_named(r.parts, &t)));
    }
    let mut sum = 0.0;
    let segments: Vec<Value> = list
        .iter()
        .map(|n| {
            let (a, b) = n.frame.percents();
            sum += a + b;
            json!({"segment": [n.shape, n.end], "percents": [a, b]})
        })
        .collect();
    let mean = sum / (2.0 * list.len() as f64);
    Ok(json!({ "segments": segments, "percent": mean }))
}
