//! `configFile` of `audit.run` and `audit.fix`: a configuration file of the reference checker, TOML
//! or YAML (`docs/spec/21-qa.md` § 3, "Configuration files").
//!
//! The file is untrusted: its size, nesting, lists and warnings are capped. YAML is read in the
//! subset such files use (nested mappings, `- ` lists, one-line `[a, b]` lists and one-line
//! values); anything else is refused by name.

use glyphcraft_audit::profile::{self as prof, SeverityOverride, ThresholdMap};
use glyphcraft_audit::{CHECKS, CheckSpec, Config, Severity, TOO_MANY_RESULTS, reference};
use serde_json::{Map, Value};

use super::*;
use crate::params::Params;

#[cfg(not(target_arch = "wasm32"))]
const MAX_FILE: u64 = 1 << 20;
const MAX_ENTRIES: usize = 1024;
const MAX_WARNINGS: usize = 100;
const MAX_YAML_DEPTH: usize = 8;

/// What a configuration file asks of a run.
#[derive(Debug, Default)]
pub(super) struct ConfigFile {
    /// Check ids and `prefix*` patterns of `explicit_checks`; empty selects every check.
    pub explicit: Vec<String>,
    pub exclude: Vec<String>,
    pub overrides: Vec<SeverityOverride>,
    pub thresholds: ThresholdMap,
    /// The shaping test folder, made absolute from the file's folder.
    pub shaping_tests: Option<String>,
    pub skip_network: bool,
    pub warnings: Vec<String>,
}

impl ConfigFile {
    fn warn(&mut self, message: String) {
        if self.warnings.len() < MAX_WARNINGS {
            self.warnings.push(format!("configuration file: {message}"));
        }
    }
}

/// The file `configFile` names, if the call gives one.
pub(super) fn load(p: &Params) -> Result<Option<ConfigFile>> {
    let Some(path) = p.opt_str("configFile")? else { return Ok(None) };
    let (text, folder) = read(path).map_err(|e| p.bad(format!("`configFile` {path}: {e}")))?;
    let lower = path.to_ascii_lowercase();
    let format = if lower.ends_with(".toml") {
        Some(true)
    } else if lower.ends_with(".yaml") || lower.ends_with(".yml") {
        Some(false)
    } else {
        None
    };
    let top = parse(&text, format).map_err(|e| p.bad(format!("`configFile` {path}: {e}")))?;
    interpret(&top, &folder).map(Some).map_err(|e| p.bad(format!("`configFile` {path}: {e}")))
}

#[cfg(target_arch = "wasm32")]
fn read(_: &str) -> std::result::Result<(String, std::path::PathBuf), String> {
    Err("files cannot be read in the browser".into())
}

/// The file's text and the folder it lies in.
#[cfg(not(target_arch = "wasm32"))]
fn read(path: &str) -> std::result::Result<(String, std::path::PathBuf), String> {
    use std::io::Read as _;
    let full = std::path::absolute(path).map_err(|e| e.to_string())?;
    crate::file_access::check_read(&full)?;
    if !std::fs::metadata(&full).map_err(|e| e.to_string())?.is_file() {
        return Err("it is not a file".into());
    }
    let mut text = String::new();
    crate::file_access::open(&full).map_err(|e| e.to_string())?.take(MAX_FILE + 1).read_to_string(&mut text).map_err(|e| e.to_string())?;
    if text.len() as u64 > MAX_FILE {
        return Err(format!("it is larger than {MAX_FILE} bytes"));
    }
    let folder = full.parent().map(std::path::Path::to_path_buf).unwrap_or_default();
    Ok((text, folder))
}

/// TOML (`Some(true)`), YAML (`Some(false)`), or TOML and else YAML.
fn parse(text: &str, toml_format: Option<bool>) -> std::result::Result<Map<String, Value>, String> {
    let as_toml = || toml::from_str::<Value>(text).map_err(|e| format!("not TOML: {e}"));
    let value = match toml_format {
        Some(true) => as_toml()?,
        Some(false) => yaml(text)?,
        None => match as_toml() {
            Ok(v) => v,
            Err(_) => yaml(text)?,
        },
    };
    match value {
        Value::Object(map) => Ok(map),
        Value::Null => Ok(Map::new()),
        _ => Err("it must hold keys and values".into()),
    }
}

