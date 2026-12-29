//! The numbers of the reference app's Dimensions: what a designer notes per master (stems, bowls…). Nothing
//! else reads them (`dimensions.noEffectOnFont`). They live in the font's user data under the key
//! the reference's files use, as one dictionary of field key → number per master id. They are the targets of the
//! cuts that have a field ([`super::dimension_cuts`]).

use std::sync::Arc;

use glyphcraft_model::plist::{Dict, Number, Str, Value as PValue};
use glyphcraft_model::{Font, MAX_COORDINATE, MAX_NAME_LEN, shown_metrics};
use serde_json::{Map, Value, json};

use super::common::master_metrics;
use super::*;
use crate::params::Params;

/// The font user-data key that holds the values, as `.glyphs` files store them.
pub(super) const KEY: &str = "GSDimensionPlugin.Dimensions";

/// The fields the Dimensions section shows per script. The reference does not document them;
/// these are the keys found in the corpus files.
const FIELDS: &[(&str, &[&str])] = &[("latin", &["HH", "HV", "OH", "OV", "nV", "nd", "oH", "oV", "tH"]), ("arabic", &["arAlef", "arBar"])];

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "dimensions.setValue",
            "Set Dimension",
            [],
            None,
            "{master?: id (default: the first master), key: string (a field key such as \"nV\"), value?: number (absent or null clears the field)} note one measurement in a master's Dimensions; the numbers change nothing else in the font → {master, key, value}",
            has_doc,
            set_value
        ),
        cmd!(
            "dimensions.fillFromDrawings",
            "Fill Dimensions from the Drawings",
            [],
            None,
            "{master?: id (default: the first master)} measure H, O, n and o of a master and note the stroke thicknesses in its Dimensions (HV, HH, OV, OH, nV, oV, oH); the other fields stay → {master, values: {key: number}, missing: [keys that could not be measured]}",
            has_doc,
            fill_from_drawings
        ),
        cmd!(
            query "dimensions.getValues",
            "Get Dimensions",
            [],
            None,
            "{master?: id (default: the first master), script?: string, glyph?: name (its script, as stored or as the glyph data gives it, when `script` is not given)} the Dimensions values noted for a master; with a script whose fields are known, only those fields → {master, script?, fields?: [keys], values: {key: number}}",
            has_doc,
            get_values
        ),
    ]
}

pub(super) fn master_id(p: &Params, font: &Font) -> Result<String> {
    Ok(match p.opt_str("master")? {
        Some(m) => font.master(m)?.id.clone(),
        None => font.default_master()?.id.clone(),
    })
}

fn remove_key(d: &mut Dict, key: &str) {
    if let Some(i) = d.entries.iter().position(|(k, _)| k.as_str() == key) {
        d.remove_at(i);
    }
}

/// A value as the file keeps it: a number, or text when the field held text before.
fn encode(p: &Params, v: f64, as_text: bool) -> Result<PValue> {
    let whole = v.fract() == 0.0 && v.abs() <= MAX_COORDINATE;
    if as_text {
        let text = if whole { format!("{}", v as i64) } else { format!("{v}") };
        return Ok(PValue::String(Str::new(text)));
    }
    if whole {
        return Ok(PValue::Number(Number::int(v as i64)));
    }
    Number::float(v).map(PValue::Number).ok_or_else(|| p.bad(format!("`value` {v} cannot be stored")))
}

pub(super) fn decode(v: &PValue) -> Option<f64> {
    let n = match v {
        PValue::Number(n) => n.value().as_f64(),
        PValue::String(s) => s.as_str().trim().parse::<f64>().ok()?,
        _ => return None,
    };
    n.is_finite().then_some(n)
}

/// The dictionary under `key` in `d`: empty when absent, an error when something else is there.
fn sub_dict(p: &Params, d: &Dict, key: &str, what: &str) -> Result<Dict> {
    match d.get(key) {
        None => Ok(Dict::new()),
        Some(PValue::Dict(inner)) => Ok(inner.clone()),
        Some(_) => Err(p.bad(format!("{what} is not a dictionary in the font's user data; it is left as it is"))),
    }
}

/// Writes, or with `None` clears, fields of one master, dropping the dictionaries that become empty.
pub(super) fn write_values(p: &Params, font: &mut Font, master: &str, fields: &[(&str, Option<f64>)]) -> Result<()> {
    let root = &mut Arc::make_mut(&mut font.info).user_data.0;
    let mut all = sub_dict(p, root, KEY, &format!("`{KEY}`"))?;
    let mut values = sub_dict(p, &all, master, &format!("the entry of master `{master}`"))?;
    for &(key, value) in fields {
        match value {
            Some(v) => {
                let as_text = matches!(values.get(key), Some(PValue::String(_)));
                values.insert(key, encode(p, v, as_text)?);
            }
            None => remove_key(&mut values, key),
        }
    }
    if values.is_empty() {
        remove_key(&mut all, master);
    } else {
        all.insert(master, PValue::Dict(values));
    }
    if all.is_empty() {
        remove_key(root, KEY);
    } else {
        root.insert(KEY, PValue::Dict(all));
    }
    Ok(())
}

/// A field that can be read off a letter: how thick the first stroke is that a level or upright line meets.
struct FromDrawing {
    key: &'static str,
    letter: char,
    /// `Some`: a level line at this share of the capital height or x-height. `None`: an upright line through the middle.
    level: Option<f64>,
}

