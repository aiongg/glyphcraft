//! Custom glyph data files (M4.22; `docs/spec/05-font-view.md` § 4.1): reading, writing,
//! editing and comparing files in the `GlyphData.xml` form, the work behind the Glyph Data
//! Editor.
//!
//! The commands work on files, not on the session: a file they write is not loaded into the glyph
//! data the documents read until the host loads its custom files again.
//!
//! An entry is the JSON form of one record: `name` and `category` (required), then any of
//! `unicode`, `unicodeLegacy` (hex), `subCategory`, `case`, `direction`, `script`, `production`,
//! `altNames` (a list of names), `description`, `sortName`, `sortNameKeep`, `decompose`, `anchors`
//! and `marks`, spelled as the file's attributes.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use glyphcraft_model::glyphdata::custom::{self, Problem};
use glyphcraft_model::glyphdata::{Case, Category, Direction, FIELDS, Record, SubCategory, xml};
use serde_json::{Map, Value, json};

use super::file_io::{OutputRequest, read_input_up_to, write_output};
use super::{CommandSpec, FileParam, always, cmd};
use crate::params::Params;
use crate::{EngineError, Result, Session};

/// Most problems a refusal names; the rest are counted.
const MAX_LISTED_PROBLEMS: usize = 20;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "glyphData.readFile",
            "Read Glyph Data File",
            [],
            None,
            "{path: path} reads a glyph data file (the GlyphData.xml form) within the glyph database's limits and lists its entries, the problems that make it ambiguous (a name or code point given twice, a name that breaks the naming rules) and the attributes it skipped. A malformed file fails with the line of the first error. Changes nothing → {entries: [entry], problems: [{name?, line?, message}], warnings: [string]}",
            always,
            read_file
        )
        .files(const { &[FileParam::read("path")] }),
        cmd!(
            "glyphData.writeFile",
            "Write Glyph Data File",
            [],
            None,
            "{path: path, entries?: [entry], from?: \"empty\"|\"builtin\" (default \"empty\"), names?: [name], noClobber?: bool} writes a glyph data file. An entry is {name, category, unicode?, unicodeLegacy?, subCategory?, case?, direction?, script?, production?, altNames?: [name], description?, sortName?, sortNameKeep?, decompose?, anchors?, marks?}. With from \"builtin\" the file starts with the built-in records of `names` (every record of the built-in main file without `names`), and an entry replaces the built-in record of its name. Refused, writing nothing, when an entry is malformed or the entries have a problem; the file is replaced atomically → {path, count}",
            always,
            write_file
        )
        .files(const { &[FileParam::write("path")] })
        .writes_files(),
        cmd!(
            "glyphData.setEntries",
            "Edit Glyph Data Entries",
            [],
            None,
            "{path: path, remove?: [name], change?: [{name, fields: object}], add?: [entry], output?: path} edits a glyph data file in one step: removes entries, then changes fields of entries by name (a field set to null is removed; `name` renames), then appends entries, and writes the result back to `path` or to `output`, atomically. All or nothing: a name that is not in the file, a malformed field, or a problem left in the result (a name or code point given twice, a name that breaks the naming rules) refuses the whole call and writes nothing → {path, count}",
            always,
            set_entries
        )
        .files(const { &[FileParam::write("path"), FileParam::write("output")] })
        .writes_files(),
        cmd!(
            query "glyphData.compareFiles",
            "Compare Glyph Data Files",
            [],
            None,
            "{a: path, b: path} compares two glyph data files entry by entry, matched by name: names only `b` has (added), names only `a` has (removed), and for entries in both the fields that differ, as [value in a, value in b] with null for a missing field. A name given twice counts once, by its first entry. Changes nothing → {added: [name], removed: [name], changed: [{name, fields: {field: [a, b]}}]}",
            always,
            compare_files
        )
        .files(const { &[FileParam::read("a"), FileParam::read("b")] }),
    ]
}

