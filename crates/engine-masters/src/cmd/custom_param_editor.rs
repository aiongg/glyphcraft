//! `font.customParameters.editor` and `.encode`: the value editors of the custom parameters whose value is a set of
//! bits, the PANOSE digits, a list of records or one of the catalogue's choices, as data a window draws, and the
//! value such an editor's state stores (H11.cp.1).
//!
//! The rules are the window's dialogs' (`dialogs/os2_bits.rs`, `panose.rs`, `record_table.rs`):
//! - fsType stores bit numbers; its usage levels 1, 2 and 3 exclude each other, so checking one clears the others.
//! - codePageRanges stores code page numbers; a stored bit below 64 that a code page stands for reads as that page.
//! - unicodeRanges stores bit numbers 0 to 122.
//! - Values no box shows are kept as they are.
//! - gasp Table is a dictionary from the largest size to its flag bits; meta Table a list of `{tag, data}`
//!   dictionaries; Name Table Entry the text `ID platform encoding language; text`, one record.
//!
//! The value tables are in `glyphcraft_model::param_tables`.

use std::collections::BTreeSet;

use glyphcraft_fontinfo::rows::{self, RowKind};
use glyphcraft_fontinfo::{catalog, value as fv};
use glyphcraft_model::param_tables::{
    CODE_PAGES, FS_TYPE_BITS, FS_TYPE_LEVELS, PANOSE_DIGITS, PANOSE_LATIN_TEXT, PANOSE_LATIN_TEXT_CATEGORIES, PANOSE_VALUES, UNICODE_RANGES,
    code_page_of, panose_value_name,
};
use serde_json::{Map, Value, json};

use super::custom_params::same;
use super::font_fields::{scope_of, target_of};
use super::*;
use crate::params::Params;

/// Most values one bit parameter holds.
const MAX_VALUES: usize = 256;
/// Most records one record table holds.
pub const MAX_RECORDS: usize = 256;
/// Largest magnitude a stored bit or page number may have.
const MAX_NUMBER: f64 = 1.0e9;
/// The `gasp` flag bits with their row keys and labels, in column order.
const GASP_FLAGS: [(i64, &str, &str); 4] = [
    (1, "gridfit", "Grid-fit"),
    (2, "gray", "Smooth"),
    (4, "symmetricGridfit", "Symmetric grid-fit"),
    (8, "symmetricSmoothing", "Symmetric smoothing"),
];
/// The flags of every gasp column.
const GASP_COLUMNS: i64 = 15;
/// The tags a meta Table record takes.
const META_TAGS: [&str; 2] = ["dlng", "slng"];
/// The word columns of a Name Table Entry, in order, before its text.
const NAME_WORDS: [(&str, &str); 4] = [("nameId", "Name ID"), ("platform", "Platform"), ("encoding", "Encoding"), ("language", "Language")];
/// Why a gasp record cannot be stored.
const BAD_SIZE: &str = "a size is a whole number from 0 to 65535, each one once";
/// Why a Name Table Entry cannot be stored.
const BAD_ENTRY: &str = "fill Name ID, Platform, Encoding and Language from the left, one word each";

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "font.customParameters.editor",
            "Describe Custom Parameter Editor",
            [],
            None,
            "{name: string, value?: any, scope?: 'font'|'master'|'instance', target?: id|name|index, index?: integer} the editor of the parameter `name` over `value`, or over the stored value of the `index`th row called `name` (from 0, in any spelling of it, as font.customParameters.list counts) of the font, master or export `scope` and `target` name, or over no value. bits (fsType, codePageRanges, unicodeRanges): {kind, entries: [{value, label, checked, bit?}], kept: [values no box shows], exclusive?: [values of which one at most is checked]}; code pages are listed by page with their bit. panose: {kind, digits: [{label, value, choices: [{value, label}]}]}, the names following the family kind. records (gasp Table, meta Table, Name Table Entry, TTFStems, TTFZones): {kind, table: gasp|meta|nameEntry|stems|zones, columns: [{key, label, kind: number|text|flag|menu, choices?}], rows: [object by column key], blank: row, single: bool (one record, no adding or removing)}; a gasp row also holds `bits`, every flag bit, and a meta, stem or zone row `kept`, its other entries. choice (a catalog parameter with values): {kind, entries: [{value, label, checked}]}. plain: {kind, value} → the editor",
            always,
            editor_query
        ).own_text(const { &["entries", "kept", "rows", "value"] }),
        cmd!(
            query "font.customParameters.encode",
            "Encode Custom Parameter Value",
            [],
            None,
            "{name: string, entries?: [{value, checked}], checked?: [value], kept?: [value], toggle?: {value, checked: bool}, digits?: [integer], rows?: [row], value?: any} the value an editor's state of `name` stores, checked as font.customParameters.set checks it. bits: the checked values (`entries` or `checked`) and `kept`, sorted; `toggle` checks or clears one value first, and checking an fsType usage level clears the other levels. panose: `digits`, missing ones 0. records: `rows` as the editor lists them (gasp sizes whole numbers 0–65535, each once; a Name Table Entry's words filled from the left, one word each). choice and plain: `value` → {value, checked?: [value]} or {error: text}",
            always,
            encode_query
        ).own_text(const { &["checked", "value"] }),
    ]
}

