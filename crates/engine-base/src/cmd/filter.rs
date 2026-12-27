//! Part of `cmd::filter`: what more than one area uses of it.

use std::collections::{BTreeSet, HashMap};

use glyphcraft_model::{Layer, Shape};
use glyphcraft_pathops::filters::round_corners::corners_to_round;
use glyphcraft_pathops::filters::{self, Args, Filter, FilterString, Input, Value as Arg};
use serde_json::{Map, Value, json};

use super::keep_marks::settled_shapes;
use super::match_masters::compatible;
use super::*;
use crate::EngineError;
use crate::params::Params;

/// Filters that are commands of their own: export name, command, label, menu.
pub const COMMAND_FILTERS: [(&str, &str, &str, &[&str]); 3] = [
    ("Transformations", "path.transformations", "Transformations", &[]),
    ("AddExtremes", "path.addExtremes", "Add Extremes", &["Path"]),
    ("RemoveOverlap", "path.removeOverlap", "Remove Overlap", &["Path"]),
];

/// A JSON parameter as a filter argument.
pub fn input<'a>(p: &Params, key: &str, v: &'a Value) -> Result<Input<'a>> {
    match v {
        Value::Bool(b) => Ok(Input::Bool(*b)),
        Value::Number(n) => n.as_f64().map(Input::Number).ok_or_else(|| p.bad(format!("`{key}` is not a number a filter can take"))),
        Value::String(t) => Ok(Input::Text(t)),
        other => Err(p.bad(format!("`{key}` must be a number, a bool or a word, got {}", crate::params::kind(other)))),
    }
}

// ── filter.apply ────────────────────────────────────────────────────────────────────────────────

/// A filter in the registry.
#[derive(Clone, Copy)]
pub enum Entry {
    Contour(&'static dyn Filter),
    /// A Path menu command: export name, command id.
    Command(&'static str, &'static str),
}

/// The filter named `name` (export name, ASCII case ignored, or command id).
pub fn find(name: &str) -> Option<Entry> {
    if let Some(f) = filters::find(name) {
        return Some(Entry::Contour(f));
    }
    COMMAND_FILTERS
        .iter()
        .find(|(n, id, ..)| (n.eq_ignore_ascii_case(name) || *id == name) && super::registry::find(id).is_some())
        .map(|(n, id, ..)| Entry::Command(n, id))
}

pub fn names() -> Vec<&'static str> {
    let mut out: Vec<&str> = filters::registry().iter().map(|f| f.name()).collect();
    out.extend(COMMAND_FILTERS.iter().filter(|(_, id, ..)| super::registry::find(id).is_some()).map(|(n, ..)| *n));
    out
}

/// Reads an export-filter string (`Name; item; …; include: a b`). Export (M7) and
/// `filter.apply` share it.
pub fn parse_filter_string(text: &str) -> std::result::Result<FilterString, String> {
    let fs = FilterString::parse(text)?;
    match find(&fs.name) {
        None => Err(format!("unknown filter `{}`; the filters are {}", fs.name, names().join(", "))),
        Some(Entry::Contour(f)) if !f.has_string_form() => Err(no_string_form(f)),
        Some(_) => Ok(fs),
    }
}

pub fn no_string_form(f: &dyn Filter) -> String {
    format!("{} has no export string form; run {} or give `args` as an object of its parameters", f.name(), f.id())
}

/// Runs the filter string `text` on every glyph it includes, on the layers `layers` names (the
/// first master's when empty), as one command: what export does with a `Filter` custom parameter.
pub fn run_filter_string(s: &mut Session, text: &str, layers: &[String]) -> Result<Value> {
    let mut params = json!({"string": text});
    if !layers.is_empty()
        && let Some(o) = params.as_object_mut()
    {
        o.insert("layers".into(), json!(layers));
    }
    s.execute("filter.apply", &params)
}

/// The filters with a parameter that keeps the masters alike, for which the export string has no slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Alike {
    OffsetCurve,
    RoundCorners,
}

/// Which of them the filter string `text` runs.
pub(crate) fn alike(text: &str) -> Option<Alike> {
    let Entry::Contour(f) = find(&parse_filter_string(text).ok()?.name)? else { return None };
    match f.id() {
        "filter.offsetCurve" => Some(Alike::OffsetCurve),
        "filter.roundCorners" => Some(Alike::RoundCorners),
        _ => None,
    }
}

/// Nodes by their (shape, node) address.
pub type Places = Vec<(usize, usize)>;

