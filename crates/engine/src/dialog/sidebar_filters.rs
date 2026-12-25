//! The dialogs of Font View's sidebar: the Smart Filter Editor, the List Filter Editor and Missing Glyphs.
//!
//! | Dialog | Runs | Fields |
//! |---|---|---|
//! | `dialog.smartFilterEditor` | `fontView.editFilter` (with `filter`), `fontView.addSmartFilter` (new) | name, the rule tree ([`common::field`]) |
//! | `dialog.listFilterEditor` | `fontView.editFilter` (with `filter`), `fontView.addListFilter` (new) | name, glyph names |
//! | `dialog.newFilterFolder`, `dialog.filterFolder` | `fontView.addFilterFolder`, `fontView.editFilter` | name |
//! | `dialog.missingGlyphs` | `fontView.generateMissingGlyphs` | the missing glyphs to add (`fontView.listMissingGlyphs`) |
//!
//! The filter editors run nothing until OK, which runs the command once; filters live in the user settings, so Cancel
//! leaves them as they were. The editor of a stored filter opens with its `filter` path and reads the stored name and
//! rules or names itself; values given with it take their place. `dialog.describe {dialog}` gives the editor of a
//! stored filter, `dialog.describe {command: fontView.addSmartFilter | addListFilter}` the editor of a new one.
//!
//! Missing Glyphs opens with the sidebar `entry` whose missing glyphs it lists, every one selected, so Generate right
//! away adds them all. Each change previews the new glyphs; Generate is one undo step and Cancel puts back the font the
//! dialog opened on.

use crate::Session;
use crate::settings::Reserved;
use glyphcraft_glyphquery::{Filter, RuleTree, default_filters};
use serde_json::{Map, Value, json};

use super::common::{self, tidy};
use super::fields::{Field, MAX_LIST_ROWS};
use super::spec::{DialogSpec, Fields, Shaped};

/// The dialog of a smart filter, new or stored.
pub const SMART: &str = "dialog.smartFilterEditor";
/// The dialog of a list filter, new or stored.
pub const LIST: &str = "dialog.listFilterEditor";
/// The name of a new folder of filters.
pub const NEW_FOLDER: &str = "dialog.newFilterFolder";
/// The name of a stored folder.
pub const FOLDER: &str = "dialog.filterFolder";
/// The dialog of a sidebar entry's missing glyphs.
pub const MISSING: &str = "dialog.missingGlyphs";

/// Longest name the field takes, in characters (the engine counts at most 256 bytes).
const NAME_CHARS: usize = 256;
/// Longest text of names the field takes, in characters.
const NAMES_CHARS: usize = 1 << 20;
/// Lines the names box shows.
const NAMES_LINES: usize = 10;

/// Most parts a sidebar path has, and the longest part in bytes.
const MAX_PATH_SEGMENTS: usize = 16;
const MAX_SEGMENT_BYTES: usize = 256;
/// Most numbered names tried for a new filter.
const MAX_FILTERS: usize = 1024;

const NAME_DOC: &str = "The filter's name in the sidebar; unique within its folder";
const RULES_DOC: &str = "The rules a glyph must match: each group matches when all, any or none of its rows match";
const NAMES_DOC: &str = "The glyphs the filter shows, in this order, separated by spaces or line breaks; names the font lacks are allowed";

// The editor of a stored filter comes first: `dialog.open {dialog}` finds it by the id both share.
pub const SPECS: &[DialogSpec] = &[
    DialogSpec::new(SMART, "Smart Filter", "fontView.editFilter", Fields::Shaped(Shaped { fields: edit_smart_fields, given, params, link }))
        .run_on_ok(),
    DialogSpec::new(SMART, "New Smart Filter", "fontView.addSmartFilter", Fields::Shaped(Shaped { fields: new_smart_fields, given, params, link }))
        .run_on_ok(),
    DialogSpec::new(
        LIST,
        "List Filter",
        "fontView.editFilter",
        Fields::Shaped(Shaped { fields: edit_list_fields, given: edit_list_given, params: list_params, link }),
    )
    .run_on_ok(),
    DialogSpec::new(
        LIST,
        "New List Filter",
        "fontView.addListFilter",
        Fields::Shaped(Shaped { fields: new_list_fields, given: new_list_given, params: list_params, link }),
    )
    .run_on_ok(),
    DialogSpec::new(
        NEW_FOLDER,
        "New Folder",
        "fontView.addFilterFolder",
        Fields::Shaped(Shaped { fields: new_folder_fields, given: folder_given, params: list_params, link }),
    )
    .run_on_ok(),
    DialogSpec::new(
        FOLDER,
        "Folder",
        "fontView.editFilter",
        Fields::Shaped(Shaped { fields: folder_fields, given: folder_given, params: list_params, link }),
    )
    .run_on_ok(),
    DialogSpec::new(MISSING, "Missing Glyphs", "fontView.generateMissingGlyphs", Fields::Targeted(missing_fields)).buttons("Generate", ""),
];

