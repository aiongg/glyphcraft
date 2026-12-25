//! Edit › Copy Width / Sidebearings (`dialog.copyMetrics`): the selected glyphs, or the edited one, take the chosen
//! metrics of the glyph named in the dialog, in the chosen masters. Edit › Copy Component Transformation
//! (`dialog.copyComponentTransformation`): the ticked components of the edited layer take the position, scale, rotation
//! and slant of another. It opens on the first selected component as the source, and the other selected ones, or with
//! one selected all the others, ticked.
//!
//! Nothing runs until Copy, which is one undo step.

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{MAX_NAME_LEN, Shape};
use serde_json::{Map, Value, json};

use super::fields::{Field, Kind, MAX_CHOICES, Names};
use super::spec::{DialogSpec, Fields, Shaped};
use crate::app::GlyphCraftApp;
use crate::shell::masters;

pub const SPECS: &[DialogSpec] = &[
    DialogSpec::new(
        "dialog.copyMetrics",
        "Copy Width / Sidebearings",
        "edit.copyMetrics",
        Fields::Shaped(Shaped { fields: metric_fields, given: metric_given, params: metric_params, link: |_, _| {} }),
    )
    .run_on_ok()
    .buttons("Copy", "")
    .from_window(metric_window)
    .message("The selected glyphs take these values from another glyph."),
    DialogSpec::new(
        "dialog.copyComponentTransformation",
        "Copy Component Transformation",
        "component.copyTransformation",
        Fields::TargetedShaped(component_fields, component_params),
    )
    .run_on_ok()
    .buttons("Copy", "")
    .from_window(component_window)
    .message("The ticked components take the position, scale, rotation and slant of the first."),
];

/// The parameters of `edit.copyMetrics` the dialog reads; the selection's `glyphs` become `to`.
const METRIC_KEYS: [&str; 4] = ["from", "what", "to", "layers"];

/// The glyphs to change and the master shown.
fn metric_window(app: &GlyphCraftApp) -> Map<String, Value> {
    let mut out = Map::new();
    let Ok(font) = app.session.font() else { return out };
    if !app.targets_chosen() {
        return out;
    }
    let mut to: Vec<String> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for group in crate::app::targets::chosen_glyphs(font, &app.view) {
        to.extend(group.glyphs.into_iter().filter(|name| seen.insert(name.clone())));
    }
    if to.is_empty() {
        to.extend(masters::shown_glyph(font, &app.view).map(|g| g.name.clone()));
    }
    out.insert("to".into(), json!(to));
    if let Some(master) = masters::panel_master(font, &app.view) {
        out.insert("layers".into(), json!([master.id]));
    }
    out
}