/// One YAML line that says something: its indentation and text.
struct Line<'t> {
    number: usize,
    indent: usize,
    text: &'t str,
}

/// `line` without a `#` comment that is outside quotes.
fn without_comment(line: &str) -> &str {
    let (mut quote, mut before) = (None, ' ');
    for (i, c) in line.char_indices() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if (c == '"' || c == '\'') && matches!(before, ' ' | '[' | ',') => quote = Some(c),
            None if c == '#' && before.is_whitespace() => return line.get(..i).unwrap_or(line),
            None => {}
        }
        before = c;
    }
    line
}

fn yaml(text: &str) -> std::result::Result<Value, String> {
    let mut lines = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let body = without_comment(raw).trim_end();
        let content = body.trim_start_matches(' ');
        if content.is_empty() || (content == "---" && lines.is_empty()) {
            continue;
        }
        if content.starts_with('\t') {
            return Err(format!("line {}: indent with spaces, not tabs", i + 1));
        }
        lines.push(Line { number: i + 1, indent: body.len() - content.len(), text: content });
    }
    let Some(first) = lines.first() else { return Ok(Value::Null) };
    let mut at = 0;
    let value = block(&lines, &mut at, first.indent, 0)?;
    match lines.get(at) {
        Some(l) => Err(format!("line {}: unexpected indentation", l.number)),
        None => Ok(value),
    }
}

fn is_item(text: &str) -> bool {
    text == "-" || text.starts_with("- ")
}

