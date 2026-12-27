//! The arguments of a macro (row `dialog.macroArguments`): one field per argument it declares, over `script.run`.
//! Open it with `dialog.describe {command: "script.run", params: {macro}}`, where `macro` is a macro of the Macros
//! folder or the macro itself. No file is read by path here: `script.run` decides what it may read. A field's key is
//! `args.` and the argument's name; values already set go in `params.args`. `glyphs` and `layers` are targets, not
//! arguments. An argument without a default is required.

use serde_json::{Map, Value, json};

use super::fields::{Custom, Field, MAX_CHOICES};
use super::spec::{DialogSpec, Fields, Made};
use crate::macros::{BUILT_IN_ARGS, MAX_MACRO_TEXT, Macro};
use glyphcraft_engine_base::Session;

/// What a field's key starts with.
const PREFIX: &str = "args.";

pub const SPECS: &[DialogSpec] =
    &[DialogSpec::new("dialog.macroArguments", "Macro", "script.run", Fields::Made(fields, params)).run_on_ok().buttons("Run", "")];

/// A choice between values that are not all text.
const CHOICE: Custom = Custom { name: "macroChoice", check: choice };
/// An argument with no declared type: any JSON value.
const ANY: Custom = Custom { name: "json", check: any };

fn choice(field: &Field, value: &Value) -> Result<Value, String> {
    let super::fields::Kind::Custom { data, .. } = &field.kind else { return Err(format!("`{}` is not a choice", field.key)) };
    match data.get("options").and_then(Value::as_array) {
        Some(options) if options.contains(value) => Ok(value.clone()),
        _ => Err(format!("`{}` must be one of the declared options", field.key)),
    }
}

fn any(field: &Field, value: &Value) -> Result<Value, String> {
    match serde_json::to_string(value) {
        Ok(text) if text.len() <= MAX_MACRO_TEXT => Ok(value.clone()),
        _ => Err(format!("`{}` is longer than {MAX_MACRO_TEXT} bytes", field.key)),
    }
}

fn fields(session: &mut Session, given: &Map<String, Value>) -> Result<Made, String> {
    let inline;
    let m: &Macro = match given.get("macro") {
        Some(Value::String(name)) => {
            session.extensions().find_macro(name).map(|(_, m)| m).ok_or("there is no macro of that name in the Macros folder")?
        }
        Some(object @ Value::Object(_)) => {
            inline = Macro::from_value(object).map_err(|e| e.to_string())?;
            &inline
        }
        _ => return Err("give `params.macro`: a macro of the Macros folder or the macro itself".into()),
    };
    let set = given.get("args").and_then(Value::as_object);
    if let Some(name) = set.and_then(|s| s.keys().find(|k| !m.args.contains_key(*k))) {
        return Err(format!("the macro has no argument `{}`", name.chars().take(40).collect::<String>()));
    }
    let mut fields = Vec::new();
    let mut required = Vec::new();
    for (name, spec) in m.args.iter().filter(|(name, _)| !BUILT_IN_ARGS.contains(&name.as_str())) {
        let key = format!("{PREFIX}{name}");
        let mut field = argument(&key, name, spec)?;
        match spec.get("default").filter(|v| !v.is_null()) {
            Some(default) => field.default = field.check(default)?,
            None => {
                field.default = Value::Null;
                required.push(key);
            }
        }
        if let Some(value) = set.and_then(|s| s.get(name)).filter(|v| !v.is_null()) {
            field.default = field.check(value)?;
        }
        fields.push(field);
    }
    let title = Some(m.title.trim()).filter(|t| !t.is_empty()).map(str::to_string);
    Ok(Made { title, fields, required })
}

/// The field of the argument declared as `spec`.
fn argument(key: &str, name: &str, spec: &Value) -> Result<Field, String> {
    let text = |k: &str| spec.get(k).and_then(Value::as_str);
    let label = text("label").unwrap_or(name);
    let doc = text("description").unwrap_or_default();
    let bound = |k: &str, open: f64| spec.get(k).and_then(Value::as_f64).filter(|n| n.is_finite()).unwrap_or(open);
    Ok(match text("type") {
        Some("number") => Field::number(key, label, bound("min", f64::MIN), bound("max", f64::MAX), 0.0, doc),
        Some("int") => {
            // Bounds round inwards, so that the field takes only what the argument takes.
            let mut field = Field::integer(key, label, i64::MIN, i64::MAX, 0, doc);
            field.kind = super::fields::Kind::Integer { min: bound("min", f64::MIN).ceil(), max: bound("max", f64::MAX).floor() };
            field
        }
        Some("bool") => Field::bool(key, label, false, doc),
        Some("string") => Field::text(key, label, MAX_MACRO_TEXT, doc),
        Some("choice") => {
            let options = spec.get("options").and_then(Value::as_array).filter(|o| !o.is_empty() && o.len() <= MAX_CHOICES);
            let options = options.ok_or_else(|| format!("argument `{name}` must have 1 to {MAX_CHOICES} options"))?;
            match options.iter().map(Value::as_str).collect::<Option<Vec<_>>>() {
                Some(words) => {
                    let choices: Vec<(&str, &str)> = words.iter().map(|w| (*w, *w)).collect();
                    Field::choice(key, label, &choices, words.first().copied().unwrap_or_default(), doc)
                }
                None => Field::custom(key, label, CHOICE, json!({"options": options}), Value::Null, doc),
            }
        }
        None => Field::custom(key, label, ANY, Value::Null, Value::Null, doc),
        Some(other) => return Err(format!("argument `{name}` has the unknown type `{}`", other.chars().take(40).collect::<String>())),
    })
}

fn params(values: &Map<String, Value>) -> Map<String, Value> {
    let args: Map<String, Value> =
        values.iter().filter(|(_, v)| !v.is_null()).filter_map(|(k, v)| Some((k.strip_prefix(PREFIX)?.to_string(), v.clone()))).collect();
    let mut out = Map::new();
    out.insert("args".into(), json!(args));
    out
}