fn metric_given(_: &Session, given: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    if given.get("to").and_then(Value::as_array).is_none_or(Vec::is_empty) {
        return Err("Copy Width / Sidebearings: select the glyphs to change first".into());
    }
    Ok(given.iter().filter(|(key, _)| METRIC_KEYS.contains(&key.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect())
}

fn metric_fields(session: &Session) -> Vec<Field> {
    let mut fields = vec![
        Field::text("from", "From Glyph", MAX_NAME_LEN, "The name of the glyph the values come from"),
        Field::multi(
            "what",
            "Copy",
            &[("width", "Width"), ("lsb", "Left Sidebearing"), ("rsb", "Right Sidebearing"), ("verticalAdvance", "Vertical Width")],
            &["width"],
            "The values to copy; the two sidebearings together decide the width",
        ),
    ];
    let masters: Vec<(&str, &str)> =
        session.font().map(|f| f.masters.iter().take(MAX_CHOICES).map(|m| (m.id.as_str(), m.name.as_str())).collect()).unwrap_or_default();
    if let [(first, _), _, ..] = masters.as_slice() {
        let layers = Field::multi("layers", "Masters", &masters, &[*first], "The masters to copy in, each from the same master of the other glyph");
        fields.push(layers.with_names(Names::CHOICES));
    }
    fields
}

fn metric_params(v: &Map<String, Value>) -> Map<String, Value> {
    let mut out = v.clone();
    if let Some(from) = v.get("from").and_then(Value::as_str) {
        out.insert("from".into(), json!(from.trim()));
    }
    out
}

/// The components of `glyph`'s layer `layer`: each one's shape index and base glyph.
fn components(session: &Session, glyph: &str, layer: Option<&str>) -> Vec<(usize, String)> {
    let Some(glyph) = session.font().ok().and_then(|f| f.glyph(glyph)) else { return Vec::new() };
    let layer = match layer {
        Some(id) => glyph.layers.iter().find(|l| l.id == id),
        None => glyph.layers.first(),
    };
    let shapes = layer.map(|l| l.shapes.iter().enumerate()).into_iter().flatten();
    shapes
        .filter_map(|(at, shape)| match shape {
            Shape::Component(c) => Some((at, c.glyph.clone())),
            _ => None,
        })
        .take(MAX_CHOICES)
        .collect()
}

/// How many components the layer the canvas shows has.
pub fn shown_components(app: &GlyphCraftApp) -> usize {
    let Ok(font) = app.session.font() else { return 0 };
    let layer = masters::panel_layer(font, &app.view);
    masters::shown_glyph(font, &app.view).map_or(0, |g| components(&app.session, &g.name, layer.map(|l| l.id.as_str())).len())
}

/// The selected components: the first is the source, the others take its transformation.
fn component_window(app: &GlyphCraftApp) -> Map<String, Value> {
    let mut out = Map::new();
    let Ok(font) = app.session.font() else { return out };
    let (Some(glyph), Some(layer)) = (masters::shown_glyph(font, &app.view), masters::panel_layer(font, &app.view)) else { return out };
    let all: Vec<String> = components(&app.session, &glyph.name, Some(&layer.id)).into_iter().map(|(at, _)| at.to_string()).collect();
    let selected: Vec<&String> = all.iter().filter(|at| app.view.selected().selection.shapes.iter().any(|s| s.to_string() == **at)).collect();
    if let Some((source, others)) = selected.split_first() {
        let onto: Vec<&String> = if others.is_empty() { all.iter().filter(|at| at != source).collect() } else { others.to_vec() };
        out.insert("component".into(), json!(source));
        out.insert("onto".into(), json!(onto));
    }
    out
}

fn component_fields(session: &mut Session, targets: &Map<String, Value>) -> Result<Vec<Field>, String> {
    let glyph = targets.get("glyph").and_then(Value::as_str).ok_or("Copy Component Transformation: edit a glyph first")?;
    let list = components(session, glyph, targets.get("layer").and_then(Value::as_str));
    let (Some((first, _)), true) = (list.first(), list.len() > 1) else {
        return Err(format!("Copy Component Transformation: `{glyph}` has fewer than two components in this layer"));
    };
    let words: Vec<String> = list.iter().map(|(at, _)| at.to_string()).collect();
    let labels: Vec<String> = list.iter().zip(1usize..).map(|((_, base), n)| format!("{n}. {base}")).collect();
    let others: Vec<&String> = words.iter().skip(1).collect();
    let choice = Field {
        kind: Kind::Choice { choices: words.clone(), labels: labels.clone() },
        default: json!(first.to_string()),
        names: Names::CHOICES,
        ..Field::choice("component", "From", &[], "", "The component whose transformation is copied")
    };
    let onto = Field {
        default: json!(others),
        names: Names::CHOICES,
        kind: Kind::Multi { choices: words, labels },
        ..Field::multi("onto", "Onto", &[], &[], "The components that take it; the source itself stays as it is")
    };
    Ok(vec![choice, onto])
}

fn component_params(v: &Map<String, Value>) -> Map<String, Value> {
    let index = |v: &Value| v.as_str().and_then(|s| s.parse::<usize>().ok());
    let source = v.get("component").and_then(index);
    let onto: Vec<usize> =
        v.get("onto").and_then(Value::as_array).map(|l| l.iter().filter_map(index).filter(|at| Some(*at) != source).collect()).unwrap_or_default();
    let mut out = Map::new();
    out.insert("component".into(), json!(source));
    out.insert("to".into(), json!([{"components": onto}]));
    out
}