/// The list or mapping whose lines start at `lines[*at]` with the indentation `indent`.
fn block(lines: &[Line<'_>], at: &mut usize, indent: usize, depth: usize) -> std::result::Result<Value, String> {
    if depth > MAX_YAML_DEPTH {
        return Err(format!("nested deeper than {MAX_YAML_DEPTH} levels"));
    }
    let list = lines.get(*at).is_some_and(|l| is_item(l.text));
    let (mut items, mut map) = (Vec::new(), Map::new());
    while let Some(line) = lines.get(*at) {
        if line.indent != indent || is_item(line.text) != list {
            break;
        }
        let bad = |why: &str| format!("line {}: {why}", line.number);
        *at += 1;
        if list {
            let item = line.text.get(1..).unwrap_or("").trim();
            if key_value(item).is_some() {
                return Err(bad("a list of mappings is not supported"));
            }
            items.push(scalar(item).map_err(|e| bad(&e))?);
            continue;
        }
        let (key, rest) = key_value(line.text).ok_or_else(|| bad("expected `key: value`"))?;
        let value = if rest.is_empty() {
            match lines.get(*at) {
                Some(next) if next.indent > indent || (next.indent == indent && is_item(next.text)) => block(lines, at, next.indent, depth + 1)?,
                _ => Value::Null,
            }
        } else {
            scalar(rest).map_err(|e| bad(&e))?
        };
        if map.insert(key.to_string(), value).is_some() {
            return Err(bad("the key is given twice"));
        }
    }
    Ok(if list { Value::Array(items) } else { Value::Object(map) })
}

/// `key: value` or `key:`; the key may be quoted.
fn key_value(text: &str) -> Option<(&str, &str)> {
    if let Some(q) = text.chars().next().filter(|c| matches!(c, '"' | '\'')) {
        let (key, rest) = text.get(1..)?.split_once(q)?;
        return Some((key, rest.trim_start().strip_prefix(':')?.trim()));
    }
    if let Some((key, rest)) = text.split_once(": ") {
        return Some((key.trim_end(), rest.trim()));
    }
    text.strip_suffix(':').map(|key| (key.trim_end(), ""))
}

/// A one-line value: a quoted or plain scalar, `[a, b]`, or `{}`.
fn scalar(text: &str) -> std::result::Result<Value, String> {
    if let Some(inner) = text.strip_prefix('[') {
        let inner = inner.strip_suffix(']').ok_or("a `[…]` list must end on its line")?.trim();
        if inner.contains(['[', '{']) {
            return Err("nested `[…]` and `{…}` values are not supported".into());
        }
        let items = inner.split(',').map(str::trim).filter(|s| !s.is_empty()).map(scalar);
        return items.collect::<std::result::Result<Vec<_>, _>>().map(Value::Array);
    }
    if text == "{}" {
        return Ok(Value::Object(Map::new()));
    }
    for q in ['"', '\''] {
        if let Some(rest) = text.strip_prefix(q) {
            let inner = rest.strip_suffix(q).ok_or("a quoted value must end on its line")?;
            return Ok(Value::String(if q == '\'' { inner.replace("''", "'") } else { inner.replace("\\\"", "\"").replace("\\\\", "\\") }));
        }
    }
    if text.starts_with(['{', '&', '*', '!', '|', '>']) {
        return Err(format!("`{text}`: anchors, tags, `{{…}}` mappings and block text are not supported"));
    }
    Ok(match text {
        "null" | "~" | "" => Value::Null,
        "true" | "True" => Value::Bool(true),
        "false" | "False" => Value::Bool(false),
        _ => {
            if let Ok(n) = text.parse::<i64>() {
                Value::from(n)
            } else if let Some(n) = text.parse::<f64>().ok().and_then(serde_json::Number::from_f64) {
                Value::Number(n)
            } else {
                Value::String(text.to_string())
            }
        }
    })
}

/// The entries of `explicit_checks` or `exclude_checks` as check ids; an entry that names nothing
/// is warned about.
fn selection(out: &mut ConfigFile, key: &str, value: &Value) -> std::result::Result<Vec<String>, String> {
    let list = match value {
        Value::Null => return Ok(Vec::new()),
        Value::Array(list) if list.len() <= MAX_ENTRIES => list,
        _ => return Err(format!("`{key}` must be a list of at most {MAX_ENTRIES} check ids")),
    };
    let mut ids = Vec::new();
    for item in list {
        let id = item.as_str().ok_or_else(|| format!("`{key}` must be a list of check ids"))?;
        if id.len() > prof::MAX_NAME_LEN {
            return Err(format!("`{key}` holds an id longer than {} bytes", prof::MAX_NAME_LEN));
        }
        let found = reference::expand(id);
        if found.is_empty() {
            out.warn(format!("`{key}`: no check matches `{id}`"));
        }
        ids.extend(found);
    }
    ids.sort_unstable();
    ids.dedup();
    Ok(ids)
}

fn specs_named(id: &str) -> Vec<&'static CheckSpec> {
    let ids = reference::checks_named(id);
    CHECKS.iter().filter(|c| ids.contains(&c.id)).collect()
}

/// `overrides`: `{check id: {message code: status}}`.
fn overrides(out: &mut ConfigFile, value: &Value) -> std::result::Result<(), String> {
    let map = match value {
        Value::Null => return Ok(()),
        Value::Object(map) => map,
        _ => return Err("`overrides` must map check ids to message codes".into()),
    };
    for (id, codes) in map {
        let Value::Object(codes) = codes else { return Err(format!("`overrides.{id}` must map message codes to a status")) };
        let specs = specs_named(id);
        if specs.is_empty() {
            out.warn(format!("`overrides`: there is no check `{id}`"));
            continue;
        }
        for (code, status) in codes {
            let status = status.as_str().ok_or_else(|| format!("`overrides.{id}.{code}` must be a status"))?;
            let severity = match status.to_ascii_uppercase().as_str() {
                "FATAL" | "ERROR" | "FAIL" => Severity::Fail,
                "WARN" => Severity::Warn,
                "INFO" => Severity::Info,
                "PASS" | "SKIP" | "DEBUG" => {
                    out.warn(format!("`overrides.{id}.{code}`: a result cannot be turned into {status}; it keeps its severity"));
                    continue;
                }
                _ => return Err(format!("`overrides.{id}.{code}`: `{status}` is not a status")),
            };
            let mut found = false;
            for spec in &specs {
                if spec.codes.contains(&code.as_str()) || (spec.capped && code == TOO_MANY_RESULTS) {
                    if out.overrides.len() >= prof::MAX_OVERRIDES {
                        return Err(format!("`overrides` sets more than {} severities", prof::MAX_OVERRIDES));
                    }
                    out.overrides.push(SeverityOverride { check: spec.id.to_string(), code: Some(code.clone()), severity });
                    found = true;
                }
            }
            if !found {
                let known: Vec<&str> = specs.iter().flat_map(|s| s.codes.iter().copied()).collect();
                out.warn(format!("`overrides.{id}`: there is no message code `{code}`; the codes are {}", known.join(", ")));
            }
        }
    }
    Ok(())
}

