//! `font.info.editRow`: one edit of a Font Info row (a General field or a custom parameter) on the font, masters or
//! exports, turned into the info and parameter commands that make it and run as one undo step (H11.info.1).
//! `project.editRow` in `project.rs` runs the same steps on a project's exports.
//!
//! The rules are the window's (`panels/font_info/rows.rs::commands`, `param_value.rs`): a value goes to every target
//! and adds the row where a target lacks it; the check box, the minus button and the language removals and renames
//! act on the targets that hold the row. Typed text becomes a number where the editor takes one, a picked menu
//! choice that is a whole number stays a number, and one entry of a dictionary or one language of a localized
//! parameter rebuilds the whole value from the one each target stores.

use glyphcraft_fontinfo::editor::{self, EditorKind};
use glyphcraft_fontinfo::rows::{self, RowKind};
use glyphcraft_fontinfo::{Scope, catalog, fields, value as fv};
use glyphcraft_model::Font;
use serde_json::{Map, Value, json};

use super::font_fields::{scope_of, targets_of};
use super::*;
use crate::params::Params;

/// The built-in General fields that hold a number.
const NUMBER_FIELDS: [&str; 5] = ["unitsPerEm", "versionMajor", "versionMinor", "weightClass", "widthClass"];
/// Largest magnitude a whole number is written as an integer at.
const MAX_WHOLE: f64 = 9.0e15;
/// Highest `row.occurrence` accepted.
const MAX_OCCURRENCE: u64 = glyphcraft_fontinfo::MAX_PARAMS_PER_SCOPE as u64;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        "font.info.editRow",
        "Edit Font Info Row",
        [],
        None,
        "{scope: 'font'|'master'|'instance', targets?: [id|name|index] (required below the font), row: {kind: 'field'|'param', key: string, occurrence?: integer (among the rows of that key, from 0)}, edit: {kind: 'value'|'enabled'|'remove'|'addLanguage'|'removeLanguage'|'changeLanguage', value?, language?, to?, entry?}, dryRun?: bool} one edit of a Font Info row as the row's controls make it, in one undo step. value: the new value on every target, added where a target lacks the row; text becomes a number for a number editor or field (Units per Em, Version, weight and width class), a menu choice that reads as a whole number becomes one; with `language` on a field it sets that language's text, on a localized parameter it replaces that language's text in the list (adding it when missing); with `entry` on a dictionary parameter it replaces that entry, keeping a number a number; either way each target keeps the rest of its own value, and a target without the row gets the first holder's. enabled: `value` is the parameter's check box. remove: removes the row from the targets that hold it. addLanguage: adds `language` with `value` (default empty) where a target lacks it. removeLanguage: removes `language` from the targets that hold the field. changeLanguage: moves the text of `language` to `to`. Which targets hold the row is read from the font. dryRun: the steps without running them → {changed: bool, steps: [{command, params}], warnings: [text]}",
        has_doc,
        edit_row
    ).own_text(const { &["steps"] })]
}

/// One step of an edit: a command id and its parameters.
pub(super) type Step = (&'static str, Value);

fn edit_row(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.info.editRow", v)?;
    let scope = scope_of(&p)?;
    let steps = {
        let font = s.font()?;
        let targets = targets_of(&p, font, scope, "targets")?;
        steps(&p, font, scope, &targets)?
    };
    run_steps(s, &p, "Edit Font Info", &steps)
}

/// Runs `steps` as one undo step labelled `label` (none with `dryRun`) and reports them.
fn run_steps(s: &mut Session, p: &Params, label: &str, steps: &[Step]) -> Result<Value> {
    let listed = listed(steps);
    if p.bool_or("dryRun", false)? {
        return Ok(json!({"changed": false, "steps": listed, "warnings": []}));
    }
    let outputs = s.one_step(label, |s| {
        let mut outputs = Vec::with_capacity(steps.len());
        for (id, params) in steps {
            outputs.push(s.execute(id, params).map_err(|e| step_error(p, e))?);
        }
        Ok(outputs)
    })?;
    Ok(json!({"changed": !steps.is_empty(), "steps": listed, "warnings": warnings_of(&outputs)}))
}

/// `steps` as `{command, params}` objects.
pub(super) fn listed(steps: &[Step]) -> Vec<Value> {
    steps.iter().map(|(id, params)| json!({"command": id, "params": params})).collect()
}

/// A step's refusal, reported as the edit's.
pub(super) fn step_error(p: &Params, e: crate::EngineError) -> crate::EngineError {
    match e {
        crate::EngineError::BadParams { message, .. } => p.bad(message),
        crate::EngineError::Disabled(_, why) => p.bad(why),
        other => other,
    }
}

/// The warnings the steps returned, in order.
pub(super) fn warnings_of(outputs: &[Value]) -> Vec<Value> {
    outputs.iter().filter_map(|o| o.get("warnings").and_then(Value::as_array)).flatten().cloned().collect()
}

/// The row an edit names.
struct RowRef<'a> {
    kind: RowKind,
    key: &'a str,
    occurrence: usize,
}

