//! The form of a filter module (row `palette.pluginSections`): one field per parameter its manifest declares, over
//! `plugin.runFilter`. Open it with `dialog.describe {command: "plugin.runFilter", params: {id}, glyphs}`; values
//! already set go in `params.params`. A field's key is `params.` and the parameter's name, so a parameter never meets
//! a target of the same name (`id`, `glyph`).

use glyphcraft_plugins::{Kind, ParamSpec};
use serde_json::{Map, Value, json};

use super::fields::Field;
use super::spec::{DialogSpec, Fields, Made};
use glyphcraft_engine_base::Session;

/// What a field's key starts with.
const PREFIX: &str = "params.";

pub const SPECS: &[DialogSpec] =
    &[DialogSpec::new("palette.pluginSections", "Plug-in", "plugin.runFilter", Fields::Made(fields, params)).buttons("Apply", "")];

fn fields(session: &mut Session, given: &Map<String, Value>) -> Result<Made, String> {
    let id = given.get("id").and_then(Value::as_str).ok_or("give `params.id`: the filter module's id")?;
    let plugin = session.extensions().runnable(id, Kind::Filter)?;
    let manifest = plugin.manifest();
    let set = given.get("params").and_then(Value::as_object);
    if let Some(name) = set.and_then(|m| m.keys().find(|k| !manifest.params.iter().any(|(n, _)| n == *k))) {
        return Err(format!("the module `{id}` has no parameter `{}`", name.chars().take(40).collect::<String>()));
    }
    let mut fields = Vec::with_capacity(manifest.params.len());
    for (name, spec) in &manifest.params {
        let key = format!("{PREFIX}{name}");
        let mut field = match spec {
            ParamSpec::Number { min, max, default } => Field::number(&key, name, *min, *max, *default, ""),
            ParamSpec::Int { min, max, default } => Field::integer(&key, name, *min, *max, *default, ""),
            ParamSpec::Bool { default } => Field::bool(&key, name, *default, ""),
            ParamSpec::Choice { options, .. } => {
                let choices: Vec<(&str, &str)> = options.iter().map(|o| (o.as_str(), o.as_str())).collect();
                Field::choice(&key, name, &choices, spec.default_value().as_str().unwrap_or_default(), "")
            }
        };
        if let Some(value) = set.and_then(|m| m.get(name)).filter(|v| !v.is_null()) {
            field.default = field.check(value)?;
        }
        fields.push(field);
    }
    Ok(Made { title: Some(manifest.name.clone()), fields, ..Made::default() })
}

fn params(values: &Map<String, Value>) -> Map<String, Value> {
    let given: Map<String, Value> = values.iter().filter_map(|(k, v)| Some((k.strip_prefix(PREFIX)?.to_string(), v.clone()))).collect();
    let mut out = Map::new();
    out.insert("params".into(), json!(given));
    out
}