/// Reads and parses one glyph data file.
fn read(p: &Params<'_>, key: &str) -> Result<xml::Parsed> {
    let path = p.str(key)?;
    let input = read_input_up_to(Path::new(path), xml::MAX_FILE_BYTES)?;
    if input.bytes.len() > xml::MAX_FILE_BYTES {
        return Err(EngineError::Io(format!("{path} is larger than {} bytes", xml::MAX_FILE_BYTES)));
    }
    xml::parse(&input.bytes).map_err(|e| EngineError::Io(format!("{path}: {e}")))
}

/// Writes `records` to `path` atomically, after checking them.
fn write(p: &Params<'_>, path: &str, records: &[Record], req: &OutputRequest) -> Result<Value> {
    refuse_problems(p, custom::problems(records, &[]))?;
    let bytes = xml::write(records).map_err(|e| p.bad(e.to_string()))?;
    write_output(Path::new(path), &bytes, req)?;
    Ok(json!({ "path": path, "count": records.len() }))
}

fn refuse_problems(p: &Params<'_>, problems: Vec<Problem>) -> Result<()> {
    if problems.is_empty() {
        return Ok(());
    }
    let mut lines: Vec<String> = problems.iter().take(MAX_LISTED_PROBLEMS).map(|x| x.message.clone()).collect();
    if problems.len() > MAX_LISTED_PROBLEMS {
        lines.push(format!("and {} more", problems.len() - MAX_LISTED_PROBLEMS));
    }
    Err(p.bad(format!("nothing written: {}", lines.join("; "))))
}

fn problem_json(x: &Problem) -> Value {
    let mut o = Map::new();
    if let Some(name) = &x.name {
        o.insert("name".into(), json!(name));
    }
    if let Some(line) = x.line {
        o.insert("line".into(), json!(line));
    }
    o.insert("message".into(), json!(x.message));
    Value::Object(o)
}

/// The JSON form of a record.
fn entry_json(r: &Record) -> Value {
    let mut o = Map::new();
    for key in FIELDS {
        if key == "altNames" {
            if !r.alt_names.is_empty() {
                o.insert(key.into(), json!(r.alt_names));
            }
        } else if let Some(value) = r.field(key) {
            o.insert(key.into(), Value::String(value));
        }
    }
    Value::Object(o)
}

/// A record from its JSON form; the message names what is wrong.
fn entry_record(v: &Value) -> std::result::Result<Record, String> {
    let Value::Object(o) = v else { return Err("an entry is not an object".into()) };
    let name = o.get("name").and_then(Value::as_str).unwrap_or("");
    let at = |key: &str, message: &str| if name.is_empty() { format!("`{key}`: {message}") } else { format!("`{name}`, `{key}`: {message}") };
    let mut r = Record::default();
    for (key, value) in o {
        if value.is_null() {
            continue;
        }
        if key == "altNames" {
            let names = match value {
                Value::Array(items) => {
                    items.iter().map(|n| n.as_str().map(str::to_string)).collect::<Option<Vec<_>>>().ok_or_else(|| at(key, "not a list of names"))?
                }
                Value::String(s) => s.split(',').map(str::trim).filter(|n| !n.is_empty()).map(str::to_string).collect(),
                _ => return Err(at(key, "not a list of names")),
            };
            if names.len() > xml::MAX_ALT_NAMES {
                return Err(at(key, &format!("more than {} names", xml::MAX_ALT_NAMES)));
            }
            r.alt_names = names;
            continue;
        }
        let Some(text) = value.as_str() else { return Err(at(key, "not a string")) };
        if text.len() > xml::MAX_ATTRIBUTE_BYTES {
            return Err(at(key, &format!("longer than {} bytes", xml::MAX_ATTRIBUTE_BYTES)));
        }
        let opt = || (!text.is_empty()).then(|| text.to_string());
        match key.as_str() {
            "name" => r.name = text.to_string(),
            "category" => r.category = Some(Category::parse(text).ok_or_else(|| at(key, &format!("unknown category `{text}`")))?),
            "subCategory" => {
                r.sub_category = (!text.is_empty())
                    .then(|| SubCategory::parse(text).ok_or_else(|| at(key, &format!("unknown subcategory `{text}`"))))
                    .transpose()?
            }
            "case" => {
                r.case = match text {
                    "" | "noCase" => None,
                    _ => Some(Case::parse(text).ok_or_else(|| at(key, &format!("unknown case `{text}`")))?),
                }
            }
            "direction" => {
                r.direction =
                    (!text.is_empty()).then(|| Direction::parse(text).ok_or_else(|| at(key, &format!("unknown direction `{text}`")))).transpose()?
            }
            "unicode" => r.unicode = code_point(text).map_err(|m| at(key, &m))?,
            "unicodeLegacy" => r.unicode_legacy = code_point(text).map_err(|m| at(key, &m))?,
            "script" => r.script = opt(),
            "production" => r.production = opt(),
            "description" => r.description = opt(),
            "sortName" => r.sort_name = opt(),
            "sortNameKeep" => r.sort_name_keep = opt(),
            "decompose" => r.decompose = opt(),
            "anchors" => r.anchors = opt(),
            "marks" => r.marks = opt(),
            _ => return Err(at(key, "not a glyph data field")),
        }
    }
    if r.name.is_empty() {
        return Err("an entry has no `name`".into());
    }
    if r.category.is_none() {
        return Err(format!("`{}` has no `category`", r.name));
    }
    Ok(r)
}