/// The commands that make the edit `p` names (`row`, `edit`) on `targets` of `scope`.
pub(super) fn steps(p: &Params, font: &Font, scope: Scope, targets: &[usize]) -> Result<Vec<Step>> {
    let row = p.opt_object("row")?.ok_or_else(|| p.bad("`row` is required"))?;
    let edit = p.opt_object("edit")?.ok_or_else(|| p.bad("`edit` is required"))?;
    let kind = match row.get("kind").or_else(|| row.get("sort")).and_then(Value::as_str) {
        Some("field") => RowKind::Field,
        Some("param") => RowKind::Param,
        _ => return Err(p.bad("`row.kind` is \"field\" or \"param\"")),
    };
    let key = row.get("key").and_then(Value::as_str).filter(|k| !k.is_empty()).ok_or_else(|| p.bad("`row.key` names the field or parameter"))?;
    let occurrence = match row.get("occurrence") {
        None | Some(Value::Null) => 0,
        Some(n) => n
            .as_u64()
            .filter(|n| *n < MAX_OCCURRENCE)
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| p.bad(format!("`row.occurrence` is a whole number below {MAX_OCCURRENCE}")))?,
    };
    if targets.is_empty() {
        return Err(p.bad(format!("no {} to edit", scope.name())));
    }
    let row = RowRef { kind, key, occurrence };
    let holders = holders_of(font, scope, targets, &row);
    let what = edit.get("kind").and_then(Value::as_str).ok_or_else(|| p.bad("`edit.kind` names the edit"))?;
    let language = || edit.get("language").and_then(Value::as_str).filter(|l| !l.is_empty()).ok_or_else(|| p.bad("`edit.language` is required"));
    let held = || {
        if holders.is_empty() { Err(p.bad(format!("no {} holds `{key}`", scope.name()))) } else { Ok(holders.as_slice()) }
    };
    let on = |ts: &[usize], extra: Vec<(&str, Value)>| -> Value {
        let mut out = target_params(scope, ts);
        for (k, v) in extra {
            out.insert(k.into(), v);
        }
        Value::Object(out)
    };
    let param = |ts: &[usize], extra: Vec<(&str, Value)>| -> Value {
        let mut all: Vec<(&str, Value)> = vec![("name", json!(key)), ("index", json!(occurrence))];
        all.extend(extra);
        on(ts, all)
    };
    let field_only = |what: &str| -> Result<()> {
        match kind {
            RowKind::Field => Ok(()),
            RowKind::Param => Err(p.bad(format!("`{what}` edits a localizable General field; a localized parameter takes `value` with `language`"))),
        }
    };
    Ok(match what {
        "enabled" => {
            if kind == RowKind::Field {
                return Err(p.bad("a General field has no check box"));
            }
            let enabled =
                edit.get("value").or_else(|| edit.get("enabled")).and_then(Value::as_bool).ok_or_else(|| p.bad("`edit.value` is true or false"))?;
            vec![("font.customParameters.set", param(held()?, vec![("enabled", json!(enabled))]))]
        }
        "remove" => match kind {
            RowKind::Param => vec![("font.customParameters.remove", param(held()?, Vec::new()))],
            RowKind::Field => vec![("font.info.removeField", on(held()?, vec![("keys", json!([key]))]))],
        },
        "value" => {
            let value = edit.get("value").ok_or_else(|| p.bad("`edit.value` is required"))?;
            match kind {
                RowKind::Field => match edit.get("language").and_then(Value::as_str) {
                    Some(language) => {
                        let text = value.as_str().ok_or_else(|| p.bad("a language's text is a string"))?;
                        vec![(
                            "font.info.setLocalizedValue",
                            on(targets, vec![("key", json!(key)), ("language", json!(language)), ("value", json!(text))]),
                        )]
                    }
                    None => {
                        let mut values = Map::new();
                        values.insert(key.into(), field_value(key, value));
                        vec![("font.info.set", on(targets, vec![("values", Value::Object(values))]))]
                    }
                },
                RowKind::Param => {
                    let stored = stored_param(font, scope, holders.first().copied(), &row);
                    let first = param_value(p, font, scope, &row, stored.as_ref(), edit, value)?;
                    let step = |ts: &[usize], value: Value| -> Step {
                        let mut extra = vec![("value", value)];
                        if ts.iter().any(|t| !holders.contains(t)) {
                            extra.push(("addMissing", json!(true)));
                        }
                        ("font.customParameters.set", param(ts, extra))
                    };
                    per_target(p, font, scope, targets, &row, edit, value, first)?.into_iter().map(|(value, ts)| step(&ts, value)).collect()
                }
            }
        }
        "addLanguage" => {
            field_only(what)?;
            let text = edit.get("value").and_then(Value::as_str).unwrap_or_default();
            let extra = vec![("key", json!(key)), ("language", json!(language()?)), ("value", json!(text)), ("onlyMissing", json!(true))];
            vec![("font.info.setLocalizedValue", on(targets, extra))]
        }
        "removeLanguage" => {
            field_only(what)?;
            vec![("font.info.removeLocalizedValue", on(held()?, vec![("key", json!(key)), ("language", json!(language()?))]))]
        }
        "changeLanguage" => {
            field_only(what)?;
            let from = language()?;
            let to = edit.get("to").and_then(Value::as_str).filter(|l| !l.is_empty()).ok_or_else(|| p.bad("`edit.to` names the new language"))?;
            if from == to {
                return Ok(Vec::new());
            }
            vec![("font.info.setLocalizedValue", on(held()?, vec![("key", json!(key)), ("from", json!(from)), ("language", json!(to))]))]
        }
        other => {
            return Err(p.bad(format!("`edit.kind` is value, enabled, remove, addLanguage, removeLanguage or changeLanguage, got `{other}`")));
        }
    })
}

