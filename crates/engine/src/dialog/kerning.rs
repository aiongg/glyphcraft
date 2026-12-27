//! The kerning dialogs: Auto Kern, Kern to Distance, Remove Pairs and Vertical Kerning from Horizontal, Audit Kerning
//! Exceptions, Match Kerning, and the two questions of the Kerning window (rename a group; paste over stored pairs).
//!
//! The four batch dialogs give the parameters of `kerning.batchPlan`, which answers with the run. Its `apply: false`
//! lists the changes, so a window previews before it applies. The pairs a source needs are targets: `params.pairs`
//! (source `pairs`), `glyphs` (sources `glyphs` and `typed`, and Remove Pairs of the selected glyphs), `params.list`
//! and `params.selected` (source `list`).

use glyphcraft_model::MAX_NAME_LEN;
use serde_json::{Map, Value, json};

use super::common::master_field;
use super::fields::{Custom, Field, Kind, MAX_LIST_ROWS, parse_number};
use super::spec::{After, DialogSpec, Fields, Made, Third};
use glyphcraft_engine_base::Session;

/// The command that plans the four batch dialogs' runs.
const PLAN: &str = "kerning.batchPlan";

pub const SPECS: &[DialogSpec] = &[
    DialogSpec::new("dialog.autoKern", "Auto Kern", "kerning.autoKern", Fields::Made(auto_fields, auto_params))
        .through(PLAN)
        .run_on_ok()
        .buttons("Apply", "Close"),
    DialogSpec::new("dialog.kernToDistance", "Kern to Distance", "kerning.kernToDistance", Fields::Made(distance_fields, distance_params))
        .through(PLAN)
        .run_on_ok()
        .buttons("Apply", "Close"),
    DialogSpec::new("dialog.removeKerningPairs", "Remove Pairs", "kerning.removePairsByRule", Fields::Made(remove_fields, remove_params))
        .through(PLAN)
        .run_on_ok()
        .buttons("Apply", "Close")
        .validate(one_rule),
    DialogSpec::new(
        "dialog.verticalKerning",
        "Vertical Kerning from Horizontal",
        "kerning.verticalFromHorizontal",
        Fields::Made(vertical_fields, vertical_params),
    )
    .through(PLAN)
    .run_on_ok()
    .buttons("Apply", "Close")
    .message("Replaces the vertical kerning with the kerning of the glyphs' horizontal forms."),
    DialogSpec::new("dialog.auditKerningExceptions", "Audit Kerning Exceptions", "kerning.auditExceptions", Fields::Made(audit_fields, audit_params))
        .run_on_ok()
        .buttons("Audit", "Close")
        .third(Third { id: "addExceptions", caption: "Add Exceptions", key: "fix", ok: "false", value: "true", ok_caption: None }),
    DialogSpec::new("dialog.matchKerning", "Match Kerning", "kerning.matchAcrossMasters", Fields::Made(match_fields, match_params))
        .run_on_ok()
        .buttons("Match", "")
        .message("Gives every master the same pairs without changing the kerning between any two glyphs."),
    DialogSpec::new("dialog.renameKerningGroup", "Rename Kerning Group", "kerning.renameGroup", Fields::Made(rename_fields, rename_params))
        .run_on_ok()
        .message("Rename the group in the whole font, or only for the selected pair?")
        .third(Third { id: "thisPair", caption: "This Pair", key: "scope", ok: "font", value: "pair", ok_caption: Some("All Pairs") }),
    DialogSpec::new("dialog.pasteKerningConflict", "Paste Kerning: existing pairs", "kerning.pastePairs", Fields::Made(paste_fields, paste_params))
        .run_on_ok()
        .message("Some pasted pairs exist with other values.")
        .third(Third {
            id: "keepExisting",
            caption: "Keep Existing",
            key: "onConflict",
            ok: "overwrite",
            value: "keepExisting",
            ok_caption: Some("Overwrite"),
        })
        .after(After { command: "kerning.pastePairs", params: paste_asked }),
];

