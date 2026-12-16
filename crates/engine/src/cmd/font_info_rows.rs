//! `font.info.rows`: the rows of the Font, Masters and Exports tabs of Font Info with the editor each
//! value takes, mixed values over several targets and the refusal a value gets, as one query (H3.q.6).
//!
//! The window's models (`app/models/font_info.rs`, `font_masters.rs`, `font_exports.rs`) draw what
//! this answers. The editor kinds come from `glyphcraft_fontinfo::editor`.

use glyphcraft_fontinfo::editor::{self, EditorKind, EditorSpec};
use glyphcraft_fontinfo::rows::{self, Row, RowKind};
use glyphcraft_fontinfo::{MAX_METRIC_DEFS, MAX_STEM_DEFS, Names, Scope, catalog, fields, names, value as fv};
use glyphcraft_model::axes::design_value;
use glyphcraft_model::plist::Value as PlistValue;
use glyphcraft_model::{Font, metric};
use serde_json::{Map, Value, json};

use super::font_fields::{scope_of, targets_of};
use super::*;
use crate::params::Params;

/// Most rows, axes, metrics, stems or numbers one section lists; the rest are counted in `more`.
const MAX_SHOWN: usize = 256;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "font.info.rows",
        "Get Font Info Rows",
        [],
        None,
        "{scope: 'font'|'master'|'instance', targets?: [id|name|index] (default: the first master or instance; ignored for the font), check?: [{key: string, kind?: 'field'|'param', value}]} the rows of the Font tab (scope font), the Masters tab (master) or the Exports tab (instance) as the tab shows them → {scope, targets: [index], general: [row], params: [row], axes?: [{name, tag, value, mixed}], metrics?, stems?, numbers? (masters), more: count of rows left out, refusals?: [{key, message}]}. Row: {kind: 'field'|'param', key, label, occurrence (among rows of that key, from 0), enabled, removable, mixed (the targets that hold it disagree), holders? (the targets that hold it, when others lack it), value (null when mixed), editor: {kind: bool|number|text|lines|menu|multiMenu|master|axis|dict|localized|languages|dialog|code|summary, choices?, dialog?, languages?: [{language, value}]}, warnings: [text], refusal?: text (why the stored value fails its check)}. `check` asks what each candidate value would be refused with: message is null when accepted",
        has_doc,
        rows_query
    )]
}

fn rows_query(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("font.info.rows", p)?;
    let font = s.font()?;
    let scope = scope_of(&p)?;
    let targets: Vec<usize> = if scope == Scope::Font {
        vec![0]
    } else if p.get("targets").is_some() {
        let all = targets_of(&p, font, scope, "targets")?;
        if all.is_empty() {
            return Err(p.bad(format!("`targets` names no {}", scope.name())));
        }
        all
    } else if count(font, scope) > 0 {
        vec![0]
    } else {
        Vec::new()
    };
    let mut more = 0usize;
    let mut general = builtin_rows(font, scope, &targets);
    let mut shown = |rows: Vec<Value>| -> Vec<Value> {
        more += rows.len().saturating_sub(MAX_SHOWN);
        rows.into_iter().take(MAX_SHOWN).collect()
    };
    general.extend(shared_rows(font, scope, &targets, RowKind::Field));
    let general = shown(general);
    let params = shown(shared_rows(font, scope, &targets, RowKind::Param));
    let mut out = Map::new();
    out.insert("scope".into(), json!(scope.name()));
    out.insert("targets".into(), json!(targets));
    out.insert("general".into(), Value::Array(general));
    out.insert("params".into(), Value::Array(params));
    if scope != Scope::Font {
        out.insert("axes".into(), axes(font, scope, &targets));
    }
    if scope == Scope::Master {
        let (metrics, stems, numbers, cut) = master_sections(font, &targets);
        more += cut;
        out.insert("metrics".into(), metrics);
        out.insert("stems".into(), stems);
        out.insert("numbers".into(), numbers);
    }
    out.insert("more".into(), json!(more));
    if let Some(list) = p.opt_array("check")? {
        out.insert("refusals".into(), Value::Array(list.iter().map(|c| refusal_of(&p, scope, c)).collect::<Result<_>>()?));
    }
    Ok(Value::Object(out))
}

fn count(font: &Font, scope: Scope) -> usize {
    match scope {
        Scope::Font => 1,
        Scope::Master => font.masters.len(),
        Scope::Instance => font.instances.len(),
    }
}

// ---------- rows ----------

/// A row of the tab: the first target's row, whether the targets disagree and which of them hold it.
struct Shared {
    row: Row,
    occurrence: usize,
    holders: Vec<usize>,
    mixed: bool,
}

