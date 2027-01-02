//! Queries for what the Info box and the Smart Component controls show: `component.describe` (the component part),
//! `corner.describe` (the corner, cap, segment component and brush parts) and `smart.describe` (property rows, smart
//! handles and the Width and Height sizes the bounding box knobs set). The data comes from
//! `glyphcraft_components::describe`; the window builds its boxes from the same functions.

use std::collections::BTreeSet;

use glyphcraft_components::describe::{self, SmartModel};
use glyphcraft_geom::Several;
use glyphcraft_model::{LayerSide, MAX_LAYER_HINTS, Shape, attach, kept_outline};
use serde_json::{Value, json};

use super::*;
use crate::params::{Params, TargetKind, Targets};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "component.describe",
            "Describe Components",
            [],
            None,
            "{glyph: name, layer?: id, shapes?: [indices] (default: every shape of the layer; shapes that are not components are skipped), side?: \"foreground\" | \"background\"} the component part of the Info box for the listed components of the foreground: a field holds the value they all share and is null where they differ; `ranges` has the smallest and the largest of the numbers that differ → {glyph, layer, component: null (no component listed) | {glyph, layer, components: [indices], base, x, y, scaleX, scaleY (percent), slant, rotation (degrees; null also for a matrix with slant), xFree, yFree (X, Y can be edited on at least one: not when aligned automatically, only Y when aligned horizontally, neither when locked), editable (scale, slant and rotation on at least one), smart: [indices of components of smart glyphs], anchors: [names all of them can attach to], anchor, scaleStrokes (percent; how much of the scale strokes take), ranges: {x|y|scaleX|scaleY|slant|rotation|scaleStrokes: {least, most, none?: true (some have no number)}}}}",
            has_doc,
            describe_components
        )
        .targets(&[TargetKind::Layer, TargetKind::Shapes]),
        cmd!(
            query "corner.describe",
            "Describe Corner, Cap and Segment Components",
            [],
            None,
            "{glyph: name, layer?: id, hints?: [hint indices], points?: [[shape, node]]} the corner, cap, segment component and brush parts of the Info box: for each kind, the listed hints of that kind, else those on the listed nodes (a cap on either of its two nodes, a segment component or brush whose segment ends at the node); with neither list, every attachment of the foreground. A field holds the value they all share and is null where they differ; `ranges` has the smallest and the largest of the numbers that differ → {glyph, layer, corner: null | {glyph, layer, corners: [hint indices], name, scale: [x, y] (percent), mode: \"left\" | \"both\" | \"right\" | \"none\" | null, exists (every glyph exists), ranges: {scaleX|scaleY: {least, most}}}, cap: null | {glyph, layer, caps, name, scale, mode, fit, exists, place (units out of the stem, negative into it), ranges: {scaleX|scaleY|place: {least, most}}}, segment: null | {glyph, layer, hints, name, exists, brush: false}, brush: null | {glyph, layer, hints, name, exists, brush: true, repeat: bool (false: stretched over its segment), copies (null when stretched), ranges: {copies: {least, most, none?: true (some have no number)}}}}",
            has_doc,
            describe_attachments
        )
        .targets(&[TargetKind::Layer, TargetKind::Points]),
        cmd!(
            query "smart.describe",
            "Describe Smart Components",
            [],
            None,
            "{glyph: name, layer?: id, side?: \"foreground\" | \"background\", shapes?: [indices] (default: every shape of the side)} the Smart Component controls for the listed smart components: one row per property, by name in order of first appearance, with the value they share (null where they differ); the smart handles (foreground only, at most 64 components, none on a locked component; a property has one when the anchor of its exact name moves between the range's ends); and, when `shapes` names exactly one smart component of the foreground, the Width and Height properties with the component's extent at each end → {glyph, layer, background, components: [indices], rows: [{name, min, max, toggle, value, range? ({least, most}, where the values differ), components}], handles: [{shape, property, at: {x, y}, atMin, atMax, min, max}], sizes: [{shape, width: null | {property, min, max, sizeAtMin, sizeAtMax}, height}]}",
            has_doc,
            describe_smart
        )
        .targets(&[TargetKind::Layer, TargetKind::Shapes]),
    ]
}

