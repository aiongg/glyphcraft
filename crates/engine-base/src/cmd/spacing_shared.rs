//! What the metric and kerning group fields show for several glyphs at once (the Info box with
//! several glyphs selected, the Font View inspector): the value every glyph shares, or a mark that
//! the values differ. The setters (`spacing.set*`, `kerning.set*Group`) take several glyphs and
//! change them all in one undo step. Behaviour notes: `docs/spec/08-spacing-kerning.md` § 1.2.

use glyphcraft_geom::Several;
use glyphcraft_model::{Font, Glyph, KernGroups, Layer};
use glyphcraft_spacing::{Field, derived_field, glyph_metric, glyph_metrics};
use serde_json::{Map, Value, json};

use super::metrics_keys::shown_key;
use super::*;
use crate::params::Params;

/// Measured metrics are compared after rounding to this many parts of a unit, the precision a
/// field shows.
const PARTS: f64 = 100.0;

/// The most glyphs whose outlines are read for how far apart their sidebearings are.
const MAX_MEASURED: usize = 2000;

/// What a field shows for several glyphs.
struct Shared {
    key: Option<String>,
    value: Option<f64>,
    mixed: bool,
}

/// The key and the value of `f` that all of `layers` share. The rest is left unread once it can't change what is shown:
/// with every glyph of a large font selected, two of them nearly always differ early.
fn shared(font: &Font, layers: &[(&Glyph, &Layer)], f: Field) -> std::result::Result<Shared, String> {
    let key_of = |g: &Glyph, l: &Layer| shown_key(font, g, l, f).map(|(_, _, shown)| shown);
    let first_key = layers.first().and_then(|&(g, l)| key_of(g, l));
    let (mut same_keys, mut same_values) = (true, true);
    let mut value: Option<Option<f64>> = None;
    for &(g, l) in layers {
        same_keys = same_keys && key_of(g, l) == first_key;
        if same_values {
            let measured = glyph_metric(font, g, l, f).map_err(|e| format!("glyph `{}`: {e}", g.name))?;
            let measured = measured.map(|x| (x * PARTS).round() / PARTS);
            match value {
                None => value = Some(measured),
                Some(first) => same_values = first == measured,
            }
        }
        if !same_values && (!same_keys || first_key.is_none()) {
            break;
        }
    }
    let mixed = !same_keys || first_key.is_none() && !same_values;
    Ok(Shared { key: first_key.filter(|_| same_keys), value: value.flatten().filter(|_| same_values), mixed })
}

/// How far apart the glyphs are in each of the `mixed` fields. A sidebearing is left out with more than [`MAX_MEASURED`] glyphs:
/// each takes an outline, while the other fields are stored.
fn ranges(font: &Font, layers: &[(&Glyph, &Layer)], mixed: &[Field]) -> Vec<(Field, Several)> {
    let told = |f: Field| mixed.contains(&f) && (!f.is_sidebearing() || layers.len() <= MAX_MEASURED);
    let round = |x: f64| (x * PARTS).round() / PARTS;
    let mut out = Vec::new();
    let mut add = |f: Field, numbers: Vec<Option<f64>>| out.extend(Several::of(numbers.into_iter().map(|x| x.map(round))).map(|range| (f, range)));
    const SIDES: [Field; 4] = [Field::Left, Field::Right, Field::Top, Field::Bottom];
    if SIDES.into_iter().any(told) {
        let sides: Vec<[Option<f64>; 4]> = layers.iter().map(|&(g, l)| glyph_metrics(font, g, l, SIDES)).collect();
        for (at, f) in SIDES.into_iter().enumerate().filter(|(_, f)| told(*f)) {
            add(f, sides.iter().map(|sides| sides.get(at).copied().flatten()).collect());
        }
    }
    for f in [Field::Width, Field::VertWidth, Field::VertOrigin].into_iter().filter(|f| told(*f)) {
        add(f, layers.iter().flat_map(|&(g, l)| glyph_metrics(font, g, l, [f])).collect());
    }
    out
}