/// `scope` and, below the font, `targets`, as the info and parameter commands take them.
fn target_params(scope: Scope, targets: &[usize]) -> Map<String, Value> {
    let mut out = Map::new();
    out.insert("scope".into(), json!(scope.name()));
    if scope != Scope::Font {
        out.insert("targets".into(), json!(targets));
    }
    out
}

/// The targets that hold `row`: every target for a built-in field, else those with at least `occurrence + 1` rows of
/// that key and kind.
fn holders_of(font: &Font, scope: Scope, targets: &[usize], row: &RowRef) -> Vec<usize> {
    if row.kind == RowKind::Field && fields::field(scope, row.key).is_some_and(|f| f.built_in) {
        return targets.to_vec();
    }
    targets
        .iter()
        .copied()
        .filter(|t| rows::rows_of(font, scope, *t).iter().filter(|r| r.kind == row.kind && r.key == row.key).count() > row.occurrence)
        .collect()
}

/// The stored value of the parameter `row` on target `at`.
fn stored_param(font: &Font, scope: Scope, at: Option<usize>, row: &RowRef) -> Option<glyphcraft_model::plist::Value> {
    let rows = rows::rows_of(font, scope, at?);
    rows.into_iter().filter(|r| r.kind == RowKind::Param && r.key == row.key).nth(row.occurrence).map(|r| r.value)
}

/// The values a parameter edit stores, each with the targets that take it. `first` is the first holder's: a new value
/// goes to every target, while an edit of one entry or one language keeps the rest of the value each target stores.
#[allow(clippy::too_many_arguments)]
fn per_target(
    p: &Params,
    font: &Font,
    scope: Scope,
    targets: &[usize],
    row: &RowRef,
    edit: &Map<String, Value>,
    value: &Value,
    first: Value,
) -> Result<Vec<(Value, Vec<usize>)>> {
    let entry = edit.get("entry").and_then(Value::as_str);
    if entry.is_none() && edit.get("language").and_then(Value::as_str).is_none() {
        return Ok(vec![(first, targets.to_vec())]);
    }
    let mut out: Vec<(Value, Vec<usize>)> = Vec::new();
    for &t in targets {
        let own = match (stored_param(font, scope, Some(t), row), entry) {
            (None, _) => first.clone(),
            (Some(stored), Some(entry)) => {
                let Value::Object(mut dict) = fv::to_json(&stored) else {
                    return Err(p.bad(format!("`{}` holds no dictionary on every target that has it", row.key)));
                };
                dict.insert(entry.to_string(), first.get(entry).cloned().unwrap_or(Value::Null));
                Value::Object(dict)
            }
            (Some(stored), None) => param_value(p, font, scope, row, Some(&stored), edit, value)?,
        };
        match out.iter_mut().find(|(v, _)| *v == own) {
            Some((_, ts)) => ts.push(t),
            None => out.push((own, vec![t])),
        }
    }
    Ok(out)
}