// ── Field kinds ──

/// A number that may be left empty (null): the command then takes its own default.
const OPTIONAL_NUMBER: Custom = Custom { name: "optionalNumber", check: optional_number };

fn optional_number(field: &Field, value: &Value) -> Result<Value, String> {
    let number = match value {
        Value::Null => return Ok(Value::Null),
        Value::String(s) if s.trim().is_empty() => return Ok(Value::Null),
        Value::String(s) => parse_number(s),
        v => v.as_f64(),
    };
    number.filter(|n| n.is_finite()).map(|n| json!(n)).ok_or_else(|| format!("`{}` must be a number", field.key))
}

fn optional(key: &str, label: &str, default: Option<f64>, doc: &str) -> Field {
    Field::custom(key, label, OPTIONAL_NUMBER, Value::Null, json!(default), doc)
}

/// The pairs a paste found stored with other values. The dialog shows them; the command is not sent them.
const CONFLICTS: Custom = Custom { name: "kerningConflicts", check: conflicts };

fn conflicts(field: &Field, value: &Value) -> Result<Value, String> {
    match value.as_array() {
        Some(list) if list.len() <= MAX_LIST_ROWS && list.iter().all(Value::is_object) => Ok(value.clone()),
        _ => Err(format!("`{}` is the list of conflicts the paste returned", field.key)),
    }
}

/// The master pop-up with `none` (the value "") first: every master, or the command's own choice.
fn optional_master(session: &Session, key: &str, label: &str, none: &str, doc: &str) -> Field {
    let mut field = master_field(session, key, label, doc);
    if let Kind::Choice { choices, labels } = &mut field.kind {
        choices.insert(0, String::new());
        labels.insert(0, none.to_string());
    }
    field.default = json!("");
    field
}

fn direction_field(vertical: bool) -> Field {
    let mut choices = vec![("ltr", "Left to Right"), ("rtl", "Right to Left")];
    if vertical {
        choices.push(("vertical", "Top to Bottom"));
    }
    Field::choice("direction", "Direction", &choices, "ltr", "The writing direction of the pairs")
}

fn made(fields: Vec<Field>) -> Made {
    Made { fields, ..Made::default() }
}

/// `values` without the empty strings and nulls of `optional` keys.
fn without_empty(values: &Map<String, Value>) -> Map<String, Value> {
    values.iter().filter(|(_, v)| !v.is_null() && v.as_str() != Some("")).map(|(k, v)| (k.clone(), v.clone())).collect()
}

// ── The batch dialogs ──

/// The fields that name where Auto Kern and Kern to Distance take their pairs.
fn source_fields(given: &Map<String, Value>) -> Vec<Field> {
    let has = |key: &str, at_least: usize| given.get(key).and_then(Value::as_array).is_some_and(|l| l.len() >= at_least);
    let source = if has("pairs", 1) {
        "pairs"
    } else if has("glyphs", 2) {
        "glyphs"
    } else {
        "all"
    };
    vec![
        Field::choice(
            "source",
            "Pairs",
            &[
                ("pairs", "Selected Rows"),
                ("glyphs", "Selected Glyphs with Each Other"),
                ("typed", "Selected Glyphs with a List"),
                ("list", "Pairs & Phrases List"),
                ("all", "Every Stored Pair"),
            ],
            source,
            "Where the pairs come from",
        ),
        Field::text("typed", "List", MAX_TYPED, "Glyph names, @groups or names of filters (with a list)"),
        Field::choice(
            "order",
            "Selected Glyphs",
            &[("first", "First"), ("second", "Second"), ("both", "Both")],
            "first",
            "Where the selected glyphs stand in the pairs with a list",
        ),
    ]
}

/// Most characters of the typed list, as `kerning.batchPlan` takes it.
const MAX_TYPED: usize = 10_000;