/// The rows of `kind` any target holds, in stored order: the first target's, then those only a later
/// one holds.
fn shared_rows(font: &Font, scope: Scope, targets: &[usize], kind: RowKind) -> Vec<Value> {
    let mut found: Vec<Shared> = Vec::new();
    for &row_target in targets {
        let mut seen: Vec<(String, usize)> = Vec::new();
        for row in rows::rows_of(font, scope, row_target).into_iter().filter(|r| r.kind == kind) {
            let occurrence = match seen.iter_mut().find(|(k, _)| *k == row.key) {
                Some((_, n)) => {
                    *n += 1;
                    *n
                }
                None => {
                    seen.push((row.key.clone(), 0));
                    0
                }
            };
            match found.iter().position(|f| f.row.key == row.key && f.occurrence == occurrence) {
                Some(at) => {
                    if let Some(f) = found.get_mut(at) {
                        f.holders.push(row_target);
                        f.mixed |= f.row.value != row.value || f.row.enabled != row.enabled;
                    }
                }
                None if found.len() < MAX_SHOWN * 2 => found.push(Shared { row, occurrence, holders: vec![row_target], mixed: false }),
                None => {}
            }
        }
    }
    found.iter().map(|f| row_json(font, scope, f, targets.len())).collect()
}

fn row_json(font: &Font, scope: Scope, f: &Shared, of: usize) -> Value {
    let row = &f.row;
    let mut editor_json = Map::new();
    let (label, removable, spec, warnings, refusal) = match row.kind {
        RowKind::Field => {
            let field = fields::field(scope, &row.key);
            let spec = editor::field_editor(scope, &row.key, matches!(row.value, PlistValue::Number(_)));
            let refusal = field.and_then(|fl| fv::text(&row.value).and_then(|t| fields::check_text(fl, t).err())).map(|e| e.to_string());
            (field.map_or_else(|| row.key.clone(), |fl| fl.label.to_string()), !field.is_some_and(|fl| fl.built_in), spec, Vec::new(), refusal)
        }
        RowKind::Param => {
            let spec = editor::param_editor(font, scope, &row.key, &row.value);
            let refusal = catalog::lookup(&row.key)
                .and_then(|c| fv::check_scope(c, scope).and_then(|()| fv::check(c, &row.value).map(|_| ())).err())
                .map(|e| e.to_string());
            (row.key.clone(), true, spec, unknown_names(font, &row.key, &row.value), refusal)
        }
    };
    fill_editor(&mut editor_json, &spec);
    if spec.kind == EditorKind::Languages || spec.kind == EditorKind::Localized {
        let languages = match &row.value {
            PlistValue::Dict(d) => d.entries.iter().map(|(k, v)| json!({"language": k.as_str(), "value": v.as_str().unwrap_or_default()})).collect(),
            other => fv::localized(other)
                .map(|l| l.into_iter().map(|(language, value)| json!({"language": language, "value": value})).collect())
                .unwrap_or_else(|| vec![json!({"language": glyphcraft_model::DEFAULT_LANGUAGE, "value": fv::text(other).unwrap_or_default()})]),
        };
        editor_json.insert("languages".into(), Value::Array(languages));
    }
    let value = if f.mixed { Value::Null } else { json_value(row) };
    let mut out = json!({
        "kind": if row.kind == RowKind::Field { "field" } else { "param" },
        "key": row.key,
        "label": label,
        "occurrence": f.occurrence,
        "enabled": row.enabled,
        "removable": removable,
        "mixed": f.mixed,
        "value": value,
        "editor": editor_json,
        "warnings": warnings,
    });
    if f.holders.len() < of {
        set(&mut out, "holders", json!(f.holders));
    }
    if let Some(r) = refusal {
        set(&mut out, "refusal", json!(r));
    }
    out
}

fn set(object: &mut Value, key: &str, value: Value) {
    if let Some(o) = object.as_object_mut() {
        o.insert(key.to_string(), value);
    }
}

fn json_value(row: &Row) -> Value {
    rows::row_json(row).get("value").cloned().unwrap_or(Value::Null)
}

fn fill_editor(out: &mut Map<String, Value>, spec: &EditorSpec) {
    out.insert("kind".into(), json!(spec.kind.name()));
    if !spec.choices.is_empty() {
        out.insert("choices".into(), json!(spec.choices));
    }
    if let Some(d) = spec.dialog {
        out.insert("dialog".into(), json!(d));
    }
}