// ── The stored filters ──

/// The Filters section as the engine reads it: the stored tree, else the built-in filters.
fn stored(s: &Session) -> Vec<Filter> {
    s.settings().reserved::<Vec<Filter>>(Reserved::Filters).ok().flatten().unwrap_or_else(default_filters)
}

/// The stored filter at the sidebar path `filter` (`filters/Folder/Name`); `kind` names the filter kind in the message.
fn stored_filter(s: &Session, filter: &Value, kind: &str) -> Result<Filter, String> {
    let path = path_of(filter).ok_or_else(|| format!("`filter` is the path of a {kind} filter, such as filters/Name"))?;
    crate::cmd::font_view::filter_named(s, &path).ok_or_else(|| format!("there is no filter `{}`", path.join("/")))
}

/// `base`, or `base 2`, `base 3`…: the first name no top-level filter of the settings or the font has.
fn unique_filter_name(s: &Session, base: &str) -> String {
    let of_font = s.font().map(crate::cmd::font_view::font_filters).unwrap_or_default();
    let taken: Vec<String> = stored(s).iter().chain(&of_font).map(|f| f.name().to_string()).collect();
    unique_name(&taken, base)
}

fn name_field(name: &str) -> Field {
    Field { default: json!(name), ..Field::text("name", "Name", NAME_CHARS, NAME_DOC) }
}

// ── Smart filters ──

fn smart_fields(name: &str, rules: Value) -> Vec<Field> {
    vec![name_field(name), common::field("rules", "Rules", rules, RULES_DOC)]
}

fn new_smart_fields(s: &Session) -> Vec<Field> {
    // A new filter starts with one rule every glyph matches, as the command gives it.
    smart_fields(&unique_filter_name(s, "New Filter"), RuleTree::starter().to_json())
}

fn edit_smart_fields(_: &Session) -> Vec<Field> {
    smart_fields("", json!({"all": []}))
}

/// Field values from `{filter?, folder?, name?, rules?}`: a stored filter's name and rules unless they are given; the
/// filter and folder pass through.
fn given(s: &Session, p: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let mut out = p.clone();
    let Some(filter) = p.get("filter") else { return Ok(out) };
    let Filter::Smart { name, rules } = stored_filter(s, filter, "smart")? else {
        return Err(format!("`{}` is not a smart filter", path_of(filter).unwrap_or_default().join("/")));
    };
    out.entry("name").or_insert_with(|| json!(name));
    out.entry("rules").or_insert_with(|| rules.to_json());
    Ok(out)
}

/// `{name, rules}` from the field values. The rule field's check capped the tree's depth, so `tidy` recurses within it.
fn params(v: &Map<String, Value>) -> Map<String, Value> {
    let mut out = v.clone();
    if let Some(rules) = out.get_mut("rules") {
        tidy(rules);
    }
    out
}

fn link(_: &mut Map<String, Value>, _: &str) {}

// ── List filters ──

fn list_fields(name: &str, names: &str) -> Vec<Field> {
    vec![name_field(name), Field { default: json!(names), ..Field::text_area("glyphs", "Glyph Names", NAMES_CHARS, NAMES_LINES, NAMES_DOC) }]
}

/// Glyph names as one text: a list joined by spaces, or the text itself.
fn joined(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(l)) => l.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "),
        _ => String::new(),
    }
}