/// A code point as glyph data files write it: hex, 4 to 6 digits; `U+` is accepted. Empty is
/// none.
fn code_point(text: &str) -> std::result::Result<Option<u32>, String> {
    let hex = text.trim();
    let hex = hex.strip_prefix("U+").or_else(|| hex.strip_prefix("u+")).unwrap_or(hex);
    if hex.is_empty() {
        return Ok(None);
    }
    if hex.len() > 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("bad code point `{text}`"));
    }
    u32::from_str_radix(hex, 16).ok().filter(|cp| char::from_u32(*cp).is_some()).map(Some).ok_or_else(|| format!("bad code point `{text}`"))
}

/// The records of an `entries`-style list; every malformed entry is refused at once.
fn entry_list(p: &Params<'_>, key: &str) -> Result<Vec<Record>> {
    let Some(items) = p.opt_array(key)? else { return Ok(Vec::new()) };
    if items.len() > xml::MAX_RECORDS {
        return Err(p.bad(format!("`{key}`: more than {} entries", xml::MAX_RECORDS)));
    }
    let mut out = Vec::with_capacity(items.len());
    let mut bad = Vec::new();
    for (i, item) in items.iter().enumerate() {
        match entry_record(item) {
            Ok(r) => out.push(r),
            Err(m) => bad.push(Problem { name: None, line: None, message: format!("`{key}` {}: {m}", i + 1) }),
        }
    }
    refuse_problems(p, bad)?;
    Ok(out)
}

fn read_file(_: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("glyphData.readFile", v)?;
    let parsed = read(&p, "path")?;
    let problems: Vec<Value> = custom::problems(&parsed.records, &parsed.lines).iter().map(problem_json).collect();
    let entries: Vec<Value> = parsed.records.iter().map(entry_json).collect();
    Ok(json!({ "entries": entries, "problems": problems, "warnings": parsed.warnings }))
}

fn write_file(_: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("glyphData.writeFile", v)?;
    let path = p.str("path")?;
    let entries = entry_list(&p, "entries")?;
    let mut records = match p.opt_str("from")?.unwrap_or("empty") {
        "empty" => {
            if p.get("names").is_some() {
                return Err(p.bad("`names` needs `from: \"builtin\"`"));
            }
            Vec::new()
        }
        "builtin" => builtin_records(&p)?,
        other => return Err(p.bad(format!("`from` is \"empty\" or \"builtin\", not \"{other}\""))),
    };
    let mut index: HashMap<String, usize> = records.iter().enumerate().map(|(i, r)| (r.name.clone(), i)).collect();
    // An entry replaces a built-in record of its name; two entries of one name are a problem, not a replacement.
    let mut given = HashSet::new();
    for r in entries {
        if !given.insert(r.name.clone()) {
            return Err(p.bad(format!("`entries`: the name `{}` is given twice", r.name)));
        }
        match index.get(&r.name).and_then(|i| records.get_mut(*i)) {
            Some(slot) => *slot = r,
            None => {
                index.insert(r.name.clone(), records.len());
                records.push(r);
            }
        }
    }
    let req = OutputRequest { no_clobber: p.bool_or("noClobber", false)?, ..OutputRequest::default() };
    write(&p, path, &records, &req)
}