/// The names in the value of the parameter `name` that the font lacks, as one sentence.
fn unknown_names(font: &Font, name: &str, value: &PlistValue) -> Vec<String> {
    let (listed, count) = names::unknown(font, name, value);
    if count == 0 {
        return Vec::new();
    }
    let what = match names::names_of(name) {
        Names::Axis => "axis",
        Names::Master => "master",
        _ => "glyph",
    };
    let more = count.saturating_sub(listed.len());
    let rest = if more > 0 { format!(" and {more} more") } else { String::new() };
    vec![format!("the font has no {what} named {}{rest}", listed.join(", "))]
}

// ---------- built-in rows ----------

fn builtin_keys(scope: Scope) -> &'static [&'static str] {
    match scope {
        Scope::Font => &["familyName", "unitsPerEm", "versionMajor", "versionMinor", "date"],
        Scope::Master => &["name"],
        Scope::Instance => &["name", "weightClass", "widthClass"],
    }
}

/// The always-shown fields of the tab. An instance's class reads as a number even when the source
/// states a name or none; its flags and style link follow.
fn builtin_rows(font: &Font, scope: Scope, targets: &[usize]) -> Vec<Value> {
    let first = targets.first().copied().unwrap_or(0);
    let mut out = Vec::new();
    for key in builtin_keys(scope) {
        let value_at = |at: usize| -> Option<Value> {
            match (scope, *key) {
                (Scope::Instance, "weightClass") => {
                    font.instances.get(at).map(|i| editor::weight_class(i.weight_class.as_ref()).map_or(Value::Null, |n| json!(n)))
                }
                (Scope::Instance, "widthClass") => {
                    font.instances.get(at).map(|i| editor::width_class(i.width_class.as_ref()).map_or(Value::Null, |n| json!(n)))
                }
                _ => rows::builtin_row(font, scope, at, key).map(|r| json_value(&r)),
            }
        };
        let Some(value) = value_at(first) else { continue };
        let mixed = targets.iter().skip(1).any(|at| value_at(*at).is_none_or(|v| v != value));
        let number = value.is_number();
        let spec = editor::field_editor(scope, key, number);
        let field = fields::field(scope, key);
        let refusal = field.and_then(|f| value_text(&value).and_then(|t| fields::check_text(f, &t).err())).map(|e| e.to_string());
        out.push(simple_row(key, field.map_or(key, |f| f.label), &spec, if mixed { Value::Null } else { value }, mixed, refusal));
    }
    if scope == Scope::Instance {
        out.extend(instance_flags(font, targets));
    }
    out
}

fn value_text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn simple_row(key: &str, label: &str, spec: &EditorSpec, value: Value, mixed: bool, refusal: Option<String>) -> Value {
    let mut editor_json = Map::new();
    fill_editor(&mut editor_json, spec);
    let mut out = json!({
        "kind": "field", "key": key, "label": label, "occurrence": 0, "enabled": true, "removable": false,
        "mixed": mixed, "value": value, "editor": editor_json, "warnings": [],
    });
    if let Some(r) = refusal {
        set(&mut out, "refusal", json!(r));
    }
    out
}

/// Active, Bold, Italic and the style link of the Exports tab; the last three belong to static
/// instances, so they show when the first target is one.
fn instance_flags(font: &Font, targets: &[usize]) -> Vec<Value> {
    let all: Vec<&glyphcraft_model::Instance> = targets.iter().filter_map(|i| font.instances.get(*i)).collect();
    let statics: Vec<&glyphcraft_model::Instance> = all.iter().copied().filter(|i| i.kind.as_deref() != Some("variable")).collect();
    let differs = |list: &[&glyphcraft_model::Instance], f: &dyn Fn(&glyphcraft_model::Instance) -> Value| {
        let first = list.first().map(|i| f(i));
        list.iter().skip(1).any(|i| Some(f(i)) != first)
    };
    let mut out = Vec::new();
    let mut flag =
        |key: &str, label: &str, list: &[&glyphcraft_model::Instance], f: &dyn Fn(&glyphcraft_model::Instance) -> Value, kind: EditorKind| {
            let Some(first) = list.first() else { return };
            let mixed = differs(list, f);
            let spec = EditorSpec { kind, choices: Vec::new(), dialog: None };
            out.push(simple_row(key, label, &spec, if mixed { Value::Null } else { f(first) }, mixed, None));
        };
    flag("exports", "Active", &all, &|i| json!(i.exports), EditorKind::Bool);
    flag("isBold", "Bold", &statics, &|i| json!(i.is_bold), EditorKind::Bool);
    flag("isItalic", "Italic", &statics, &|i| json!(i.is_italic), EditorKind::Bool);
    flag("linkStyle", "Link Style", &statics, &|i| json!(i.link_style.clone().unwrap_or_default()), EditorKind::Text);
    out
}

// ---------- sections ----------