/// The value a parameter edit stores: one dictionary entry or one language rebuilt into the stored value, or the
/// value shaped as the parameter's editor shapes it.
fn param_value(
    p: &Params,
    font: &Font,
    scope: Scope,
    row: &RowRef,
    stored: Option<&glyphcraft_model::plist::Value>,
    edit: &Map<String, Value>,
    value: &Value,
) -> Result<Value> {
    if let Some(entry) = edit.get("entry").and_then(Value::as_str) {
        let Some(Value::Object(mut dict)) = stored.map(fv::to_json) else {
            return Err(p.bad(format!("`{}` holds no dictionary on the first target that has it", row.key)));
        };
        let old = dict.get(entry).ok_or_else(|| p.bad(format!("`{}` has no entry `{entry}`", row.key)))?;
        let new = match (old, value) {
            (Value::Number(_), Value::String(text)) => parsed_number(text).unwrap_or_else(|| value.clone()),
            _ => value.clone(),
        };
        dict.insert(entry.to_string(), new);
        return Ok(Value::Object(dict));
    }
    if let Some(language) = edit.get("language").and_then(Value::as_str) {
        let text = value.as_str().ok_or_else(|| p.bad("a language's text is a string"))?;
        let mut list = stored.and_then(fv::localized).unwrap_or_default();
        match list.iter_mut().find(|(l, _)| l == language) {
            Some(slot) => slot.1 = text.to_string(),
            None => list.push((language.to_string(), text.to_string())),
        }
        return Ok(Value::Array(list.into_iter().map(|(language, value)| json!({"language": language, "value": value})).collect()));
    }
    // A target without the row shapes the value as the catalogue's empty value of its kind would be.
    let kind = match stored {
        Some(v) => Some(editor::param_editor(font, scope, row.key, v).kind),
        None => catalog::lookup(row.key).map(|spec| editor::param_editor(font, scope, row.key, &fv::empty(spec.kind)).kind),
    };
    Ok(match kind {
        Some(EditorKind::Number) => number_value(value),
        Some(EditorKind::Menu) => choice_value(value),
        _ => value.clone(),
    })
}

/// A General field's value: text typed into a number field becomes the number it reads as.
fn field_value(key: &str, value: &Value) -> Value {
    if NUMBER_FIELDS.contains(&key) { number_value(value) } else { value.clone() }
}

/// A number, or text that reads as one, as the property list holds it; other values unchanged, for the command to
/// refuse with its own message.
fn number_value(value: &Value) -> Value {
    match value {
        Value::Number(n) => n.as_f64().map_or_else(|| value.clone(), number_json),
        Value::String(text) => parsed_number(text).unwrap_or_else(|| Value::String(text.trim().to_string())),
        _ => value.clone(),
    }
}

/// The number `text` reads as.
fn parsed_number(text: &str) -> Option<Value> {
    text.trim().parse::<f64>().ok().filter(|n| n.is_finite()).map(number_json)
}

/// A picked menu choice: a whole number stays a number.
fn choice_value(value: &Value) -> Value {
    match value {
        Value::String(choice) => choice.trim().parse::<i64>().map_or_else(|_| value.clone(), |n| json!(n)),
        _ => value.clone(),
    }
}

/// A number as the property list holds it: an integer when it is whole.
fn number_json(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() < MAX_WHOLE { json!(n as i64) } else { json!(n) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_numbers_and_choices_keep_their_kind() {
        assert_eq!(number_value(&json!("12")), json!(12));
        assert_eq!(number_value(&json!(" 1.5 ")), json!(1.5));
        assert_eq!(number_value(&json!("twelve")), json!("twelve"));
        assert_eq!(number_value(&json!(3.0)), json!(3));
        assert_eq!(choice_value(&json!("3")), json!(3));
        assert_eq!(choice_value(&json!("TTF")), json!("TTF"));
        assert_eq!(field_value("versionMinor", &json!("007")), json!(7));
        assert_eq!(field_value("copyrights", &json!("12")), json!("12"));
    }
}