/// The corners Round Corners with `compatible` rounds in each of `layers`, which are layers of one glyph: those that a layer
/// would round by itself, with `inner` also those that point inward, and the nodes that answer to them in every layer built the
/// same way. One list for each layer.
pub fn corners_alike(layers: &[&Layer], inner: bool) -> Vec<Places> {
    // The layers built the same way: the first of them, and each corner as (path, place from the start node).
    let mut sets: Vec<(&Layer, BTreeSet<(usize, usize)>)> = Vec::new();
    let mut set_of = Vec::with_capacity(layers.len());
    for layer in layers {
        let own = own_corners(layer, inner);
        match sets.iter_mut().position(|(first, _)| compatible(first, layer)) {
            Some(at) => {
                if let Some((_, corners)) = sets.get_mut(at) {
                    corners.extend(own);
                }
                set_of.push(at);
            }
            None => {
                set_of.push(sets.len());
                sets.push((layer, own.into_iter().collect()));
            }
        }
    }
    let places = |(layer, at): (&&Layer, usize)| -> Places {
        let paths: Vec<_> = paths(&layer.shapes).collect();
        let corners = sets.get(at).into_iter().flat_map(|(_, corners)| corners);
        let place = |&(path, nth): &(usize, usize)| {
            let (shape, path) = paths.get(path)?;
            Some((*shape, (path.start() + nth).checked_rem(path.nodes.len())?))
        };
        corners.filter_map(place).collect()
    };
    layers.iter().zip(set_of).map(places).collect()
}

fn paths(shapes: &[Shape]) -> impl Iterator<Item = (usize, &glyphcraft_model::Path)> {
    shapes.iter().enumerate().filter_map(|(at, shape)| match shape {
        Shape::Path(path) => Some((at, path)),
        _ => None,
    })
}

/// The corners of `layer` that Round Corners rounds without a selection, with `inner` every corner, as (path, place from the start
/// node). None in a drawing it can't read, which the filter itself reports. A locked path has none.
fn own_corners(layer: &Layer, inner: bool) -> Places {
    let shapes = settled_shapes(&layer.shapes);
    let open: Vec<_> = paths(&shapes).enumerate().filter(|(_, (_, path))| !path.info.locked).map(|(at, (_, path))| (at, path)).collect();
    let contours: Vec<_> = open.iter().map(|(_, path)| super::detect::contour(path)).collect();
    let all = |(at, contour): (usize, &glyphcraft_pathops::Contour)| (0..contour.nodes.len()).map(|node| (at, node)).collect::<Vec<_>>();
    let selection: Places = if inner { contours.iter().enumerate().flat_map(all).collect() } else { Vec::new() };
    let corners = corners_to_round(&contours, &selection).unwrap_or_default();
    let place = |(contour, node): (usize, usize)| {
        let (at, path) = open.get(contour)?;
        let len = path.nodes.len();
        Some((*at, (node + len).checked_sub(path.start())?.checked_rem(len)?))
    };
    corners.into_iter().filter_map(place).collect()
}

/// [`run_filter_string`] of a string that rounds corners, with `compatible`, on the master `layer` of the glyphs in `corners`: each
/// has the nodes to round there.
pub(crate) fn run_round_compatible(s: &mut Session, text: &str, layer: &str, corners: &HashMap<String, Places>) -> Result<()> {
    let bad = |message: String| EngineError::BadParams { command: "filter.apply".into(), message };
    let fs = parse_filter_string(text).map_err(bad)?;
    let Some(Entry::Contour(f)) = find(&fs.name) else { return Ok(()) };
    let args = args_json(&f.read_items(&fs.items).map_err(bad)?);
    for (glyph, nodes) in corners.iter().filter(|(glyph, nodes)| !nodes.is_empty() && fs.includes(glyph)) {
        let mut params = args.clone();
        params.extend([
            ("compatible".into(), json!(true)),
            ("glyph".into(), json!(glyph)),
            ("layer".into(), json!(layer)),
            ("points".into(), json!(nodes)),
        ]);
        s.execute(f.id(), &Value::Object(params))?;
    }
    Ok(())
}

/// [`run_filter_string`] of an Offset Curve string with Keep Compatible on.
pub(crate) fn run_offset_compatible(s: &mut Session, text: &str, layers: &[String]) -> Result<Value> {
    let bad = |message: String| EngineError::BadParams { command: "filter.apply".into(), message };
    let fs = parse_filter_string(text).map_err(bad)?;
    let Some(Entry::Contour(f)) = find(&fs.name) else { return run_filter_string(s, text, layers) };
    let mut args = args_json(&f.read_items(&fs.items).map_err(bad)?);
    args.insert("keepCompatible".into(), json!(true));
    let mut params = json!({"filter": fs.name, "args": args});
    if let Some(o) = params.as_object_mut() {
        for (key, names) in [("layers", layers), ("include", fs.include.as_slice()), ("exclude", fs.exclude.as_slice())] {
            if !names.is_empty() {
                o.insert(key.into(), json!(names));
            }
        }
    }
    s.execute("filter.apply", &params)
}

pub fn args_json(args: &Args) -> Map<String, Value> {
    args.iter()
        .map(|(k, v)| {
            let v = match v {
                Arg::Number(n) => json!(n),
                Arg::Bool(b) => json!(b),
                Arg::Word(w) => json!(w),
                // Checked arguments never hold it.
                Arg::SameAs(_) => Value::Null,
            };
            (k.to_string(), v)
        })
        .collect()
}
