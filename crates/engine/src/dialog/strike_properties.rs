//! Strike Properties (row `dialog.strikeProperties`): the dialog over `bitmap.setStrikeProperties` that the Bitmap
//! Glyph Editor's Strike Properties button opens. Set Bitmap Width (row `dialog.bitmapWidth`): the dialog over
//! `bitmap.setPixels` with `advance` that the canvas menu's Set Width opens on its glyph and strike.
//!
//! Strike Properties edits one strike, named by the `strike` parameter (`{ppem, depth}`); without one it is the
//! font's first (a window gives the strike its Bitmap Glyph Editor shows). The fields open on that strike's name, size in points,
//! resolution, ascent, descent and file properties. The properties are a table, one row a property: its name, its value
//! and Remove; Add Property adds a row. A value is a whole number, or text: what reads as a whole number is one, and
//! quotes around a value make it text. The `properties` field holds the list as OK sends it, `[{name, value}]`. Nothing
//! changes while the dialog is open; OK runs the command once, one undo step, and a value the command refuses (a name
//! given twice) keeps the dialog open with the message.

use glyphcraft_model::Font;
use glyphcraft_model::strike::{BitmapStrike, MAX_STRIKE_COORDINATE, MAX_STRIKE_PROPERTIES, MAX_STRIKE_STRING, StrikeProperty, StrikeValue};
use serde_json::{Map, Value, json};

use super::fields::{Custom, Field};
use super::spec::{DialogSpec, Fields, Shaped};
use glyphcraft_engine_base::Session;

/// Longest strike name the field takes, in characters.
const MAX_NAME: usize = 1_024;
/// Highest resolution the fields take, in dots per inch.
const MAX_RESOLUTION: i64 = 100_000;

pub const SPECS: &[DialogSpec] = &[
    DialogSpec::new(
        "dialog.strikeProperties",
        "Strike Properties",
        "bitmap.setStrikeProperties",
        Fields::Shaped(Shaped { fields, given, params, link }),
    )
    .run_on_ok(),
    DialogSpec::new(
        "dialog.bitmapWidth",
        "Set Bitmap Width",
        "bitmap.setPixels",
        Fields::Shaped(Shaped { fields: width_fields, given: width_given, params: width_params, link }),
    )
    .run_on_ok(),
];

/// The property table.
pub const PROPERTIES_KIND: Custom = Custom { name: "strikeProperties", check };

fn fields(_: &Session) -> Vec<Field> {
    let c = f64::from(MAX_STRIKE_COORDINATE);
    let ci = i64::from(MAX_STRIKE_COORDINATE);
    vec![
        Field::text("name", "Name", MAX_NAME, "the strike's name, the font descriptor a BDF file starts with"),
        Field::number("pointSize", "Point Size", 0.0, c, 0.0, "the size in points the strike is drawn for"),
        Field::integer("resolutionX", "Horizontal Resolution", 0, MAX_RESOLUTION, 0, "dots per inch across"),
        Field::integer("resolutionY", "Vertical Resolution", 0, MAX_RESOLUTION, 0, "dots per inch up"),
        Field::integer("ascent", "Ascent", -ci, ci, 0, "pixels above the baseline"),
        Field::integer("descent", "Descent", -ci, ci, 0, "pixels below the baseline"),
        Field::custom(
            "properties",
            "Properties",
            PROPERTIES_KIND,
            Value::Null,
            json!([]),
            "the BDF properties: [{name, value (a whole number, or text)}]",
        ),
    ]
}

/// The fields of the strike `p` names, which passes through as the command's target.
fn given(session: &Session, p: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let font = session.font().map_err(|e| e.to_string())?;
    let strike = wanted_strike(font, p)?;
    let mut out = values(strike);
    out.insert("strike".into(), json!({"ppem": strike.ppem, "depth": strike.depth}));
    for (key, value) in p {
        if key != "strike" {
            out.insert(key.clone(), value.clone());
        }
    }
    Ok(out)
}

/// The strike `p` names: without a depth, the lowest depth of that size; without `strike`, the font's first.
fn wanted_strike<'f>(font: &'f Font, p: &Map<String, Value>) -> Result<&'f BitmapStrike, String> {
    let Some(wanted) = p.get("strike").filter(|v| !v.is_null()) else {
        return font.bitmap_strikes.first().ok_or_else(|| "the font has no bitmap strikes".to_string());
    };
    let ppem = wanted.get("ppem").and_then(Value::as_u64).and_then(|n| u16::try_from(n).ok()).ok_or("`strike.ppem` must be a whole number")?;
    let depth = wanted.get("depth").and_then(Value::as_u64).and_then(|d| u8::try_from(d).ok());
    font.bitmap_strikes
        .iter()
        .filter(|s| s.ppem == ppem && depth.is_none_or(|d| s.depth == d))
        .min_by_key(|s| s.depth)
        .ok_or_else(|| format!("the font has no strike of {ppem} {pixels}", pixels = glyphcraft_model::noun(ppem, "pixel", "pixels")))
}

/// The fields' values for `strike`.
fn values(strike: &BitmapStrike) -> Map<String, Value> {
    let mut out = Map::new();
    out.insert("name".into(), json!(strike.name));
    out.insert("pointSize".into(), json!(strike.point_size));
    let [rx, ry] = strike.resolution;
    out.insert("resolutionX".into(), json!(rx));
    out.insert("resolutionY".into(), json!(ry));
    out.insert("ascent".into(), json!(strike.ascent));
    out.insert("descent".into(), json!(strike.descent));
    out.insert("properties".into(), to_value(&strike.properties));
    out
}

