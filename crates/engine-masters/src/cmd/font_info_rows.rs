//! `font.info.rows`: the rows of the Font, Masters and Exports tabs of Font Info with the editor each
//! value takes, mixed values over several targets and the refusal a value gets, as one query (H3.q.6).
//!
//! The window's models (`app/models/font_info.rs`, `font_masters.rs`, `font_exports.rs`) draw what
//! this answers. The editor kinds come from `glyphcraft_fontinfo::editor`.

use std::collections::HashSet;

use glyphcraft_fontinfo::editor::{self, EditorKind, EditorSpec};
use glyphcraft_fontinfo::rows::{self, Row, RowKind};
use glyphcraft_fontinfo::{MAX_METRIC_DEFS, MAX_STEM_DEFS, Names, Scope, catalog, fields, names, value as fv, warnings as warn};
use glyphcraft_geom::Several;
use glyphcraft_model::param_names::catalogue_name;
use glyphcraft_model::plist::{Num, Value as PlistValue};
use glyphcraft_model::{Font, Instance, metric};
use serde_json::{Map, Value, json};

use super::font_fields::{localized_value, scope_of, targets_of};
use super::*;
use crate::params::Params;

/// Most rows, axes, metrics, stems or numbers one section lists; the rest are counted in `more`.
const MAX_SHOWN: usize = 256;
/// Most field warnings one reply gives, over all targets.
const MAX_FIELD_WARNINGS: usize = 32;

/// The categories a metric may take: the format's spelling and the label a metric without a name
/// shows. The empty category is a metric known only by its name.
const METRIC_CATEGORIES: [(&str, &str); 10] = [
    (metric::ASCENDER, "Ascender"),
    (metric::CAP_HEIGHT, "Cap Height"),
    ("slant height", "Slant Height"),
    (metric::X_HEIGHT, "x-Height"),
    ("midHeight", "Mid Height"),
    ("bodyHeight", "Body Height"),
    (metric::DESCENDER, "Descender"),
    (metric::BASELINE, "Baseline"),
    (metric::ITALIC_ANGLE, "Italic Angle"),
    ("", "None (named only)"),
];

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "font.info.rows",
        "Get Font Info Rows",
        [],
        None,
        "{scope: 'font'|'master'|'instance', targets?: [id|name|index] (default: the first master or instance; ignored for the font), check?: [{key: string, kind?: 'field'|'param', value}]} the rows of the Font tab (scope font), the Masters tab (master) or the Exports tab (instance) as the tab shows them → {scope, targets: [index], general: [row], params: [row], axes?: [{name, tag, value, range, mixed}] (exports: the static targets; none when the first is a variable font setting), metrics? (each with its label: its name, else its category's; ranges: {position, zone}), stems?, numbers? (masters; each with its range), more: count of rows left out, refusals?: [{key, message}]}. A range is {least, most, none?: true (some have no number)}, null where the numbers do not differ. Row: {kind: 'field'|'param', key, label, occurrence (among rows of that key, from 0), enabled, removable, mixed (the targets that hold it disagree), holders? (the targets that hold it, when others lack it), value (null when mixed), range? (of numbers that differ, or that some targets lack), editor: {kind: bool|number|text|lines|menu|multiMenu|master|axis|dict|localized|languages|dialog|code|summary, choices?, dialog?, languages?: [{language, value}], on?: [text] (the items a multiMenu has on, spelled as its choices), master?: id (the master a master menu names)}, warnings: [text] (also the cautions font.info.set and font.instance.set give for the built-in fields), refusal?: text (why the stored value fails its check), unknown?: true (a param the catalogue does not list: it is kept and saved, and no export reads it)}. The Masters tab lists no added fields; the Exports tab's classes, Bold, Italic and Link Style read the static targets and do not show when the first target is a variable font setting. `check` asks what each candidate value would be refused with: message is null when accepted",
        has_doc,
        rows_query
    ).own_text(const { &["value"] })]
}

