//! Part of `cmd::filter`: what more than one area uses of it.

use glyphcraft_model::{Path, Shape};
use glyphcraft_pathops::Contour;
use glyphcraft_pathops::filters::{self, Args, Filter, FilterString, Input, Value as Arg};
use serde_json::{Map, Value, json};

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

/// Whether the filter string `text` runs Offset Curve.
pub(crate) fn is_offset_curve(text: &str) -> bool {
    let entry = parse_filter_string(text).ok().and_then(|fs| find(&fs.name));
    matches!(entry, Some(Entry::Contour(f)) if f.id() == "filter.offsetCurve")
}

/// [`run_filter_string`] of an Offset Curve string with Keep Compatible on, for which the export
/// string has no slot.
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
