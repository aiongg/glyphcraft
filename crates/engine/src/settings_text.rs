//! The user's settings as TOML text: the values of `config.toml` ([`to_toml`], [`from_toml`]) and the text
//! `settings.exportText` writes and `settings.importText` reads ([`export_text`], [`import_text`]).
//!
//! A value TOML cannot hold as it is (one with a null in it, an integer past 64 bits signed) is written as
//! `{ json = "…" }`.

use std::path::Path;

use serde_json::{Map, Value};

use crate::file_access;
use crate::settings::{DefaultValue, Kind, MAX_DEPTH, MAX_FILE_BYTES, MAX_NAME_CHARS, Reserved, SETTINGS, UserSettings, setting};

/// The key of a value written as JSON text.
pub const JSON_KEY: &str = "json";
/// The table of `config.toml` and of the exported text that holds the settings.
pub const TABLE: &str = "settings";

/// `value` in TOML, as JSON text where TOML cannot hold it as it is.
pub fn to_toml(value: &Value) -> toml::Value {
    exact(value).unwrap_or_else(|| {
        let text = toml::Value::String(value.to_string());
        toml::Value::Table([(JSON_KEY.to_string(), text)].into_iter().collect())
    })
}

/// The TOML value that reads back as `value`; `None` when there is none (a null, an integer past 64 bits signed, an
/// object that looks like JSON text).
fn exact(value: &Value) -> Option<toml::Value> {
    Some(match value {
        Value::Null => return None,
        Value::Bool(b) => toml::Value::Boolean(*b),
        Value::Number(n) => match n.as_i64() {
            Some(i) => toml::Value::Integer(i),
            None if n.is_f64() => toml::Value::Float(n.as_f64()?),
            None => return None,
        },
        Value::String(s) => toml::Value::String(s.clone()),
        Value::Array(items) => toml::Value::Array(items.iter().map(exact).collect::<Option<_>>()?),
        Value::Object(fields) if fields.len() == 1 && fields.contains_key(JSON_KEY) => return None,
        Value::Object(fields) => {
            toml::Value::Table(fields.iter().map(|(key, value)| Some((key.clone(), exact(value)?))).collect::<Option<toml::Table>>()?)
        }
    })
}

/// The JSON value of `value`; `None` when it has none or nests deeper than `depth`.
pub fn from_toml(value: &toml::Value, depth: usize) -> Option<Value> {
    let depth = depth.checked_sub(1)?;
    Some(match value {
        toml::Value::Boolean(b) => Value::Bool(*b),
        toml::Value::Integer(i) => Value::from(*i),
        toml::Value::Float(x) => Value::Number(serde_json::Number::from_f64(*x)?),
        toml::Value::String(s) => Value::String(s.clone()),
        // No setting is a date; a hand edit can leave the quotes off.
        toml::Value::Datetime(date) => Value::String(date.to_string()),
        toml::Value::Array(items) => Value::Array(items.iter().map(|item| from_toml(item, depth)).collect::<Option<_>>()?),
        toml::Value::Table(fields) => match fields.get(JSON_KEY) {
            Some(toml::Value::String(text)) if fields.len() == 1 => serde_json::from_str(text).ok()?,
            _ => Value::Object(fields.iter().map(|(key, value)| Some((key.clone(), from_toml(value, depth)?))).collect::<Option<_>>()?),
        },
    })
}

/// The `[settings]` table of `settings`: every stored id.
pub fn table(settings: &UserSettings) -> toml::Table {
    settings.stored().iter().map(|(id, value)| (id.clone(), to_toml(value))).collect()
}

/// What a setting takes and its default, for the comment above its line.
fn describe(kind: Kind, default: DefaultValue) -> String {
    let takes = match kind {
        Kind::Bool => "true or false".to_string(),
        Kind::Choice(choices) => format!("one of {}", choices.iter().map(|c| format!("\"{c}\"")).collect::<Vec<_>>().join(", ")),
        Kind::Number { min, max } => format!("a number from {min} to {max}"),
        Kind::Text => "text".to_string(),
        Kind::Name => format!("a name of at most {MAX_NAME_CHARS} characters"),
        Kind::Color => "a color as \"#rrggbb\" or \"#rrggbbaa\"".to_string(),
    };
    let default = match default {
        DefaultValue::Bool(b) => b.to_string(),
        DefaultValue::Number(n) => n.to_string(),
        DefaultValue::Text(s) => format!("{:?}", s),
        DefaultValue::Setting(other) => format!("the value of {other:?}"),
    };
    format!("{takes}; default {default}")
}

/// One `"id" = value` line.
fn line(id: &str, value: &Value) -> String {
    let one = toml::Table::from_iter([(id.to_string(), to_toml(value))]);
    toml::to_string(&one).map(|text| text.trim_end().to_string()).unwrap_or_else(|_| format!("# {id}: this value cannot be written as TOML"))
}