fn rows_query(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("font.info.rows", p)?;
    let font = s.font()?;
    let scope = scope_of(&p)?;
    let targets: Vec<usize> = if scope == Scope::Font {
        vec![0]
    } else if p.get("targets").is_some() {
        // The tab reads its selection in list order: the first target is the topmost one.
        let mut all = targets_of(&p, font, scope, "targets")?;
        all.sort_unstable();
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
    // The Masters tab shows a master's name and its parameters, not the properties a file may store.
    let mut cut = 0usize;
    if scope != Scope::Master {
        let (rows, left_out) = shared_rows(font, scope, &targets, RowKind::Field);
        general.extend(rows);
        cut += left_out;
    }
    let general = shown(general);
    let (params, left_out) = shared_rows(font, scope, &targets, RowKind::Param);
    let params = shown(params);
    more += cut + left_out;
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
    /// The number each holder has.
    numbers: Vec<Option<f64>>,
}

/// The rows of `kind` any target holds, in stored order: the first target's, then those only a later
/// one holds; and how many rows past the most it compares it left out.
fn shared_rows(font: &Font, scope: Scope, targets: &[usize], kind: RowKind) -> (Vec<Value>, usize) {
    let mut found: Vec<Shared> = Vec::new();
    let mut left_out: HashSet<(String, usize)> = HashSet::new();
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
                        f.mixed |= f.row.value != row.value;
                        f.numbers.push(number_of(&row.value));
                    }
                }
                None if found.len() < MAX_SHOWN * 2 => {
                    let numbers = vec![number_of(&row.value)];
                    found.push(Shared { row, occurrence, holders: vec![row_target], mixed: false, numbers });
                }
                None => {
                    left_out.insert((row.key, occurrence));
                }
            }
        }
    }
    (found.iter().map(|f| row_json(font, scope, f, targets.len())).collect(), left_out.len())
}