/// A table named by a check id: its settings are thresholds.
fn settings(out: &mut ConfigFile, id: &str, value: &Value) -> std::result::Result<(), String> {
    let specs = specs_named(id);
    let Value::Object(map) = value else {
        out.warn(format!("unknown key `{id}`"));
        return Ok(());
    };
    if specs.is_empty() {
        out.warn(format!("unknown key `{id}`"));
        return Ok(());
    }
    for (key, value) in map {
        let name = match key.as_str() {
            "WARN_SIZE" => "warnSize",
            "FAIL_SIZE" => "failSize",
            other => other,
        };
        let mut found = false;
        for spec in &specs {
            if !spec.thresholds.iter().any(|t| t.name == name) {
                continue;
            }
            let v = value.as_f64().ok_or_else(|| format!("`{id}.{key}` must be a number"))?;
            Config::default().set(spec.id, name, v).map_err(|e| format!("`{id}.{key}`: {e}"))?;
            out.thresholds.entry(spec.id.to_string()).or_default().insert(name.to_string(), v);
            found = true;
        }
        if !found {
            out.warn(format!("`{id}`: there is no setting `{key}`"));
        }
    }
    Ok(())
}

fn interpret(top: &Map<String, Value>, folder: &std::path::Path) -> std::result::Result<ConfigFile, String> {
    if top.len() > MAX_ENTRIES {
        return Err(format!("it holds more than {MAX_ENTRIES} keys"));
    }
    let mut out = ConfigFile::default();
    for (key, value) in top {
        match key.as_str() {
            "explicit_checks" => {
                out.explicit = selection(&mut out, key, value)?;
                // An empty selection would run everything, the opposite of what was asked.
                if out.explicit.is_empty() && value.as_array().is_some_and(|a| !a.is_empty()) {
                    return Err("`explicit_checks` names no check".into());
                }
            }
            "exclude_checks" => out.exclude = selection(&mut out, key, value)?,
            "overrides" => overrides(&mut out, value)?,
            "skip_network" => out.skip_network = value.as_bool().ok_or("`skip_network` must be true or false")?,
            "custom_order" | "full_lists" => out.warn(format!("`{key}` has no effect here")),
            "shaping" => {
                let Value::Object(map) = value else { return Err("`shaping` must hold `test_directory`".into()) };
                for (name, value) in map {
                    if name != "test_directory" {
                        out.warn(format!("unknown key `shaping.{name}`"));
                        continue;
                    }
                    let dir = value.as_str().filter(|d| !d.is_empty()).ok_or("`shaping.test_directory` must be a path")?;
                    let full = folder.join(dir).into_os_string().into_string().map_err(|_| "the test folder's path is not UTF-8")?;
                    if full.len() > prof::MAX_TEXT_LEN {
                        return Err(format!("`shaping.test_directory` is longer than {} bytes", prof::MAX_TEXT_LEN));
                    }
                    out.shaping_tests = Some(full);
                }
            }
            id => settings(&mut out, id, value)?,
        }
    }
    Ok(out)
}