/// The `value` of setting `id` as this thread may know it, wherever it is answered: for a confined request without the entries
/// that name a file or folder outside its own. Those are the recent documents, the documents export settings are kept for,
/// and lines of the preferences that are texts, such as a program's path and the extension sources.
pub fn told(id: &str, value: Value) -> Value {
    if file_access::current().is_none() {
        return value;
    }
    let inside = |path: Option<&Value>| path.and_then(Value::as_str).is_some_and(|path| file_access::may_tell(Path::new(path)));
    match value {
        Value::Array(items) if id == Reserved::RecentDocuments.id() => Value::Array(items.into_iter().filter(|path| inside(Some(path))).collect()),
        Value::Array(items) if id == Reserved::ExportSettings.id() => {
            Value::Array(items.into_iter().filter(|item| inside(item.get("path"))).collect())
        }
        Value::String(text) if setting(id).is_some_and(|def| matches!(def.kind, Kind::Text | Kind::Name)) => {
            let stays = |line: &&str| file_access::told_error(line.to_string()) == **line;
            if text.lines().all(|line| stays(&line)) {
                Value::String(text)
            } else {
                Value::String(text.lines().filter(stays).collect::<Vec<_>>().join("\n"))
            }
        }
        other => other,
    }
}

/// Every preference of `settings` as TOML text: a comment above each line says what it takes and its default. One
/// that has no value of its own and follows another setting is a comment itself, so that importing the text leaves it
/// following. A confined request gets the text without those that name a file outside its folders.
pub fn export_text(settings: &UserSettings) -> String {
    let mut text = String::from(
        "# GlyphCraft settings, one line per preference. Change a value and import the text to apply it.\n\
         # A setting left out keeps its value; the whole text is refused when one line is wrong.\n\
         # A line that begins with # and a setting's name shows the value of the setting it follows. Take the # away to\n\
         # give it a value of its own.\n\n",
    );
    text.push_str(&format!("[{TABLE}]\n"));
    for def in SETTINGS {
        let value = settings.get(def.id).unwrap_or(Value::Null);
        // One that names a file a request is not told of is left out whole, so that the text can be imported again.
        if told(def.id, value.clone()) != value {
            continue;
        }
        let follows = matches!(def.default, DefaultValue::Setting(_)) && !settings.stored().contains_key(def.id);
        let off = if follows { "# " } else { "" };
        text.push_str(&format!("\n# {}\n{off}{}\n", describe(def.kind, def.default), line(def.id, &value)));
    }
    text
}

/// Whether two values are the same setting: a whole number may be written with or without decimals.
fn same(a: &Value, b: &Value) -> bool {
    a == b || a.as_f64().zip(b.as_f64()).is_some_and(|(a, b)| a == b)
}

/// The settings the text sets, checked as `settings.set` checks one: every id must be a preference and every value
/// one it takes. The first problem refuses the whole text. A setting with a fixed default that the text gives that
/// default is left without a value of its own; one that follows another setting takes the value it is given.
pub fn import_text(text: &str, current: &UserSettings) -> Result<UserSettings, String> {
    if text.len() > MAX_FILE_BYTES {
        return Err(format!("the text has {} bytes, over the limit of {MAX_FILE_BYTES}", text.len()));
    }
    let mut doc: toml::Table = toml::from_str(text).map_err(|e| format!("the text is not TOML: {}", e.message()))?;
    let entries = match doc.remove(TABLE) {
        Some(toml::Value::Table(entries)) => entries,
        Some(_) => return Err(format!("`{TABLE}` must be a table")),
        None => toml::Table::new(),
    };
    if let Some(key) = doc.keys().next() {
        return Err(format!("`{key}` is not a part of the settings text; the settings go in the [{TABLE}] table"));
    }
    let defaults = UserSettings::new();
    let mut next = current.clone();
    let mut values = Map::new();
    for (id, value) in &entries {
        let value = from_toml(value, MAX_DEPTH + 1).ok_or_else(|| format!("the value of `{id}` cannot be read"))?;
        values.insert(id.clone(), value);
    }
    for (id, value) in values {
        // A reserved or unknown id: `set` refuses it, and says why.
        let Some(def) = setting(&id) else {
            return Err(next.set(&id, value).err().map_or_else(|| format!("`{id}` is not a setting"), |e| e.to_string()));
        };
        let fixed = !matches!(def.default, DefaultValue::Setting(_));
        let held = if fixed { current.get(&id).ok() } else { current.stored().get(&id).cloned() };
        if held.is_some_and(|held| same(&held, &value)) {
            continue;
        }
        let value = if fixed && defaults.get(&id).is_ok_and(|d| same(&d, &value)) { Value::Null } else { value };
        next.set(&id, value).map_err(|e| e.to_string())?;
    }
    Ok(next)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;

    #[test]
    fn values_of_every_shape_survive_toml() {
        for text in [
            "null",
            "[1, 1.0, -0.5, 9223372036854775807]",
            "18446744073709551615",
            r#"{"a": {"b.c": [true, "x\ny", []]}, "d": {}}"#,
            r#"[{"name": "n", "kept": null}]"#,
            r#"{"json": "{}"}"#,
            r#"{"json": {"json": "1"}}"#,
        ] {
            let value: Value = serde_json::from_str(text).unwrap();
            let written = toml::to_string(&toml::Table::from_iter([("id".to_string(), to_toml(&value))])).unwrap();
            let read: toml::Table = toml::from_str(&written).unwrap();
            assert_eq!(from_toml(&read["id"], MAX_DEPTH + 1), Some(value), "{written}");
        }
        assert_eq!(from_toml(&toml::Value::Float(f64::NAN), 1), None);
    }
}