fn row_json(font: &Font, scope: Scope, f: &Shared, of: usize) -> Value {
    let row = &f.row;
    let mut editor_json = Map::new();
    let (label, removable, mut spec, warnings, refusal) = match row.kind {
        RowKind::Field => {
            let field = fields::field(scope, &row.key);
            let spec = match field {
                Some(_) => editor::field_editor(scope, &row.key, matches!(row.value, PlistValue::Number(_))),
                // A key the scope does not list: one text per language when it is stored that way.
                None if matches!(row.value, PlistValue::Dict(_)) => EditorSpec { kind: EditorKind::Languages, choices: Vec::new(), dialog: None },
                None => EditorSpec { kind: EditorKind::Text, choices: Vec::new(), dialog: None },
            };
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
    let picked = if row.kind == RowKind::Param { chosen(font, row, &mut spec) } else { None };
    fill_editor(&mut editor_json, &spec);
    if let Some((key, value)) = picked {
        editor_json.insert(key.into(), value);
    }
    if spec.kind == EditorKind::Languages || spec.kind == EditorKind::Localized {
        let languages = match &row.value {
            PlistValue::Dict(d) => {
                d.entries.iter().take(MAX_SHOWN).map(|(k, v)| json!({"language": k.as_str(), "value": plain_text(v).unwrap_or_default()})).collect()
            }
            other => fv::localized(other)
                .map(|l| l.into_iter().take(MAX_SHOWN).map(|(language, value)| json!({"language": language, "value": value})).collect())
                .unwrap_or_else(|| vec![json!({"language": glyphcraft_model::DEFAULT_LANGUAGE, "value": plain_text(other).unwrap_or_default()})]),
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
    // Only numbers have a range: one text among them leaves it out.
    if spec.kind == EditorKind::Number && f.numbers.iter().all(Option::is_some) {
        let lacking = (f.holders.len() < of).then_some(None);
        if let Some(range) = Several::differing(f.numbers.iter().copied().chain(lacking)) {
            set(&mut out, "range", json!(range));
        }
    }
    if f.holders.len() < of {
        set(&mut out, "holders", json!(f.holders));
    }
    if row.kind == RowKind::Param && catalog::lookup(&row.key).or_else(|| catalog::lookup(&catalogue_name(&row.key))).is_none() {
        set(&mut out, "unknown", json!(true));
    }
    if let Some(r) = refusal {
        set(&mut out, "refusal", json!(r));
    }
    out
}

/// What a master menu or a multi-choice menu has chosen: the id of the master the value names (the
/// value as stored when it names none), or the listed items, each spelled as the choice it matches.
/// A value that reads as no list leaves a multi-choice menu as a summary.
fn chosen(font: &Font, row: &Row, spec: &mut EditorSpec) -> Option<(&'static str, Value)> {
    match spec.kind {
        EditorKind::Master => {
            let text = plain_text(&row.value).unwrap_or_default();
            let id = font.masters.iter().find(|m| m.id == text || m.name == text).map_or(text, |m| m.id.clone());
            Some(("master", json!(id)))
        }
        EditorKind::MultiMenu => {
            let on = menu_on(&row.key, &row.value, &spec.choices);
            if on.is_none() {
                *spec = EditorSpec { kind: EditorKind::Summary, choices: Vec::new(), dialog: spec.dialog };
            }
            on.map(|on| ("on", json!(on)))
        }
        _ => None,
    }
}

/// The items a multi-choice menu has on: master names from a list or a comma-separated text, the
/// lines of a list matched to the choices ignoring case, or the items of a list stored as numbers.
fn menu_on(key: &str, value: &PlistValue, choices: &[String]) -> Option<Vec<String>> {
    let items: Vec<String> = if matches!(names::names_of(key), Names::Master) {
        match value {
            PlistValue::String(s) => s.as_str().split([',', '\n']).map(str::trim).filter(|n| !n.is_empty()).map(str::to_string).collect(),
            other => fv::lines(other)?.into_iter().map(|n| n.trim().to_string()).collect(),
        }
    } else if let Some(lines) = fv::lines(value) {
        lines
            .into_iter()
            .map(|item| choices.iter().find(|c| c.eq_ignore_ascii_case(item.trim())).cloned().unwrap_or_else(|| item.trim().to_string()))
            .collect()
    } else {
        let PlistValue::Array(a) = value else { return None };
        a.items.iter().take(MAX_SHOWN).filter_map(plain_text).collect()
    };
    Some(items.into_iter().take(MAX_SHOWN).collect())
}

/// The number a value is, also one stored as a text.
fn number_of(value: &PlistValue) -> Option<f64> {
    match value {
        PlistValue::String(_) | PlistValue::Number(_) => plain_text(value)?.trim().parse().ok().filter(|n: &f64| n.is_finite()),
        _ => None,
    }
}

/// A text, a number or a flag as one line of text; `None` for other values.
fn plain_text(value: &PlistValue) -> Option<String> {
    match value {
        PlistValue::String(s) => Some(s.as_str().to_string()),
        PlistValue::Number(n) => Some(match n.value() {
            Num::Int(i) => i.to_string(),
            Num::Float(f) => f.to_string(),
        }),
        PlistValue::Bool(b) => Some(if *b { "1".into() } else { "0".into() }),
        _ => None,
    }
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
/// states a name or none; its flags and style link follow. The classes read the static instances
/// among the targets and do not show when the first target is a variable font setting, whose
/// style name field is labelled Name.
fn builtin_rows(font: &Font, scope: Scope, targets: &[usize]) -> Vec<Value> {
    let warnings = field_warnings(font, scope, targets);
    let variable_first = scope == Scope::Instance && targets.first().and_then(|i| font.instances.get(*i)).is_some_and(is_variable);
    let statics: Vec<usize> = targets.iter().copied().filter(|i| font.instances.get(*i).is_some_and(|x| !is_variable(x))).collect();
    let mut out = Vec::new();
    for key in builtin_keys(scope) {
        let static_only = scope == Scope::Instance && *key != "name";
        if static_only && variable_first {
            continue;
        }
        let over: &[usize] = if static_only { &statics } else { targets };
        let Some(&first) = over.first() else { continue };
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
        let mixed = over.iter().skip(1).any(|at| value_at(*at).is_none_or(|v| v != value));
        let number = value.is_number();
        let spec = editor::field_editor(scope, key, number);
        let field = fields::field(scope, key);
        let refusal = field.and_then(|f| value_text(&value).and_then(|t| fields::check_text(f, &t).err())).map(|e| e.to_string());
        let label = if variable_first && *key == "name" { "Name" } else { field.map_or(*key, |f| f.label) };
        let range = if mixed { Several::of(over.iter().map(|at| value_at(*at).and_then(|v| v.as_f64()))) } else { None };
        let value = if mixed { Value::Null } else { value };
        let mut row = simple_row(key, label, &spec, value, mixed, refusal, warnings_of(&warnings, key));
        if let Some(range) = range {
            set(&mut row, "range", json!(range));
        }
        out.push(row);
    }
    if scope == Scope::Instance {
        out.extend(instance_flags(font, targets, variable_first, &warnings));
    }
    out
}

fn is_variable(instance: &Instance) -> bool {
    instance.kind.as_deref() == Some("variable")
}

/// The warnings font.info.get and font.instance.list give for the targets' fields, each once, with
/// the key of the row they show under: a style linking warning under Link Style.
fn field_warnings(font: &Font, scope: Scope, targets: &[usize]) -> Vec<(&'static str, String)> {
    let lists: Vec<Vec<warn::Warning>> = match scope {
        Scope::Font => vec![warn::font(font)],
        Scope::Master => Vec::new(),
        Scope::Instance => targets.iter().filter_map(|i| font.instances.get(*i)).map(|inst| warn::instance(font, inst)).collect(),
    };
    let mut out: Vec<(&'static str, String)> = Vec::new();
    for w in lists.into_iter().flatten() {
        if out.len() >= MAX_FIELD_WARNINGS {
            break;
        }
        let key = match w.field {
            "styleName" => "name",
            "styleLinking" => "linkStyle",
            other => other,
        };
        let entry = (key, w.message);
        if !out.contains(&entry) {
            out.push(entry);
        }
    }
    out
}

fn warnings_of(warnings: &[(&'static str, String)], key: &str) -> Vec<String> {
    warnings.iter().filter(|(k, _)| *k == key).map(|(_, m)| m.clone()).collect()
}

fn value_text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn simple_row(key: &str, label: &str, spec: &EditorSpec, value: Value, mixed: bool, refusal: Option<String>, warnings: Vec<String>) -> Value {
    let mut editor_json = Map::new();
    fill_editor(&mut editor_json, spec);
    let mut out = json!({
        "kind": "field", "key": key, "label": label, "occurrence": 0, "enabled": true, "removable": false,
        "mixed": mixed, "value": value, "editor": editor_json, "warnings": warnings,
    });
    if let Some(r) = refusal {
        set(&mut out, "refusal", json!(r));
    }
    out
}

/// Active, Bold, Italic and the style link of the Exports tab; the last three belong to static
/// instances, so they show when the first target is one and read the static targets.
fn instance_flags(font: &Font, targets: &[usize], variable_first: bool, warnings: &[(&'static str, String)]) -> Vec<Value> {
    let all: Vec<&Instance> = targets.iter().filter_map(|i| font.instances.get(*i)).collect();
    let statics: Vec<&Instance> = if variable_first { Vec::new() } else { all.iter().copied().filter(|i| !is_variable(i)).collect() };
    let differs = |list: &[&Instance], f: &dyn Fn(&Instance) -> Value| {
        let first = list.first().map(|i| f(i));
        list.iter().skip(1).any(|i| Some(f(i)) != first)
    };
    let mut out = Vec::new();
    let mut flag = |key: &str, label: &str, list: &[&Instance], f: &dyn Fn(&Instance) -> Value, kind: EditorKind| {
        let Some(first) = list.first() else { return };
        let mixed = differs(list, f);
        let spec = EditorSpec { kind, choices: Vec::new(), dialog: None };
        out.push(simple_row(key, label, &spec, if mixed { Value::Null } else { f(first) }, mixed, None, warnings_of(warnings, key)));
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

/// [`shared`], and how far apart the values are when they differ. A target without a value counts as 0 in the first and as
/// none in the second.
fn told(values: impl Iterator<Item = Option<f64>> + Clone) -> (Option<f64>, Option<Several>) {
    let value = shared(values.clone().map(Option::unwrap_or_default));
    (value, if value.is_none() { Several::of(values) } else { None })
}

/// The coordinates of the targets on each axis. The Exports tab reads its static targets and shows
/// none when the first target is a variable font setting.
fn axes(font: &Font, scope: Scope, targets: &[usize]) -> Value {
    let over: Vec<usize> = match scope {
        Scope::Master => targets.to_vec(),
        _ => {
            if targets.first().and_then(|i| font.instances.get(*i)).is_some_and(is_variable) {
                return Value::Array(Vec::new());
            }
            targets.iter().copied().filter(|i| font.instances.get(*i).is_some_and(|x| !is_variable(x))).collect()
        }
    };
    let location = |at: usize| match scope {
        Scope::Master => font.masters.get(at).map(|m| &m.location),
        _ => font.instances.get(at).map(|i| &i.location),
    };
    font.axes
        .iter()
        .take(MAX_SHOWN)
        .enumerate()
        .map(|(i, a)| {
            let (value, range) = told(over.iter().filter_map(|t| location(*t)).map(|l| Some(l.design(&font.axes, i))));
            json!({"name": a.name, "tag": a.tag, "value": value, "range": range, "mixed": value.is_none() && !over.is_empty()})
        })
        .collect()
}

/// The metrics, stems and number values of the selected masters, and how many entries were left out.
fn master_sections(font: &Font, targets: &[usize]) -> (Value, Value, Value, usize) {
    let chosen: Vec<_> = targets.iter().filter_map(|i| font.masters.get(*i)).collect();
    let metric_limit = MAX_METRIC_DEFS.min(MAX_SHOWN);
    let stem_limit = MAX_STEM_DEFS.min(MAX_SHOWN);
    let metrics = font
        .metrics
        .iter()
        .take(metric_limit)
        .enumerate()
        .map(|(at, def)| {
            let value = |m: &&glyphcraft_model::Master| m.metric_values.on(def.id).copied();
            let (position, heights) = told(chosen.iter().map(|m| Some(value(m)?.pos)));
            let (zone, zones) = told(chosen.iter().map(|m| Some(value(m)?.over)));
            let angle = def.kind == metric::ITALIC_ANGLE;
            json!({
                "index": at, "kind": def.kind, "name": def.name, "label": def.name.clone().unwrap_or_else(|| category_label(&def.kind).to_string()),
                "scope": def.filter.clone().unwrap_or_default(),
                "position": position, "zone": if angle { Value::Null } else { json!(zone) },
                "ranges": {"position": heights, "zone": zones},
                "mixed": position.is_none() || (!angle && zone.is_none()), "angle": angle,
            })
        })
        .collect();
    let stems = font
        .stems
        .iter()
        .take(stem_limit)
        .enumerate()
        .map(|(at, def)| {
            let (value, range) = told(chosen.iter().map(|m| m.stem_values.on(def.id).copied()));
            json!({"index": at, "name": def.name, "horizontal": def.horizontal, "scope": def.filter.clone().unwrap_or_default(), "value": value, "range": range, "mixed": value.is_none()})
        })
        .collect();
    let numbers = font
        .numbers
        .iter()
        .take(MAX_SHOWN)
        .enumerate()
        .map(|(at, n)| {
            let (value, range) = told(chosen.iter().map(|m| m.number_values.on(n.id).copied()));
            json!({"index": at, "name": n.name, "value": value, "range": range, "mixed": value.is_none()})
        })
        .collect();
    let cut =
        font.metrics.len().saturating_sub(metric_limit) + font.stems.len().saturating_sub(stem_limit) + font.numbers.len().saturating_sub(MAX_SHOWN);
    (metrics, stems, numbers, cut)
}

/// The label of a metric category, ignoring case; a category the list lacks shows as stored.
fn category_label(kind: &str) -> &str {
    METRIC_CATEGORIES.iter().find(|(k, _)| k.eq_ignore_ascii_case(kind)).map_or(kind, |(_, label)| *label)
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
                Value::Array(entries) if f.localizable => localized_value(f.key, entries).err(),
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