/// `p` with glyph names given as a list, such as Font View's selection, as the text the field holds.
fn names_as_text(p: &Map<String, Value>) -> Map<String, Value> {
    let mut out = p.clone();
    if out.get("glyphs").is_some_and(Value::is_array) {
        let text = joined(out.get("glyphs"));
        out.insert("glyphs".into(), json!(text));
    }
    out
}

fn edit_list_fields(_: &Session) -> Vec<Field> {
    list_fields("", "")
}

fn new_list_fields(s: &Session) -> Vec<Field> {
    list_fields(&unique_filter_name(s, "New List"), "")
}

fn new_list_given(_: &Session, p: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    Ok(names_as_text(p))
}

/// Field values from `{filter, name?, glyphs?}`: the stored filter's name and glyphs unless they are given.
fn edit_list_given(s: &Session, p: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let filter =
        p.get("filter").ok_or("give `filter`: the path of the list filter to edit, such as filters/Name; fontView.addListFilter makes a new one")?;
    let Filter::List { name, glyphs } = stored_filter(s, filter, "list")? else {
        return Err(format!("`{}` is not a list filter", path_of(filter).unwrap_or_default().join("/")));
    };
    let mut out = names_as_text(p);
    out.entry("name").or_insert_with(|| json!(name));
    out.entry("glyphs").or_insert_with(|| json!(glyphs.join(" ")));
    Ok(out)
}

fn list_params(v: &Map<String, Value>) -> Map<String, Value> {
    v.clone()
}

// ── Folders ──

fn new_folder_fields(s: &Session) -> Vec<Field> {
    vec![name_field(&unique_filter_name(s, "New Folder"))]
}

fn folder_fields(_: &Session) -> Vec<Field> {
    vec![name_field("")]
}

/// Field values from `{filter?, parent?, name?}`: the stored name of `filter` unless one is given.
fn folder_given(s: &Session, p: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let mut out = p.clone();
    if let Some(filter) = p.get("filter") {
        let stored = stored_filter(s, filter, "folder")?;
        if !matches!(stored, Filter::Folder { .. }) {
            return Err(format!("`{}` is not a folder", path_of(filter).unwrap_or_default().join("/")));
        }
        out.entry("name").or_insert_with(|| json!(stored.name()));
    }
    Ok(out)
}

// ── Missing glyphs ──

fn missing_fields(s: &mut Session, targets: &Map<String, Value>) -> Result<Vec<Field>, String> {
    let entry = targets.get("entry").cloned().ok_or("give `entry`: the sidebar entry whose missing glyphs to list, such as languages/latin/de")?;
    let listed = s.execute("fontView.listMissingGlyphs", &json!({"entry": entry})).map_err(|e| e.to_string())?;
    let names: Vec<String> = listed
        .get("missing")
        .and_then(Value::as_array)
        .map(|l| l.iter().filter_map(Value::as_str).take(MAX_LIST_ROWS).map(str::to_string).collect())
        .unwrap_or_default();
    if names.is_empty() {
        return Err(format!("the font has every glyph `{}` expects", entry.as_str().map_or_else(|| entry.to_string(), str::to_string)));
    }
    Ok(vec![Field::select_list("glyphs", "Glyphs", names.clone(), &names, "The missing glyphs to add")])
}

/// A sidebar path given as text (`filters/Folder/Name`) or as a list of parts.
fn path_of(v: &Value) -> Option<Vec<String>> {
    let parts: Vec<String> = match v {
        Value::String(s) => s.split('/').map(str::to_string).collect(),
        Value::Array(items) if items.len() <= MAX_PATH_SEGMENTS => items.iter().map(|i| i.as_str().map(str::to_string)).collect::<Option<_>>()?,
        _ => return None,
    };
    let fits = !parts.is_empty() && parts.len() <= MAX_PATH_SEGMENTS && parts.iter().all(|p| !p.is_empty() && p.len() <= MAX_SEGMENT_BYTES);
    fits.then_some(parts)
}

/// `base`, or `base 2`, `base 3`…: the first of them not in `taken`.
pub(crate) fn unique_name(taken: &[String], base: &str) -> String {
    (1..=MAX_FILTERS + 1)
        .map(|n| if n == 1 { base.to_string() } else { format!("{base} {n}") })
        .find(|n| !taken.contains(n))
        .unwrap_or_else(|| base.to_string())
}