fn auto_fields(session: &mut Session, given: &Map<String, Value>) -> Result<Made, String> {
    let round = session.font().map_or(5.0, crate::cmd::autokern_default_round);
    let mut fields = source_fields(given);
    fields.extend([
        direction_field(false),
        optional_master(session, "master", "Master", "Every Master", "The master to kern"),
        optional("separation", "Target Gap", None, "The gap to aim for; empty takes the gap of n n or H H"),
        optional("minKern", "Smallest Value", Some(0.0), "Values smaller than this in size are dropped"),
        optional("round", "Round To", Some(round), "Units the values are rounded to"),
        Field::bool("onlyCloser", "Only Move Closer", false, "Drop values that would loosen a pair"),
        Field::bool("touching", "Measure the Closest Points", false, "Measure gaps at the closest approach instead of optically"),
        Field::bool("keepExisting", "Keep Stored Pairs", true, "Leave pairs that have a value already, of their own or through their groups"),
    ]);
    Ok(made(fields))
}

fn distance_fields(session: &mut Session, given: &Map<String, Value>) -> Result<Made, String> {
    let mut fields = source_fields(given);
    fields.extend([
        direction_field(false),
        optional_master(session, "master", "Master", "Every Master", "The master to kern"),
        optional("distance", "Distance", None, "Units between the outlines at their closest"),
    ]);
    Ok(Made { fields, required: vec!["distance".into()], ..Made::default() })
}

fn remove_fields(session: &mut Session, _: &Map<String, Value>) -> Result<Made, String> {
    Ok(made(vec![
        direction_field(true),
        optional_master(session, "master", "Master", "Every Master", "The master whose pairs are removed"),
        optional("smallerThan", "Smaller Than", None, "Remove pairs whose value is smaller in size than this"),
        optional("exceptionsWithin", "Exceptions Within", None, "Remove exceptions this close to their class value"),
        Field::bool("onlySelected", "Only Pairs of the Selected Glyphs", false, "Leave pairs that name none of the selected glyphs"),
    ]))
}

fn one_rule(values: &Map<String, Value>) -> Vec<(&'static str, String)> {
    let empty = |key: &str| values.get(key).is_none_or(Value::is_null);
    if empty("smallerThan") && empty("exceptionsWithin") {
        vec![("smallerThan", "give `smallerThan`, `exceptionsWithin` or both".into())]
    } else {
        Vec::new()
    }
}

fn vertical_fields(session: &mut Session, _: &Map<String, Value>) -> Result<Made, String> {
    let counts = session.query("kerning.verticalCounts", &json!({})).map_err(|e| e.to_string())?;
    let rows: Vec<String> = counts
        .get("masters")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .map(|m| {
            let name = m.get("name").and_then(Value::as_str).unwrap_or_default();
            let count = m.get("count").and_then(Value::as_u64).unwrap_or(0);
            format!("{name}: {count}")
        })
        .collect();
    Ok(made(vec![
        optional_master(session, "master", "Master", "Every Master", "The master whose vertical kerning is replaced"),
        Field::rows("deletes", "Vertical pairs deleted", rows, "The vertical pairs each master stores now"),
    ]))
}

/// `kerning.batchPlan`'s parameters: the plan's own, and the command's under `settings`.
fn plan(kind: &str, values: &Map<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    let mut settings = Map::new();
    for (key, value) in without_empty(values) {
        match key.as_str() {
            "source" | "direction" | "master" => {
                out.insert(key, value);
            }
            "typed" | "order" => {
                if values.get("source").and_then(Value::as_str) == Some("typed") {
                    out.insert(key, value);
                }
            }
            "deletes" => {}
            _ => {
                settings.insert(key, value);
            }
        }
    }
    out.insert("kind".into(), json!(kind));
    out.insert("settings".into(), Value::Object(settings));
    out
}

fn auto_params(values: &Map<String, Value>) -> Map<String, Value> {
    plan("autoKern", values)
}

fn distance_params(values: &Map<String, Value>) -> Map<String, Value> {
    plan("kernToDistance", values)
}

fn remove_params(values: &Map<String, Value>) -> Map<String, Value> {
    plan("removeByRule", values)
}