const fn from_drawing(key: &'static str, letter: char, level: Option<f64>) -> FromDrawing {
    FromDrawing { key, letter, level }
}

const FROM_DRAWINGS: &[FromDrawing] = &[
    from_drawing("HV", 'H', Some(0.25)),
    from_drawing("HH", 'H', None),
    from_drawing("OV", 'O', Some(0.5)),
    from_drawing("OH", 'O', None),
    from_drawing("nV", 'n', Some(0.25)),
    from_drawing("oV", 'o', Some(0.5)),
    from_drawing("oH", 'o', None),
];

/// The thickness of the first stroke of `glyph` that the line of `field` meets, to a whole unit.
fn measure(s: &mut Session, field: &FromDrawing, glyph: &str, master: &str) -> Result<Option<f64>> {
    let font = s.font()?;
    let Some(m) = font.masters.iter().find(|m| m.id == master) else { return Ok(None) };
    let Some(width) = font.glyph(glyph).and_then(|g| g.layers.iter().find(|l| l.id == master)).map(|l| l.width) else { return Ok(None) };
    let metrics = master_metrics(font, m);
    let far = MAX_COORDINATE / 2.0;
    let (from, to) = match field.level {
        Some(share) => {
            let height = if field.letter.is_uppercase() { metrics.cap_height } else { metrics.x_height };
            ([-far, height * share], [far, height * share])
        }
        None => ([width / 2.0, -far], [width / 2.0, far]),
    };
    let ruled = s.execute("measure.ruler", &json!({"glyph": glyph, "layer": master, "from": from, "to": to}))?;
    let gaps = ruled.get("gaps").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let stroke = gaps.iter().find(|g| g.get("inside").and_then(Value::as_bool) == Some(true));
    Ok(stroke.and_then(|g| g.get("distance")).and_then(Value::as_f64).map(f64::round).filter(|d| *d > 0.0))
}

fn fill_from_drawings(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("dimensions.fillFromDrawings", p)?;
    let master = master_id(&p, s.font()?)?;
    let (mut filled, mut missing) = (Vec::new(), Vec::new());
    for field in FROM_DRAWINGS {
        let font = s.font()?;
        let glyph = font.glyphs.iter().find(|g| g.unicodes.contains(&u32::from(field.letter))).map(|g| g.name.clone());
        let value = match glyph {
            Some(name) => measure(s, field, &name, &master)?,
            None => None,
        };
        match value {
            Some(v) => filled.push((field.key, Some(v))),
            None => missing.push(field.key),
        }
    }
    if filled.is_empty() {
        return Err(p.bad("H, O, n and o have no drawing to measure on this master"));
    }
    s.edit("Fill Dimensions", |font| write_values(&p, font, &master, &filled))?;
    let values: Map<String, Value> = filled.into_iter().map(|(key, v)| (key.to_string(), json!(v))).collect();
    Ok(json!({"master": master, "values": values, "missing": missing}))
}

fn set_value(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("dimensions.setValue", p)?;
    let key = p.str("key")?;
    if key.is_empty() || key.chars().count() > MAX_NAME_LEN || key.chars().any(char::is_control) {
        return Err(p.bad(format!("`key` must be 1 to {MAX_NAME_LEN} characters without control characters")));
    }
    let value = p.opt_f64("value")?;
    if let Some(v) = value
        && v.abs() > MAX_COORDINATE
    {
        return Err(p.bad(format!("`value` must be within ±{MAX_COORDINATE}, got {v}")));
    }
    let master = master_id(&p, s.font()?)?;
    s.edit("Set Dimension", |font| write_values(&p, font, &master, &[(key, value)]))?;
    Ok(json!({"master": master, "key": key, "value": value}))
}

fn get_values(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("dimensions.getValues", p)?;
    let data = s.glyph_data()?;
    let font = s.font()?;
    let master = master_id(&p, font)?;
    let (script, explicit) = match (p.opt_str("script")?, p.opt_str("glyph")?) {
        (Some(sc), _) => (Some(sc.to_lowercase()), true),
        (None, Some(g)) => {
            let glyph = font.glyph(g).ok_or_else(|| p.bad(format!("there is no glyph `{g}`")))?;
            (shown_metrics::glyph_script(glyph, Some(&*data)), false)
        }
        (None, None) => (None, false),
    };
    let fields = script.as_deref().and_then(|sc| FIELDS.iter().find(|(name, _)| *name == sc)).map(|(_, f)| *f);
    if let (Some(sc), None, true) = (&script, fields, explicit) {
        let known: Vec<&str> = FIELDS.iter().map(|(name, _)| *name).collect();
        return Err(p.bad(format!("no Dimensions fields are known for script `{sc}`; known: {}", known.join(", "))));
    }
    let mut values = Map::new();
    if let Some(PValue::Dict(all)) = font.info.user_data.get(KEY)
        && let Some(PValue::Dict(noted)) = all.get(&master)
    {
        for (k, v) in &noted.entries {
            if fields.is_none_or(|f| f.contains(&k.as_str()))
                && let Some(n) = decode(v)
            {
                values.insert(k.as_str().to_string(), json!(n));
            }
        }
    }
    let mut out = json!({"master": master, "values": values});
    if let Some(o) = out.as_object_mut() {
        if let Some(sc) = script {
            o.insert("script".into(), json!(sc));
        }
        if let Some(f) = fields {
            o.insert("fields".into(), json!(f));
        }
    }
    Ok(out)
}