/// The value every target shares, or `None` when they differ.
fn shared(mut values: impl Iterator<Item = f64>) -> Option<f64> {
    let first = values.next()?;
    values.all(|v| v.to_bits() == first.to_bits()).then_some(first)
}

fn axes(font: &Font, scope: Scope, targets: &[usize]) -> Value {
    let location = |at: usize| match scope {
        Scope::Master => font.masters.get(at).map(|m| m.location.as_slice()),
        _ => font.instances.get(at).map(|i| i.location.as_slice()),
    };
    font.axes
        .iter()
        .take(MAX_SHOWN)
        .enumerate()
        .map(|(i, a)| {
            let value = shared(targets.iter().filter_map(|t| location(*t)).map(|l| design_value(l, i)));
            json!({"name": a.name, "tag": a.tag, "value": value, "mixed": value.is_none() && !targets.is_empty()})
        })
        .collect()
}

/// The metrics, stems and number values of the selected masters, and how many entries were left out.
fn master_sections(font: &Font, targets: &[usize]) -> (Value, Value, Value, usize) {
    let chosen: Vec<_> = targets.iter().filter_map(|i| font.masters.get(*i)).collect();
    let metrics = font
        .metrics
        .iter()
        .take(MAX_METRIC_DEFS.min(MAX_SHOWN))
        .enumerate()
        .map(|(at, def)| {
            let value = |m: &&glyphcraft_model::Master| m.metric_values.get(at).copied().unwrap_or_default();
            let position = shared(chosen.iter().map(|m| value(m).pos));
            let zone = shared(chosen.iter().map(|m| value(m).over));
            let angle = def.kind == metric::ITALIC_ANGLE;
            json!({
                "index": at, "kind": def.kind, "name": def.name, "scope": def.filter.clone().unwrap_or_default(),
                "position": position, "zone": if angle { Value::Null } else { json!(zone) },
                "mixed": position.is_none() || (!angle && zone.is_none()), "angle": angle,
            })
        })
        .collect();
    let stems = font
        .stems
        .iter()
        .take(MAX_STEM_DEFS.min(MAX_SHOWN))
        .enumerate()
        .map(|(at, def)| {
            let value = shared(chosen.iter().map(|m| m.stem_values.get(at).copied().unwrap_or_default()));
            json!({"index": at, "name": def.name, "horizontal": def.horizontal, "scope": def.filter.clone().unwrap_or_default(), "value": value, "mixed": value.is_none()})
        })
        .collect();
    let numbers = font
        .numbers
        .iter()
        .take(MAX_SHOWN)
        .enumerate()
        .map(|(at, n)| {
            let value = shared(chosen.iter().map(|m| m.number_values.get(at).copied().unwrap_or_default()));
            json!({"index": at, "name": n.name, "value": value, "mixed": value.is_none()})
        })
        .collect();
    let cut =
        font.metrics.len().saturating_sub(MAX_SHOWN) + font.stems.len().saturating_sub(MAX_SHOWN) + font.numbers.len().saturating_sub(MAX_SHOWN);
    (metrics, stems, numbers, cut)
}

// ---------- candidate checks ----------

/// What the value of one `check` entry would be refused with.
fn refusal_of(p: &Params, scope: Scope, entry: &Value) -> Result<Value> {
    let key = entry.get("key").and_then(Value::as_str).ok_or_else(|| p.bad("each `check` entry needs a `key`"))?;
    let candidate = entry.get("value").ok_or_else(|| p.bad(format!("`check` entry `{key}` needs a `value`")))?;
    let field = match entry.get("kind").and_then(Value::as_str) {
        Some("field") => true,
        Some("param") => false,
        None => fields::field(scope, key).is_some(),
        Some(other) => return Err(p.bad(format!("`kind` is field or param, got `{other}`"))),
    };
    let message: Option<String> = if field {
        match fields::field(scope, key) {
            None => Some(format!("`{key}` is not a field the {} offers", scope.name())),
            Some(f) => match candidate {
                Value::String(t) => fields::check_text(f, t).err().map(|e| e.to_string()),
                Value::Number(n) => fields::check_text(f, &n.to_string()).err().map(|e| e.to_string()),
                Value::Array(_) if f.localizable => None,
                _ => Some(format!("`{key}` takes a text")),
            },
        }
    } else {
        match catalog::lookup(key) {
            None => None,
            Some(spec) => fv::check_scope(spec, scope)
                .and_then(|()| fv::from_json(key, candidate))
                .and_then(|v| fv::check(spec, &v).map(|_| ()))
                .err()
                .map(|e| e.to_string()),
        }
    };
    Ok(json!({"key": key, "message": message}))
}