/// The built-in records of `names`, or of the whole main file.
fn builtin_records(p: &Params<'_>) -> Result<Vec<Record>> {
    let data = crate::glyph_data::builtin()?;
    let Some(names) = p.opt_strings("names")? else {
        return Ok(data.builtin_records().collect());
    };
    if names.len() > xml::MAX_RECORDS {
        return Err(p.bad(format!("`names`: more than {} names", xml::MAX_RECORDS)));
    }
    let mut out: Vec<Record> = Vec::with_capacity(names.len());
    let mut seen = HashSet::new();
    let mut missing = Vec::new();
    for name in names {
        match data.record(name) {
            Some(r) => {
                if seen.insert(r.name.clone()) {
                    out.push(r);
                }
            }
            None => {
                missing.push(Problem { name: Some(name.to_string()), line: None, message: format!("`{name}` is not in the built-in glyph data") })
            }
        }
    }
    refuse_problems(p, missing)?;
    Ok(out)
}

fn set_entries(_: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("glyphData.setEntries", v)?;
    let path = p.str("path")?;
    let mut records = read(&p, "path")?.records;
    let mut bad = Vec::new();
    let problem = |message: String| Problem { name: None, line: None, message };
    let remove: HashSet<&str> = p.opt_strings("remove")?.unwrap_or_default().into_iter().collect();
    if !remove.is_empty() {
        let present: HashSet<&str> = records.iter().map(|r| r.name.as_str()).collect();
        let mut absent: Vec<&str> = remove.iter().copied().filter(|n| !present.contains(n)).collect();
        absent.sort_unstable();
        bad.extend(absent.into_iter().map(|n| problem(format!("`remove`: `{n}` is not in the file"))));
        records.retain(|r| !remove.contains(r.name.as_str()));
    }
    // Changes find entries by their name before this call's renames.
    let index: HashMap<String, usize> = records.iter().enumerate().map(|(i, r)| (r.name.clone(), i)).collect();
    if let Some(changes) = p.opt_array("change")? {
        for (i, change) in changes.iter().enumerate() {
            let name = change.get("name").and_then(Value::as_str);
            let fields = change.get("fields").and_then(Value::as_object);
            let (Some(name), Some(fields)) = (name, fields) else {
                bad.push(problem(format!("`change` {}: needs `name` and a `fields` object", i + 1)));
                continue;
            };
            let Some(slot) = index.get(name).and_then(|i| records.get_mut(*i)) else {
                bad.push(problem(format!("`change`: `{name}` is not in the file")));
                continue;
            };
            let mut entry = entry_json(slot);
            if let Value::Object(o) = &mut entry {
                for (key, value) in fields {
                    if value.is_null() {
                        o.remove(key);
                    } else {
                        o.insert(key.clone(), value.clone());
                    }
                }
            }
            match entry_record(&entry) {
                Ok(r) => *slot = r,
                Err(m) => bad.push(problem(format!("`change` {}: {m}", i + 1))),
            }
        }
    }
    refuse_problems(&p, bad)?;
    records.extend(entry_list(&p, "add")?);
    if records.len() > xml::MAX_RECORDS {
        return Err(p.bad(format!("more than {} entries", xml::MAX_RECORDS)));
    }
    let (target, req) = match p.opt_str("output")? {
        Some(out) => (out, OutputRequest { output: Some(out.into()), ..OutputRequest::default() }),
        None => (path, OutputRequest { in_place: true, ..OutputRequest::default() }),
    };
    write(&p, target, &records, &req)
}

fn compare_files(_: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("glyphData.compareFiles", v)?;
    let a = read(&p, "a")?;
    let b = read(&p, "b")?;
    let c = custom::compare(&a.records, &b.records);
    let changed: Vec<Value> = c
        .changed
        .iter()
        .map(|ch| {
            let fields: Map<String, Value> = ch.fields.iter().map(|(k, x, y)| ((*k).to_string(), json!([x, y]))).collect();
            json!({ "name": ch.name, "fields": fields })
        })
        .collect();
    Ok(json!({ "added": c.added, "removed": c.removed, "changed": changed }))
}