fn vertical_params(values: &Map<String, Value>) -> Map<String, Value> {
    plan("verticalFromHorizontal", values)
}

// ── Audit and Match Kerning ──

fn audit_fields(session: &mut Session, _: &Map<String, Value>) -> Result<Made, String> {
    Ok(made(vec![
        optional("threshold", "Closer Than", Some(0.0), "Report pairs closer than this many units"),
        direction_field(false),
        optional_master(session, "master", "Master", "Every Master", "The master to audit"),
        Field::choice("fix", "Add Exceptions", &[("false", "No"), ("true", "Yes")], "false", "Add an exception for each pair found"),
    ]))
}

/// The dialog's one `master` is the command's `masters` list; a `masters` target stays when none is picked.
fn audit_params(values: &Map<String, Value>) -> Map<String, Value> {
    let mut out = without_empty(values);
    if let Some(master) = out.remove("master") {
        out.insert("masters".into(), json!([master]));
    }
    let fix = out.get("fix").and_then(Value::as_str) == Some("true");
    out.insert("fix".into(), json!(fix));
    out
}

fn match_fields(session: &mut Session, _: &Map<String, Value>) -> Result<Made, String> {
    Ok(made(vec![optional_master(session, "mainMaster", "Main Master", "Default Master", "The master whose spelling added pairs take")]))
}

fn match_params(values: &Map<String, Value>) -> Map<String, Value> {
    without_empty(values)
}

// ── The Kerning window's questions ──

fn rename_fields(_: &mut Session, given: &Map<String, Value>) -> Result<Made, String> {
    let from = given.get("from").and_then(Value::as_str).ok_or("Rename Kerning Group: give `from`, the group's name")?;
    if from.chars().count() > MAX_NAME_LEN {
        return Err("Rename Kerning Group: `from` is longer than a group name".into());
    }
    let mut to = Field::text("to", "New name for the group", MAX_NAME_LEN, "The group's new name, without @");
    to.default = json!(from);
    Ok(made(vec![
        to,
        Field::choice("scope", "Rename", &[("font", "All Pairs"), ("pair", "This Pair")], "font", "The whole font, or the selected pair only"),
    ]))
}

/// A group name typed with its `@` names the same group.
fn rename_params(values: &Map<String, Value>) -> Map<String, Value> {
    let mut out = values.clone();
    if let Some(to) = values.get("to").and_then(Value::as_str) {
        out.insert("to".into(), json!(to.trim().trim_start_matches('@')));
    }
    out
}

fn paste_fields(_: &mut Session, _: &Map<String, Value>) -> Result<Made, String> {
    Ok(made(vec![
        Field::custom("conflicts", "Conflicting pairs", CONFLICTS, Value::Null, json!([]), "Pairs as [{left, right, value, existing}]"),
        Field::choice(
            "onConflict",
            "Existing pairs",
            &[("overwrite", "Overwrite"), ("keepExisting", "Keep Existing")],
            "overwrite",
            "What a pasted pair does to a stored one",
        ),
    ]))
}

fn paste_params(values: &Map<String, Value>) -> Map<String, Value> {
    values.iter().filter(|(k, _)| k.as_str() != "conflicts").map(|(k, v)| (k.clone(), v.clone())).collect()
}

/// The paste again, in the master and direction it looked at, with the conflicts to show. `None` when it stored pairs.
fn paste_asked(request: &Value, result: &Value) -> Option<Map<String, Value>> {
    if result.get("asked").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let mut out = request.as_object().cloned().unwrap_or_default();
    out.remove("onConflict");
    for key in ["master", "direction"] {
        if let Some(value) = result.get(key) {
            out.insert(key.into(), value.clone());
        }
    }
    // A paste can clash in more pairs than a list holds; the dialog shows the first of them.
    let conflicts = result.get("conflicts").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    out.insert("conflicts".into(), Value::Array(conflicts.iter().take(MAX_LIST_ROWS).cloned().collect()));
    Some(out)
}