/// The targets of a describe query: one layer, with only the lists in `allowed`.
fn parse_targets(p: &Params, foreground_only: bool, points: bool) -> Result<Targets> {
    let t = Targets::parse(p)?;
    if foreground_only && t.side != LayerSide::Foreground {
        return Err(p.bad("components and attachments are edited on the foreground only"));
    }
    let shapes_wanted = !points;
    let others = !(t.segments.is_empty() && t.anchors.is_empty() && t.guides.is_empty() && t.annotations.is_empty())
        || (points && !t.shapes.is_empty())
        || (shapes_wanted && !t.points.is_empty());
    if others {
        let lists = if points { "`hints` and `points`" } else { "`shapes`" };
        return Err(p.bad(format!("takes only {lists} as target lists")));
    }
    Ok(t)
}

/// `hints`: hint indices of the layer, each of which resolves.
fn hint_list(p: &Params, count: usize) -> Result<Option<Vec<usize>>> {
    let Some(list) = p.opt_array("hints")? else { return Ok(None) };
    if list.len() > MAX_LAYER_HINTS {
        return Err(p.bad(format!("`hints` names {} hints; a layer holds at most {MAX_LAYER_HINTS}", list.len())));
    }
    let mut out = Vec::with_capacity(list.len());
    for v in list {
        let i = v.as_u64().and_then(|i| usize::try_from(i).ok()).ok_or_else(|| p.bad(format!("`hints` must hold hint indices, found {v}")))?;
        if i >= count {
            return Err(p.bad(format!(
                "`hints`: {i} does not resolve: the layer has {count} {hints}",
                hints = glyphcraft_model::noun(count, "hint", "hints")
            )));
        }
        if !out.contains(&i) {
            out.push(i);
        }
    }
    Ok(Some(out))
}

fn to_json<T: serde::Serialize>(p: &Params, v: Option<T>) -> Result<Value> {
    match v {
        Some(v) => serde_json::to_value(v).map_err(|e| p.bad(format!("the result could not be written: {e}"))),
        None => Ok(Value::Null),
    }
}

fn describe_components(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("component.describe", v)?;
    let t = parse_targets(&p, false, false)?;
    let data = s.glyph_data().ok();
    let font = s.font()?;
    let r = t.resolve(font)?;
    let seen = crate::params::on_side(r.layer, t.side);
    let layer = &*seen;
    let mut shapes: Vec<usize> = if t.shapes.is_empty() { (0..layer.shapes.len()).collect() } else { t.shapes.clone() };
    shapes.sort_unstable();
    shapes.dedup();
    let mut b = to_json(&p, describe::component_box(font, data.as_deref(), &r.glyph.name, layer, &shapes))?;
    if let Some(fields) = b.as_object_mut() {
        let chosen = || shapes.iter().filter_map(|i| if let Some(Shape::Component(c)) = layer.shapes.get(*i) { Some(c) } else { None });
        let mut shares = chosen().map(|c| super::component::shown_share(font, c));
        let first = shares.next();
        fields.insert("scaleStrokes".into(), json!(first.filter(|first| shares.all(|share| share == *first))));
        add_range(fields, "scaleStrokes", chosen().map(|c| Some(super::component::shown_share(font, c))));
        fields.insert("scaleStrokesStated".into(), json!(chosen().any(|c| c.stated_scale_strokes().is_some())));
        // Where a drawing would cross itself, its strokes follow the scale by more than stated: the largest such share.
        let got = chosen().filter_map(|c| kept_outline::share_got(font, c, &r.layer.master)).reduce(f64::max);
        fields.insert("scaleStrokesGot".into(), json!(got.map(f64::round)));
    }
    Ok(json!({"glyph": r.glyph.name, "layer": r.layer.id, "component": b}))
}

/// The ranges of an answer by the names of their fields; a field whose numbers don't differ has none.
pub(super) fn told_ranges<const N: usize>(ranges: [(&str, Option<Several>); N]) -> Value {
    ranges.into_iter().filter_map(|(name, range)| Some((name.to_owned(), json!(range?)))).collect::<serde_json::Map<_, _>>().into()
}