fn params(v: &Map<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    for key in ["name", "pointSize", "ascent", "descent"] {
        if let Some(value) = v.get(key) {
            out.insert(key.into(), value.clone());
        }
    }
    let x = v.get("resolutionX").and_then(Value::as_i64).unwrap_or(0);
    let y = v.get("resolutionY").and_then(Value::as_i64).unwrap_or(0);
    out.insert("resolution".into(), json!([x, y]));
    let properties = v.get("properties").map(properties).and_then(Result::ok).unwrap_or_default();
    out.insert("properties".into(), to_value(&properties));
    out
}

/// The list a `properties` value holds.
fn properties(value: &Value) -> Result<Vec<StrikeProperty>, String> {
    let list = value.as_array().ok_or("the properties are not a list")?;
    if list.len() > MAX_STRIKE_PROPERTIES {
        return Err(format!("a strike has at most {MAX_STRIKE_PROPERTIES} properties"));
    }
    let one = |v: &Value| {
        let name = v.get("name").and_then(Value::as_str).ok_or("`name` must be text")?.to_string();
        let value = match v.get("value") {
            Some(Value::String(t)) if t.len() <= MAX_STRIKE_STRING => StrikeValue::Text(t.clone()),
            Some(Value::String(_)) => return Err("the value is too long"),
            Some(n) => StrikeValue::Integer(n.as_i64().ok_or("`value` must be text or a whole number")?),
            None => return Err("`value` is required"),
        };
        Ok(StrikeProperty { name, value })
    };
    list.iter().enumerate().map(|(i, v)| one(v).map_err(|e| format!("property {}: {e}", i + 1))).collect()
}

fn to_value(list: &[StrikeProperty]) -> Value {
    let one = |p: &StrikeProperty| match &p.value {
        StrikeValue::Integer(n) => json!({"name": p.name, "value": n}),
        StrikeValue::Text(t) => json!({"name": p.name, "value": t}),
    };
    Value::Array(list.iter().map(one).collect())
}

fn check(field: &Field, value: &Value) -> Result<Value, String> {
    properties(value).map(|list| to_value(&list)).map_err(|e| format!("`{}`: {e}", field.key))
}

/// A property's value as its cell shows it: text that reads as a whole number or stands in quotes gets quotes.
pub fn cell_text(value: &StrikeValue) -> String {
    match value {
        StrikeValue::Integer(n) => n.to_string(),
        StrikeValue::Text(t) if parse_cell(t) != StrikeValue::Text(t.clone()) => format!("\"{t}\""),
        StrikeValue::Text(t) => t.clone(),
    }
}

/// The value a cell's text stands for: a whole number, text in quotes, or the text itself.
pub fn parse_cell(text: &str) -> StrikeValue {
    let text = text.trim();
    match text.parse::<i64>() {
        Ok(n) => StrikeValue::Integer(n),
        Err(_) => StrikeValue::Text(text.strip_prefix('"').and_then(|r| r.strip_suffix('"')).unwrap_or(text).to_string()),
    }
}

/// One edit of the table, as a row's controls make it.
pub enum Edit {
    Name(usize, String),
    Value(usize, StrikeValue),
    Remove(usize),
    Add,
}

/// `list` after `edit`; Add names the new row `PROPERTY_n` with the first free `n`.
pub fn apply(mut list: Vec<StrikeProperty>, edit: Edit) -> Vec<StrikeProperty> {
    match edit {
        Edit::Name(i, name) => {
            if let Some(p) = list.get_mut(i) {
                p.name = name.trim().to_string();
            }
        }
        Edit::Value(i, value) => {
            if let Some(p) = list.get_mut(i) {
                p.value = value;
            }
        }
        Edit::Remove(i) => {
            if i < list.len() {
                list.remove(i);
            }
        }
        Edit::Add => {
            // One of these names is free: there are more of them than properties.
            let free = (1..=list.len().saturating_add(1)).map(|n| format!("PROPERTY_{n}")).find(|n| !list.iter().any(|p| p.name == *n));
            if let Some(name) = free.filter(|_| list.len() < MAX_STRIKE_PROPERTIES) {
                list.push(StrikeProperty { name, value: StrikeValue::Text(String::new()) });
            }
        }
    }
    list
}

fn width_fields(_: &Session) -> Vec<Field> {
    let c = i64::from(MAX_STRIKE_COORDINATE);
    vec![Field::integer("advance", "Width", -c, c, 0, "the bitmap's advance in pixels")]
}

/// The advance the glyph's bitmap has in the strike; the glyph and the strike pass through as the command's targets.
fn width_given(session: &Session, p: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let font = session.font().map_err(|e| e.to_string())?;
    let name = p.get("glyph").and_then(Value::as_str).ok_or("`glyph` is required")?;
    let strike = wanted_strike(font, p)?;
    let mut out = Map::new();
    if let Some(bitmap) = strike.glyph(name) {
        out.insert("advance".into(), json!(bitmap.advance));
    }
    out.extend(p.clone());
    out.insert("strike".into(), json!({"ppem": strike.ppem, "depth": strike.depth}));
    Ok(out)
}

fn width_params(v: &Map<String, Value>) -> Map<String, Value> {
    v.get("advance").map(|a| Map::from_iter([("advance".to_string(), a.clone())])).unwrap_or_default()
}

fn link(_: &mut Map<String, Value>, _: &str) {}