/// Which editor a parameter takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    FsType,
    CodePages,
    UnicodeRanges,
    Panose,
    Gasp,
    TtStems,
    TtZones,
    Meta,
    NameEntry,
    Choice(&'static [&'static str]),
    Plain,
}

/// The editor of `name`, in any spelling the catalogue knows.
fn kind_of(name: &str) -> Kind {
    match catalog::canonical(name).unwrap_or(name) {
        "fsType" => Kind::FsType,
        "codePageRanges" => Kind::CodePages,
        "unicodeRanges" => Kind::UnicodeRanges,
        "panose" => Kind::Panose,
        "gasp Table" => Kind::Gasp,
        "meta Table" => Kind::Meta,
        "Name Table Entry" => Kind::NameEntry,
        "TTFStems" => Kind::TtStems,
        "TTFZones" => Kind::TtZones,
        _ => catalog::lookup(name).filter(|s| !s.choices.is_empty()).map_or(Kind::Plain, |s| Kind::Choice(s.choices)),
    }
}

fn editor_query(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.customParameters.editor", v)?;
    let name = p.str("name")?;
    let value = match (p.get("value"), p.get("scope")) {
        (Some(value), _) => Some(value.clone()),
        (None, Some(_)) => stored(s, &p, name)?,
        (None, None) => None,
    };
    let value = value.unwrap_or(Value::Null);
    Ok(match kind_of(name) {
        kind @ (Kind::FsType | Kind::CodePages | Kind::UnicodeRanges) => {
            if let Some(why) = too_many("value", &value) {
                return Err(p.bad(why));
            }
            bits_editor(kind, &value)
        }
        Kind::Panose => panose_editor(&value),
        kind @ (Kind::Gasp | Kind::Meta | Kind::NameEntry) => records_editor(&p, kind, &value)?,
        kind @ (Kind::TtStems | Kind::TtZones) => tt_editor(&p, kind, &value)?,
        Kind::Choice(choices) => {
            let entries: Vec<Value> = choices
                .iter()
                .map(|c| {
                    let stored = choice_value(c);
                    json!({"value": stored, "label": c, "checked": same_choice(&stored, &value)})
                })
                .collect();
            json!({"kind": "choice", "entries": entries})
        }
        Kind::Plain => json!({"kind": "plain", "value": value}),
    })
}

/// The stored value of the `index`th row called `name` (any spelling) of the target `p` names, as JSON.
fn stored(s: &Session, p: &Params, name: &str) -> Result<Option<Value>> {
    let font = s.font()?;
    let scope = scope_of(p)?;
    let target = target_of(p, font, scope)?;
    let index = p.opt_int("index", 0, i64::try_from(glyphcraft_fontinfo::MAX_PARAMS_PER_SCOPE).unwrap_or(i64::MAX))?.unwrap_or(0);
    let index = usize::try_from(index).unwrap_or(0);
    let found = rows::rows_of(font, scope, target).into_iter().filter(|r| r.kind == RowKind::Param && same(&r.key, name)).nth(index);
    Ok(found.map(|r| fv::to_json(&r.value)))
}

// ---------- bits ----------