/// Adds the range of one more field to an answer that has some.
fn add_range(fields: &mut serde_json::Map<String, Value>, name: &str, numbers: impl Iterator<Item = Option<f64>>) {
    if let (Some(range), Some(ranges)) = (Several::differing(numbers), fields.entry("ranges").or_insert_with(|| json!({})).as_object_mut()) {
        ranges.insert(name.into(), json!(range));
    }
}

/// What `read` gives for every one of `list`; `None` where they differ.
fn shared<T: PartialEq>(list: &[usize], read: impl Fn(usize) -> Option<T>) -> Option<T> {
    let mut values = list.iter().map(|&i| read(i));
    let first = values.next()??;
    values.all(|v| v.as_ref() == Some(&first)).then_some(first)
}

fn describe_attachments(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("corner.describe", v)?;
    let t = parse_targets(&p, true, true)?;
    let font = s.font()?;
    let r = t.resolve(font)?;
    let count = r.layer.info.hints.len();
    let given = hint_list(&p, count)?;
    let hints: Vec<usize> = match given {
        Some(list) => list,
        None if t.points.is_empty() => (0..count).collect(),
        None => Vec::new(),
    };
    let (glyph, layer, points) = (&r.glyph.name, r.layer, &t.points);
    let cap = describe::cap_box(font, glyph, layer, &hints, points);
    let place_of = |i: usize| Some(attach::cap_hint(layer.info.hints.get(i)?).ok()??.place);
    let caps = cap.as_ref().map(|b| b.caps.clone()).unwrap_or_default();
    let place = shared(&caps, place_of);
    let mut cap = to_json(&p, cap)?;
    if let Some(fields) = cap.as_object_mut() {
        add_range(fields, "place", caps.iter().map(|i| place_of(*i)));
        fields.insert("place".into(), json!(place));
    }
    let brush = describe::segment_box(font, glyph, layer, &hints, points, true);
    let read = |i: usize| Some(attach::segment_hint(layer.info.hints.get(i)?).ok()??.copies);
    let copies = brush.as_ref().and_then(|b| shared(&b.hints, read)).flatten();
    let repeat = brush.as_ref().and_then(|b| shared(&b.hints, |i| Some(read(i)?.is_some())));
    let brushes = brush.as_ref().map(|b| b.hints.clone()).unwrap_or_default();
    let mut brush = to_json(&p, brush)?;
    if let Some(fields) = brush.as_object_mut() {
        fields.insert("repeat".into(), json!(repeat));
        fields.insert("copies".into(), json!(copies));
        add_range(fields, "copies", brushes.iter().map(|i| read(*i).flatten().map(|copies| copies as f64)));
    }
    Ok(json!({
        "glyph": glyph,
        "layer": layer.id,
        "corner": to_json(&p, describe::corner_box(font, glyph, layer, &hints, points))?,
        "cap": cap,
        "segment": to_json(&p, describe::segment_box(font, glyph, layer, &hints, points, false))?,
        "brush": brush,
    }))
}

fn describe_smart(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("smart.describe", v)?;
    let t = parse_targets(&p, false, false)?;
    let font = s.font()?;
    let r = t.resolve(font)?;
    let shapes: Vec<usize> = if t.shapes.is_empty() { (0..r.parts.shapes.len()).collect() } else { t.shapes.clone() };
    let model = describe::smart_model(font, &r.glyph.name, r.layer, t.side, &shapes).unwrap_or_else(|| SmartModel {
        glyph: r.glyph.name.clone(),
        layer: r.layer.id.clone(),
        background: !t.side.is_outline(),
        ..SmartModel::default()
    });
    let (handles, sizes) = if t.side == LayerSide::Foreground {
        let picked: BTreeSet<usize> = model.components.iter().copied().collect();
        // As on the canvas, the box knobs set sizes only while one component is the whole target.
        let sizes = if t.shapes.len() == 1 { describe::smart_sizes(font, r.layer, &picked) } else { Vec::new() };
        (describe::smart_handles(font, r.layer, &picked), sizes)
    } else {
        (Vec::new(), Vec::new())
    };
    let mut out = to_json(&p, Some(model))?;
    if let Some(o) = out.as_object_mut() {
        o.insert("handles".into(), to_json(&p, Some(handles))?);
        o.insert("sizes".into(), to_json(&p, Some(sizes))?);
    }
    Ok(out)
}