/// The item every entry of `items` equals, or `None` when two differ or `items` is empty.
fn common<T: PartialEq>(items: &[T]) -> Option<&T> {
    let (first, rest) = items.split_first()?;
    rest.iter().all(|x| x == first).then_some(first)
}

/// The kerning group of one side.
fn group<'a>(k: &'a KernGroups, side: &str) -> Option<&'a str> {
    match side {
        "left" => k.left.as_deref(),
        "right" => k.right.as_deref(),
        "top" => k.top.as_deref(),
        _ => k.bottom.as_deref(),
    }
}

pub fn get_shared(s: &mut Session, v: &Value) -> Result<Value> {
    let mut out = get_shared_fields(s, v)?;
    let p = Params::new("spacing.getSharedMetrics", v)?;
    let (font, data) = (s.font()?, s.glyph_data()?);
    let names = p.opt_glyphs("glyphs", font)?.unwrap_or_default();
    let layer = out.get("layer").and_then(Value::as_str).unwrap_or_default();
    let read = names.iter().filter_map(|name| font.glyph(name)).filter_map(|g| Some((&**g, g.layers.iter().find(|l| l.id == layer)?)));
    let layers: Vec<(&Glyph, &Layer)> = read.collect();
    let derived: Vec<&str> =
        Field::ALL.iter().filter(|&&f| layers.iter().any(|&(g, l)| derived_field(font, &data, g, l, f))).map(|f| f.name()).collect();
    if let Some(out) = out.as_object_mut() {
        out.insert("derived".into(), json!(derived));
    }
    Ok(out)
}

/// `spacing.getSharedMetrics` without `derived`, which looks at every glyph.
pub fn get_shared_fields(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("spacing.getSharedMetrics", v)?;
    let font = s.font()?;
    let names = p.opt_glyphs("glyphs", font)?.ok_or_else(|| p.bad("`glyphs` is required"))?;
    if names.is_empty() {
        return Err(p.bad("`glyphs` is empty"));
    }
    let layer = match p.opt_str("layer")? {
        Some(id) => id.to_string(),
        None => font.default_master()?.id.clone(),
    };
    let mut glyphs: Vec<&Glyph> = Vec::with_capacity(names.len());
    let mut layers: Vec<(&Glyph, &Layer)> = Vec::with_capacity(names.len());
    let mut read = Vec::new();
    let mut missing = Vec::new();
    for name in &names {
        let g: &Glyph = font.glyph(name).ok_or_else(|| p.bad(format!("there is no glyph `{name}`")))?;
        glyphs.push(g);
        match g.layers.iter().find(|l| l.id == layer) {
            Some(l) => {
                layers.push((g, l));
                read.push(name.as_str());
            }
            None => missing.push(name.as_str()),
        }
    }
    if layers.is_empty() {
        return Err(p.bad(format!("none of the glyphs has the layer `{layer}`")));
    }

    let mut fields = Map::new();
    let mut differ = Vec::new();
    for f in Field::ALL {
        let Shared { key, value, mixed } = shared(font, &layers, f).map_err(|e| p.bad(e))?;
        if mixed {
            differ.push(f);
        }
        fields.insert(f.name().into(), json!({"key": key, "value": value, "mixed": mixed}));
    }
    for (f, range) in ranges(font, &layers, &differ) {
        if let Some(field) = fields.get_mut(f.name()).and_then(Value::as_object_mut) {
            field.insert("range".into(), json!(range));
        }
    }

    let mut groups = Map::new();
    for side in ["left", "right", "top", "bottom"] {
        let named: Vec<Option<&str>> = glyphs.iter().map(|g| group(&g.kern_groups, side)).collect();
        let shared = common(&named);
        groups.insert(side.into(), json!({"value": shared.copied().flatten(), "mixed": shared.is_none()}));
    }

    Ok(json!({
        "glyphs": read,
        "layer": layer,
        "missing": missing,
        "fields": fields,
        "groups": groups,
    }))
}