/// The whole numbers of a list value (or of one number); `bit N` reads as N.
fn numbers(value: &Value) -> Vec<i64> {
    let items = match value {
        Value::Array(list) => list.as_slice(),
        Value::Null => &[],
        other => std::slice::from_ref(other),
    };
    let read = |item: &Value| {
        let n = match item {
            Value::Number(n) => n.as_f64(),
            Value::String(text) => text.trim().strip_prefix("bit ").unwrap_or(text.trim()).trim().parse::<f64>().ok(),
            _ => None,
        }?;
        (n.fract() == 0.0 && n.abs() < MAX_NUMBER).then_some(n as i64)
    };
    items.iter().take(MAX_VALUES).filter_map(read).collect()
}

/// Why the list `key` of a bit editor is refused: [`numbers`] would leave out what is past the limit.
fn too_many(key: &str, value: &Value) -> Option<String> {
    let n = value.as_array().map_or(0, Vec::len);
    (n > MAX_VALUES).then(|| format!("`{key}` holds {n} numbers; at most {MAX_VALUES} are allowed"))
}

/// The boxes of a bit parameter: the value each stores, its label and, for a code page, its bit.
fn boxes(kind: Kind) -> Vec<(i64, String, Option<i64>)> {
    match kind {
        Kind::FsType => FS_TYPE_BITS.iter().map(|(bit, label)| (*bit, (*label).to_string(), None)).collect(),
        Kind::CodePages => CODE_PAGES.iter().map(|(page, bit, name)| (*page, format!("{page} {name}"), Some(*bit))).collect(),
        _ => (0i64..).zip(UNICODE_RANGES).map(|(bit, name)| (bit, format!("{bit} {name}"), None)).collect(),
    }
}

/// A stored value as the boxes hold it: a code page's bit reads as the page.
fn read_bit(kind: Kind, value: i64) -> i64 {
    if kind == Kind::CodePages { code_page_of(value) } else { value }
}

fn bits_editor(kind: Kind, value: &Value) -> Value {
    let values: BTreeSet<i64> = numbers(value).into_iter().map(|v| read_bit(kind, v)).collect();
    let boxes = boxes(kind);
    let entries: Vec<Value> = boxes
        .iter()
        .map(|(value, label, bit)| {
            let mut entry = json!({"value": value, "label": label, "checked": values.contains(value)});
            if let (Some(bit), Some(map)) = (bit, entry.as_object_mut()) {
                map.insert("bit".into(), json!(bit));
            }
            entry
        })
        .collect();
    let kept: Vec<i64> = values.iter().copied().filter(|v| !boxes.iter().any(|(b, _, _)| b == v)).collect();
    let mut out = json!({"kind": "bits", "entries": entries, "kept": kept});
    if kind == Kind::FsType
        && let Some(map) = out.as_object_mut()
    {
        map.insert("exclusive".into(), json!(FS_TYPE_LEVELS));
    }
    out
}

/// `values` with `value` checked or not; checking an fsType usage level clears the other levels.
fn toggle(kind: Kind, values: &mut BTreeSet<i64>, value: i64, on: bool) {
    if !on {
        values.remove(&value);
        return;
    }
    if kind == Kind::FsType && FS_TYPE_LEVELS.contains(&value) {
        values.retain(|v| !FS_TYPE_LEVELS.contains(v));
    }
    values.insert(value);
}

