//! Overlay Fonts (row `dialog.overlayFonts`): the sources `font.overlayFonts` stacks, bottom first, and the output.
//!
//! `layers` is a `custom` field of kind `overlaySources`: a list of 1 to `maxRows` rows shaped as `row` in the field's
//! description says, which is what `font.overlayFonts` takes. It opens with one row per open document
//! (`font.overlayDefaults`). `glyphs` names the glyphs a preview draws (`font.overlayPreview` with the values of
//! `layers` and `glyphs`); the command is not sent it.

use glyphcraft_fontinfo::MAX_MASTERS;
use glyphcraft_model::{MAX_COORDINATE, MAX_NAME_LEN};
use serde_json::{Map, Value, json};

use super::common::parse_hex;
use super::fields::{Custom, Field, MAX_PATH_TEXT};
use super::spec::{DialogSpec, Fields, Made};
use glyphcraft_engine_base::Session;

/// Largest scale of a source, as `font.overlayFonts` takes it.
const MAX_SCALE: f64 = 100.0;
/// Most glyphs the preview field names.
const MAX_GLYPHS: usize = 1_000;

pub const SPECS: &[DialogSpec] =
    &[DialogSpec::new("dialog.overlayFonts", "Overlay Fonts", "font.overlayFonts", Fields::Made(fields, params)).run_on_ok().buttons("Overlay", "")];

const SOURCES: Custom = Custom { name: "overlaySources", check: sources };
const NAMES: Custom = Custom { name: "glyphNames", check: names };

fn fields(session: &mut Session, _: &Map<String, Value>) -> Result<Made, String> {
    let defaults = session.query("font.overlayDefaults", &json!({})).map_err(|e| e.to_string())?;
    let row = json!({
        "font": "an open document: its position, title, path or reference (required)",
        "master": "id, name or index (default: the first master)",
        "color": "#RRGGBB or #RRGGBBAA (default: opaque black)",
        "opacity": "0 to 1 (default 1)",
        "offset": "[x, y] (default [0, 0])",
        "scale": "above 0, at most 100 (default 1)",
    });
    let list = |key: &str| defaults.get(key).cloned().unwrap_or_else(|| json!([]));
    Ok(Made {
        fields: vec![
            Field::custom("layers", "Sources", SOURCES, json!({"row": row, "maxRows": MAX_MASTERS}), list("layers"), "Bottom source first"),
            Field::choice(
                "output",
                "Output",
                &[("colorLayers", "Color Layers"), ("masters", "Masters")],
                "colorLayers",
                "One color-layered master, or one master per source",
            ),
            Field::custom("glyphs", "Preview Glyphs", NAMES, Value::Null, list("glyphs"), "Glyph names the preview draws"),
        ],
        ..Made::default()
    })
}

fn params(values: &Map<String, Value>) -> Map<String, Value> {
    values.iter().filter(|(k, _)| k.as_str() != "glyphs").map(|(k, v)| (k.clone(), v.clone())).collect()
}

/// Glyph names as a list, from a list or from text separated by spaces.
fn names(field: &Field, value: &Value) -> Result<Value, String> {
    let bad = || format!("`{}` must name at most {MAX_GLYPHS} glyphs", field.key);
    let names: Vec<&str> = match value {
        Value::String(text) if text.len() <= MAX_GLYPHS * (MAX_NAME_LEN + 1) => text.split_whitespace().collect(),
        Value::Array(list) if list.len() <= MAX_GLYPHS => list.iter().map(|v| v.as_str().ok_or_else(bad)).collect::<Result<_, _>>()?,
        _ => return Err(bad()),
    };
    if names.len() > MAX_GLYPHS || names.iter().any(|n| n.len() > MAX_NAME_LEN) {
        return Err(bad());
    }
    Ok(json!(names))
}

fn sources(field: &Field, value: &Value) -> Result<Value, String> {
    let key = &field.key;
    let list = value
        .as_array()
        .filter(|l| !l.is_empty() && l.len() <= MAX_MASTERS)
        .ok_or_else(|| format!("`{key}` must list 1 to {MAX_MASTERS} sources"))?;
    let rows: Vec<Value> = list.iter().enumerate().map(|(i, row)| source(row).map_err(|e| format!("`{key}[{i}]`{e}"))).collect::<Result<_, _>>()?;
    Ok(Value::Array(rows))
}

/// One source row with its nulls left out, or what is wrong with it, to follow the row's name.
fn source(row: &Value) -> Result<Value, String> {
    let row = row.as_object().ok_or(" must be an object {font, master?, color?, opacity?, offset?, scale?}")?;
    let mut out = Map::new();
    for (key, value) in row.iter().filter(|(_, v)| !v.is_null()) {
        let number = || value.as_f64().filter(|n| n.is_finite());
        let text = || value.as_str().filter(|s| !s.is_empty() && s.len() <= MAX_PATH_TEXT);
        let fits = match key.as_str() {
            "font" | "master" => value.as_u64().is_some() || text().is_some(),
            "color" => value.as_str().and_then(parse_hex).is_some(),
            "opacity" => number().is_some_and(|n| (0.0..=1.0).contains(&n)),
            "scale" => number().is_some_and(|n| n > 0.0 && n <= MAX_SCALE),
            "offset" => value
                .as_array()
                .is_some_and(|xy| xy.len() == 2 && xy.iter().all(|c| c.as_f64().is_some_and(|c| c.is_finite() && c.abs() <= MAX_COORDINATE))),
            _ => return Err(" takes font, master, color, opacity, offset and scale only".into()),
        };
        if !fits {
            return Err(format!(".{key} does not fit"));
        }
        out.insert(key.clone(), value.clone());
    }
    if !out.contains_key("font") {
        return Err(".font is required".into());
    }
    Ok(Value::Object(out))
}