/// The value of a bit editor's state, or why it cannot be stored.
fn encode_bits(p: &Params, kind: Kind) -> Result<std::result::Result<(Value, Vec<i64>), String>> {
    if let Some(why) = ["entries", "checked", "kept"].iter().find_map(|key| too_many(key, p.get(key)?)) {
        return Ok(Err(why));
    }
    let mut checked: BTreeSet<i64> = BTreeSet::new();
    if let Some(entries) = p.opt_array("entries")? {
        for entry in entries {
            if entry.get("checked").and_then(Value::as_bool) == Some(true)
                && let Some(n) = entry.get("value").map(numbers).and_then(|n| n.first().copied())
            {
                checked.insert(read_bit(kind, n));
            }
        }
    }
    if let Some(list) = p.get("checked") {
        checked.extend(numbers(list).into_iter().map(|v| read_bit(kind, v)));
    }
    if let Some(change) = p.opt_object("toggle")? {
        let value = change.get("value").map(numbers).and_then(|n| n.first().copied()).ok_or_else(|| p.bad("`toggle.value` is a whole number"))?;
        let on = change.get("checked").and_then(Value::as_bool).ok_or_else(|| p.bad("`toggle.checked` is true or false"))?;
        toggle(kind, &mut checked, read_bit(kind, value), on);
    }
    if kind == Kind::FsType && checked.iter().filter(|v| FS_TYPE_LEVELS.contains(v)).count() > 1 {
        return Ok(Err("the embedding levels 1, 2 and 3 exclude each other: check one at most".into()));
    }
    if kind == Kind::UnicodeRanges
        && let Some(bad) = checked.iter().find(|v| !usize::try_from(**v).is_ok_and(|b| b < UNICODE_RANGES.len()))
    {
        return Ok(Err(format!("{bad} is no Unicode range bit: they run from 0 to {}", UNICODE_RANGES.len().saturating_sub(1))));
    }
    let shown: Vec<i64> = checked.iter().copied().collect();
    let mut all = checked;
    if let Some(kept) = p.get("kept") {
        all.extend(numbers(kept).into_iter().map(|v| read_bit(kind, v)));
    }
    if all.len() > MAX_VALUES {
        return Ok(Err(format!("a value holds at most {MAX_VALUES} numbers")));
    }
    Ok(Ok((json!(all.into_iter().collect::<Vec<_>>()), shown)))
}

// ---------- PANOSE ----------

fn panose_editor(value: &Value) -> Value {
    let stored = numbers(value);
    let digits: Vec<i64> = (0..PANOSE_DIGITS).map(|at| stored.get(at).copied().filter(|d| (0..PANOSE_VALUES).contains(d)).unwrap_or(0)).collect();
    let family = digits.first().copied().unwrap_or(0);
    let list: Vec<Value> = digits
        .iter()
        .enumerate()
        .map(|(at, value)| {
            let label = match PANOSE_LATIN_TEXT_CATEGORIES.get(at) {
                Some(name) if at == 0 || family == PANOSE_LATIN_TEXT => (*name).to_string(),
                _ => format!("Digit {}", at.saturating_add(1)),
            };
            let choices: Vec<Value> = (0..PANOSE_VALUES)
                .map(|v| {
                    let label = panose_value_name(at, family, v).map_or_else(|| v.to_string(), |n| format!("{v} {n}"));
                    json!({"value": v, "label": label})
                })
                .collect();
            json!({"label": label, "value": value, "choices": choices})
        })
        .collect();
    json!({"kind": "panose", "digits": list})
}

fn encode_panose(p: &Params) -> Result<std::result::Result<Value, String>> {
    let given = match (p.get("digits"), p.opt_array("entries")?) {
        (Some(Value::Array(list)), _) => list.clone(),
        (_, Some(entries)) => entries.iter().map(|e| e.get("value").cloned().unwrap_or(Value::Null)).collect(),
        _ => return Err(p.bad("`digits` lists the ten PANOSE digits")),
    };
    if given.len() > PANOSE_DIGITS {
        return Ok(Err(format!("PANOSE has {PANOSE_DIGITS} digits, got {}", given.len())));
    }
    let mut digits = Vec::with_capacity(PANOSE_DIGITS);
    for at in 0..PANOSE_DIGITS {
        let digit = match given.get(at) {
            None | Some(Value::Null) => 0,
            Some(d) => match d.as_i64().filter(|d| (0..PANOSE_VALUES).contains(d)) {
                Some(d) => d,
                None => return Ok(Err(format!("PANOSE digit {} is a whole number from 0 to {}, got {d}", at.saturating_add(1), PANOSE_VALUES - 1))),
            },
        };
        digits.push(digit);
    }
    Ok(Ok(json!(digits)))
}

// ---------- records ----------

/// Text of a single stored value: a string, a number or a flag.
fn plain_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => String::from(if *b { "1" } else { "0" }),
        _ => String::new(),
    }
}

fn records_editor(p: &Params, kind: Kind, value: &Value) -> Result<Value> {
    let count = match value {
        Value::Object(map) => map.len(),
        Value::Array(list) => list.len(),
        _ => 1,
    };
    if count > MAX_RECORDS {
        return Err(p.bad(format!("the value holds {count} records; the table shows at most {MAX_RECORDS}")));
    }
    let column = |key: &str, label: &str, kind: &str| json!({"key": key, "label": label, "kind": kind});
    let (table, columns, rows, blank, single) = match kind {
        Kind::Gasp => {
            let mut columns = vec![column("size", "Up to PPM", "number")];
            columns.extend(GASP_FLAGS.iter().map(|(_, key, label)| column(key, label, "flag")));
            let rows: Vec<Value> = match value {
                Value::Object(map) => map.iter().map(|(size, bits)| gasp_row(size, bits.as_f64().map_or(0, |n| n as i64))).collect(),
                _ => Vec::new(),
            };
            ("gasp", columns, rows, gasp_row("65535", GASP_COLUMNS), false)
        }
        Kind::Meta => {
            let mut tag = column("tag", "Tag", "menu");
            if let Some(map) = tag.as_object_mut() {
                map.insert("choices".into(), json!(META_TAGS));
            }
            let columns = vec![tag, column("data", "Languages", "text")];
            let rows: Vec<Value> = match value {
                Value::Array(list) => list
                    .iter()
                    .map(|item| match item {
                        Value::Object(map) => {
                            let text = |key: &str| map.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
                            json!({"tag": text("tag"), "data": text("data"), "kept": map})
                        }
                        other => json!({"tag": plain_text(other), "data": "", "kept": {}}),
                    })
                    .collect(),
                _ => Vec::new(),
            };
            ("meta", columns, rows, json!({"tag": "dlng", "data": "", "kept": {}}), false)
        }
        _ => {
            let mut columns: Vec<Value> = NAME_WORDS.iter().map(|(key, label)| column(key, label, "text")).collect();
            columns.push(column("text", "Text", "text"));
            let text = plain_text(value);
            let (head, tail) = text.split_once(';').unwrap_or((text.as_str(), ""));
            let mut words = head.split_whitespace();
            let mut row = Map::new();
            for (key, _) in NAME_WORDS.iter().take(3) {
                row.insert((*key).into(), json!(words.next().unwrap_or_default()));
            }
            // What a fifth word would be shows in the last word column, to be taken out.
            row.insert("language".into(), json!(words.collect::<Vec<_>>().join(" ")));
            row.insert("text".into(), json!(tail.trim()));
            let blank: Map<String, Value> =
                ["nameId", "platform", "encoding", "language", "text"].iter().map(|k| ((*k).to_string(), json!(""))).collect();
            ("nameEntry", columns, vec![Value::Object(row)], Value::Object(blank), true)
        }
    };
    Ok(json!({"kind": "records", "table": table, "columns": columns, "rows": rows, "blank": blank, "single": single}))
}

/// The table of TrueType stems or zones. A row's `kept` holds what the table does not show, such as deltas and filters.
fn tt_editor(p: &Params, kind: Kind, value: &Value) -> Result<Value> {
    let list = value.as_array().map(Vec::as_slice).unwrap_or_default();
    if list.len() > MAX_RECORDS {
        return Err(p.bad(format!("the value holds {} records; the table shows at most {MAX_RECORDS}", list.len())));
    }
    let column = |key: &str, label: &str, kind: &str| json!({"key": key, "label": label, "kind": kind, "narrow": true});
    let (table, columns, blank): (_, _, Value) = if kind == Kind::TtStems {
        let columns = vec![column("name", "Name", "text"), column("horizontal", "Horizontal", "flag"), column("width", "Width", "number")];
        ("stems", columns, json!({"name": "", "horizontal": false, "width": 0, "kept": {}}))
    } else {
        let columns = vec![
            column("name", "Name", "text"),
            column("position", "Position", "number"),
            column("size", "Size", "number"),
            column("align", "Align to", "text"),
        ];
        ("zones", columns, json!({"name": "", "position": 0, "size": 0, "align": "", "kept": {}}))
    };
    let rows: Vec<Value> = list
        .iter()
        .map(|item| {
            let map = item.as_object().cloned().unwrap_or_default();
            let number = |keys: [&str; 2]| {
                let found = keys.iter().find_map(|key| map.get(*key));
                found.and_then(|n| n.as_f64().or_else(|| n.as_str()?.trim().parse().ok())).unwrap_or(0.0)
            };
            let text = |key: &str| map.get(key).map(plain_text).unwrap_or_default();
            if kind == Kind::TtStems {
                // A property list keeps a flag as 1 or 0.
                let horizontal = matches!(text("horizontal").as_str(), "1" | "true" | "YES");
                json!({"name": text("name"), "horizontal": horizontal, "width": number(["width", "size"]), "kept": map})
            } else {
                json!({"name": text("name"), "position": number(["position", "pos"]), "size": number(["size", "size"]), "align": text("align"), "kept": map})
            }
        })
        .collect();
    Ok(json!({"kind": "records", "table": table, "columns": columns, "rows": rows, "blank": blank, "single": false}))
}

fn encode_tt(p: &Params, kind: Kind) -> Result<std::result::Result<Value, String>> {
    let rows = p.array("rows")?;
    if rows.len() > MAX_RECORDS {
        return Ok(Err(format!("a table holds at most {MAX_RECORDS} records")));
    }
    let numbers: &[&str] = if kind == Kind::TtStems { &["width"] } else { &["position", "size"] };
    let mut names = BTreeSet::new();
    let mut out = Vec::with_capacity(rows.len());
    for (at, row) in rows.iter().enumerate() {
        let mut map = row.get("kept").and_then(Value::as_object).cloned().unwrap_or_default();
        // A new row gets the first free name.
        let mut name = cell(row, "name").trim().to_string();
        if name.is_empty() {
            let what = if kind == Kind::TtStems { "stem" } else { "zone" };
            let taken = |name: &str| rows.iter().any(|row| cell(row, "name").trim() == name) || names.contains(name);
            name = (at.saturating_add(1)..).map(|n| format!("{what} {n}")).find(|name| !taken(name)).unwrap_or_default();
        }
        if !names.insert(name.clone()) {
            return Ok(Err(format!("each name stands once; `{name}` stands twice")));
        }
        map.insert("name".into(), json!(name));
        for key in numbers {
            let given = row.get(*key).and_then(|n| n.as_f64().or_else(|| n.as_str()?.trim().parse().ok()));
            let Some(given) = given.filter(|n| n.is_finite()) else { return Ok(Err(format!("`{name}`: {key} is a number"))) };
            let whole = given.fract() == 0.0 && given.abs() < 1e9;
            map.insert((*key).into(), if whole { json!(given as i64) } else { json!(given) });
        }
        if kind == Kind::TtStems {
            map.remove("size");
            let horizontal = row.get("horizontal").and_then(Value::as_bool).unwrap_or(false);
            map.insert("horizontal".into(), json!(i32::from(horizontal)));
        } else {
            map.remove("pos");
            let align = cell(row, "align").trim();
            if align.is_empty() {
                map.remove("align");
            } else {
                map.insert("align".into(), json!(align));
            }
        }
        out.push(Value::Object(map));
    }
    Ok(Ok(Value::Array(out)))
}

/// A gasp row: its size, a flag per column and every bit.
fn gasp_row(size: &str, bits: i64) -> Value {
    let mut row = Map::new();
    row.insert("size".into(), json!(size));
    for (bit, key, _) in GASP_FLAGS {
        row.insert(key.into(), json!(bits & bit != 0));
    }
    row.insert("bits".into(), json!(bits));
    Value::Object(row)
}

/// The text of the cell `key` of `row`.
fn cell<'a>(row: &'a Value, key: &str) -> &'a str {
    row.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn encode_records(p: &Params, kind: Kind) -> Result<std::result::Result<Value, String>> {
    let rows = p.array("rows")?;
    if rows.len() > MAX_RECORDS {
        return Ok(Err(format!("a table holds at most {MAX_RECORDS} records")));
    }
    Ok(match kind {
        Kind::Gasp => {
            let mut seen = BTreeSet::new();
            let mut out = Map::new();
            for row in rows {
                let size = match row.get("size") {
                    Some(Value::Number(n)) => n.as_u64().and_then(|n| u16::try_from(n).ok()),
                    Some(Value::String(text)) => text.trim().parse::<u16>().ok(),
                    _ => None,
                };
                let Some(size) = size.filter(|s| seen.insert(*s)) else { return Ok(Err(BAD_SIZE.into())) };
                let mut bits = row.get("bits").and_then(Value::as_i64).unwrap_or(0);
                for (bit, key, _) in GASP_FLAGS {
                    match row.get(key).and_then(Value::as_bool) {
                        Some(true) => bits |= bit,
                        Some(false) => bits &= !bit,
                        None => {}
                    }
                }
                out.insert(size.to_string(), json!(bits));
            }
            Ok(Value::Object(out))
        }
        Kind::Meta => {
            let list: Vec<Value> = rows
                .iter()
                .map(|row| {
                    let mut map = row.get("kept").and_then(Value::as_object).cloned().unwrap_or_default();
                    for (key, text) in [("tag", cell(row, "tag")), ("data", cell(row, "data").trim())] {
                        // A stored value that is no text shows empty, and stays unless a text takes its place.
                        if !text.is_empty() || map.get(key).is_none_or(Value::is_string) {
                            map.insert(key.into(), json!(text));
                        }
                    }
                    Value::Object(map)
                })
                .collect();
            Ok(Value::Array(list))
        }
        _ => {
            let Some(row) = rows.first() else { return Ok(Err(BAD_ENTRY.into())) };
            let words: Vec<&str> = NAME_WORDS.iter().map(|(key, _)| cell(row, key).trim()).collect();
            let filled = words.iter().take_while(|t| !t.is_empty()).count();
            let Some((head, rest)) = words.split_at_checked(filled) else { return Ok(Err(BAD_ENTRY.into())) };
            let one_word = |t: &&str| !t.contains(|c: char| c.is_whitespace() || c == ';');
            if !rest.iter().all(|t| t.is_empty()) || !head.iter().all(one_word) {
                Err(BAD_ENTRY.into())
            } else {
                Ok(Value::String(format!("{}; {}", head.join(" "), cell(row, "text").trim())))
            }
        }
    })
}

// ---------- choices and the check ----------

/// A choice as the parameter stores it: a whole number stays a number.
fn choice_value(choice: &str) -> Value {
    choice.trim().parse::<i64>().map_or_else(|_| json!(choice), |n| json!(n))
}

/// Whether the stored `value` is the choice `choice`.
fn same_choice(choice: &Value, value: &Value) -> bool {
    match (choice, value) {
        (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
        (Value::String(a), Value::String(b)) => a == b,
        (Value::Number(a), Value::String(b)) => b.trim().parse::<f64>().ok() == a.as_f64(),
        _ => false,
    }
}

/// Why font.customParameters.set would refuse `value` for `name`, if it would.
fn refusal(name: &str, value: &Value) -> Option<String> {
    let checked = fv::from_json(name, value).map_err(|e| e.to_string()).and_then(|v| match catalog::lookup(name) {
        Some(spec) => fv::check(spec, &v).map(|_| ()).map_err(|e| e.to_string()),
        None => Ok(()),
    });
    checked.err()
}

fn encode_query(_: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.customParameters.encode", v)?;
    let name = p.str("name")?;
    let mut checked = None;
    let encoded = match kind_of(name) {
        kind @ (Kind::FsType | Kind::CodePages | Kind::UnicodeRanges) => encode_bits(&p, kind)?.map(|(value, shown)| {
            checked = Some(shown);
            value
        }),
        Kind::Panose => encode_panose(&p)?,
        kind @ (Kind::Gasp | Kind::Meta | Kind::NameEntry) => encode_records(&p, kind)?,
        kind @ (Kind::TtStems | Kind::TtZones) => encode_tt(&p, kind)?,
        Kind::Choice(_) | Kind::Plain => {
            let value = p.get("value").ok_or_else(|| p.bad("`value` is required"))?;
            Ok(match (kind_of(name), value) {
                (Kind::Choice(_), Value::String(text)) => choice_value(text),
                _ => value.clone(),
            })
        }
    };
    let value = match encoded {
        Ok(value) => value,
        Err(error) => return Ok(json!({"error": error})),
    };
    if let Some(error) = refusal(name, &value) {
        return Ok(json!({"error": error}));
    }
    let mut out = json!({"value": value});
    if let (Some(shown), Some(map)) = (checked, out.as_object_mut()) {
        map.insert("checked".into(), json!(shown));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_bits_read_as_numbers_and_pages() {
        assert_eq!(numbers(&json!([0, "bit 3", 2.5, "x"])), vec![0, 3]);
        assert_eq!(read_bit(Kind::CodePages, 0), 1252);
        assert_eq!(read_bit(Kind::UnicodeRanges, 0), 0);
        let mut values = BTreeSet::from([2, 8]);
        toggle(Kind::FsType, &mut values, 1, true);
        assert_eq!(values, BTreeSet::from([1, 8]));
    }
}
