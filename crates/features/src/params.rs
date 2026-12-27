//! The instance parameters that change the feature code of an export (M8.3).
//!
//! Rows: `fontInfo.features.exportSpecific`, `Add Class`, `Add Feature`, `Add Prefix`,
//! `Remove Classes`, `Remove Features`, `Remove Prefixes`, `Replace Class`, `Replace Feature`,
//! `Replace Prefix`, `Optical Size` (the `size` feature).
//!
//! The values follow the parameters' documentation and glyphsLib's reading of them:
//!
//! | Parameter | Value | Effect |
//! |---|---|---|
//! | Add Class, Add Prefix, Add Feature | `name; code` | a new entry at the end of its list |
//! | Replace Class, Replace Prefix, Replace Feature | `name; code` | the code of the first entry of that name; nothing when there is none |
//! | Remove Classes, Remove Prefixes, Remove Features | a list of names | every entry of those names left out |
//! | Optical Size | `design; subfamily; start; end; name` | the code of the `size` feature |
//!
//! The name is everything before the first semicolon, trimmed; the code everything after it,
//! with the white space after the semicolon dropped. A class name may be written with or without
//! its `@`. A replaced entry is no longer automatic: its code is the parameter's.
//!
//! The `name; code` split follows glyphsLib's custom parameter builder
//! (`builder/custom_params.py`, Apache-2.0).

use std::collections::HashSet;

use glyphcraft_model::plist::Value;
use glyphcraft_model::{Features, Param, Params, Snippet};

use crate::FeatureError;
use crate::source_map::EntryKind;

pub const ADD_CLASS: &str = "Add Class";
pub const ADD_FEATURE: &str = "Add Feature";
pub const ADD_PREFIX: &str = "Add Prefix";
pub const REMOVE_CLASSES: &str = "Remove Classes";
pub const REMOVE_FEATURES: &str = "Remove Features";
pub const REMOVE_PREFIXES: &str = "Remove Prefixes";
pub const REPLACE_CLASS: &str = "Replace Class";
pub const REPLACE_FEATURE: &str = "Replace Feature";
pub const REPLACE_PREFIX: &str = "Replace Prefix";
pub const OPTICAL_SIZE: &str = "Optical Size";
const COMPATIBILITY_MODE: &str = "MakeOTF Compatibility Mode"; // brand-ok: the file-format key

/// Most names one Remove parameter may list.
pub const MAX_REMOVED_NAMES: usize = 100_000;

/// The MakeOTF Compatibility Mode parameter is on: the feature code is compiled with
/// [`glyphcraft_fea::CompileRequest::lookup_per_rule_type`].
pub fn compatibility_mode(params: &Params) -> bool {
    params.get(COMPATIBILITY_MODE).and_then(glyphcraft_model::param_flag).unwrap_or(false)
}

/// Which list of entries a parameter acts on.
#[derive(Clone, Copy)]
enum List {
    Prefixes,
    Classes,
    Features,
}

impl List {
    fn of(self, entries: &mut Features) -> &mut Vec<Snippet> {
        match self {
            List::Prefixes => &mut entries.prefixes,
            List::Classes => &mut entries.classes,
            List::Features => &mut entries.features,
        }
    }

    /// Whether `entry` is called `name` in this list: class names compare without their `@`.
    fn named(self, entry: &Snippet, name: &str) -> bool {
        match self {
            List::Classes => strip_at(&entry.name) == strip_at(name),
            List::Prefixes | List::Features => entry.name == name,
        }
    }
}

fn strip_at(name: &str) -> &str {
    name.strip_prefix('@').unwrap_or(name)
}

/// `entries` with the instance parameters of `params` applied, in parameter order, and the
/// `Optical Size` parameter's `size` feature. Disabled parameters are skipped. A malformed
/// parameter value is an error naming the parameter; the entries are untouched then.
pub fn apply_instance_params(entries: &Features, params: &Params) -> Result<Features, FeatureError> {
    let mut out = entries.clone();
    for param in params.0.iter().filter(|p| !p.disabled) {
        let name = param.name.as_str();
        match name {
            ADD_CLASS => add(&mut out, List::Classes, name, &param.value)?,
            ADD_PREFIX => add(&mut out, List::Prefixes, name, &param.value)?,
            ADD_FEATURE => add(&mut out, List::Features, name, &param.value)?,
            REPLACE_CLASS => replace(&mut out, List::Classes, name, &param.value)?,
            REPLACE_PREFIX => replace(&mut out, List::Prefixes, name, &param.value)?,
            REPLACE_FEATURE => replace(&mut out, List::Features, name, &param.value)?,
            REMOVE_CLASSES => remove(&mut out, List::Classes, name, &param.value)?,
            REMOVE_PREFIXES => remove(&mut out, List::Prefixes, name, &param.value)?,
            REMOVE_FEATURES => remove(&mut out, List::Features, name, &param.value)?,
            OPTICAL_SIZE => {
                let code = size_feature(&param.value)?;
                match out.features.iter_mut().find(|f| f.name == "size") {
                    Some(entry) => {
                        entry.code = code;
                        entry.automatic = false;
                    }
                    None => out.features.push(Snippet { name: "size".into(), code, ..Snippet::default() }),
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

fn malformed(param: &str, what: &str) -> FeatureError {
    FeatureError::Unsupported(format!("the `{param}` parameter {what}"))
}

/// The name and the code of a `name; code` value.
fn name_and_code<'a>(param: &str, value: &'a Value) -> Result<(&'a str, &'a str), FeatureError> {
    let text = value.as_str().ok_or_else(|| malformed(param, "needs a text value: a name, a semicolon and the code"))?;
    let (name, code) = text.split_once(';').ok_or_else(|| malformed(param, "needs a semicolon after the name"))?;
    let name = name.trim();
    if name.is_empty() {
        return Err(malformed(param, "needs a name before the semicolon"));
    }
    Ok((name, code.trim_start()))
}

/// What an instance parameter says about the entries: the group it acts on, the entries of the
/// font it replaces or leaves out by name, and the code it brings. `None` for other parameters and
/// for a value [`apply_instance_params`] refuses.
pub(crate) fn entry_param(param: &Param) -> Option<(EntryKind, Vec<String>, &str)> {
    let name = param.name.as_str();
    let kind = match name {
        ADD_CLASS | REPLACE_CLASS | REMOVE_CLASSES => EntryKind::Class,
        ADD_PREFIX | REPLACE_PREFIX | REMOVE_PREFIXES => EntryKind::Prefix,
        ADD_FEATURE | REPLACE_FEATURE | REMOVE_FEATURES => EntryKind::Feature,
        _ => return None,
    };
    let bare = |n: &str| if kind == EntryKind::Class { strip_at(n).to_string() } else { n.to_string() };
    if matches!(name, REMOVE_CLASSES | REMOVE_PREFIXES | REMOVE_FEATURES) {
        let names = name_list(name, &param.value).ok()?;
        return Some((kind, names.iter().map(|n| bare(n)).collect(), ""));
    }
    let (target, code) = name_and_code(name, &param.value).ok()?;
    let replaces = matches!(name, REPLACE_CLASS | REPLACE_PREFIX | REPLACE_FEATURE);
    Some((kind, if replaces { vec![bare(target)] } else { Vec::new() }, code))
}

/// The parameter of `params` that brings the code of `entry`, an entry of the group `kind` after
/// [`apply_instance_params`], with its place in the list. `None` for code of the font itself.
pub fn brings<'a>(params: &'a Params, kind: EntryKind, entry: &Snippet) -> Option<(usize, &'a Param)> {
    // A later Replace parameter wins over an earlier one.
    params.0.iter().enumerate().rev().filter(|(_, param)| !param.disabled).find(|(_, param)| {
        let brought = entry_param(param).filter(|_| !matches!(param.name.as_str(), REMOVE_CLASSES | REMOVE_PREFIXES | REMOVE_FEATURES));
        brought.is_some_and(|(of, _, code)| {
            let named = name_and_code(&param.name, &param.value).is_ok_and(|(name, _)| strip_at(name) == strip_at(&entry.name));
            of == kind && named && code == entry.code
        })
    })
}

/// The entries of the font that `param`, a Replace parameter, Remove Classes or Remove Prefixes, names and that are neither
/// in `entries` nor brought by a parameter of `all`: it does nothing for them. Remove Features also keeps features
/// from being generated ([`removed_features`]), so nothing is said of it.
pub fn missing_entries<'a>(entries: &Features, all: impl Iterator<Item = &'a Param>, param: &Param) -> Vec<String> {
    if param.name == REMOVE_FEATURES {
        return Vec::new();
    }
    let Some((kind, mut names, _)) = entry_param(param) else { return Vec::new() };
    if names.is_empty() {
        return names;
    }
    let (list, adds) = match kind {
        EntryKind::Class => (&entries.classes, ADD_CLASS),
        EntryKind::Prefix => (&entries.prefixes, ADD_PREFIX),
        EntryKind::Feature => (&entries.features, ADD_FEATURE),
    };
    let added = all.filter(|p| p.name == adds).filter_map(|p| name_and_code(adds, &p.value).ok()).map(|(name, _)| name);
    let there: HashSet<&str> = list.iter().map(|entry| entry.name.as_str()).chain(added).map(strip_at).collect();
    names.retain(|name| !there.contains(strip_at(name)));
    names
}

fn add(entries: &mut Features, list: List, param: &str, value: &Value) -> Result<(), FeatureError> {
    let (name, code) = name_and_code(param, value)?;
    let name = match list {
        List::Classes => strip_at(name),
        List::Prefixes | List::Features => name,
    };
    list.of(entries).push(Snippet { name: name.to_string(), code: code.to_string(), ..Snippet::default() });
    Ok(())
}

fn replace(entries: &mut Features, list: List, param: &str, value: &Value) -> Result<(), FeatureError> {
    let (name, code) = name_and_code(param, value)?;
    if let Some(entry) = list.of(entries).iter_mut().find(|e| list.named(e, name)) {
        entry.code = code.to_string();
        entry.automatic = false;
    }
    Ok(())
}

fn remove(entries: &mut Features, list: List, param: &str, value: &Value) -> Result<(), FeatureError> {
    let names = name_list(param, value)?;
    let key = |name: &str| -> String {
        match list {
            List::Classes => strip_at(name).to_string(),
            List::Prefixes | List::Features => name.to_string(),
        }
    };
    let names: HashSet<String> = names.iter().map(|n| key(n)).collect();
    list.of(entries).retain(|e| !names.contains(&key(&e.name)));
    if matches!(list, List::Features) {
        // `aalt` lists features by tag, and may list only those the font has.
        for entry in entries.features.iter_mut().filter(|e| e.name == "aalt") {
            entry.code = without_feature_references(&entry.code, &names);
        }
    }
    Ok(())
}

/// The features the Remove Features parameters of `params` name and `entries`, the code after
/// every parameter, does not have: nothing is generated for them (glyphsLib's `builder/
/// custom_params.py`, `RemoveFeaturesParamHandler`). Values that are no list of names are skipped;
/// [`apply_instance_params`] refuses them.
pub fn removed_features(entries: &Features, params: &Params) -> Vec<String> {
    let mut out: Vec<String> = params
        .0
        .iter()
        .filter(|p| !p.disabled && p.name == REMOVE_FEATURES)
        .filter_map(|p| name_list(REMOVE_FEATURES, &p.value).ok())
        .flatten()
        .filter(|name| !entries.features.iter().any(|e| !e.disabled && e.name == *name))
        .collect();
    out.sort();
    out.dedup();
    out
}

/// `code` without the `feature <tag>;` statements that name one of `tags`; a line that held
/// nothing else goes with them. Comments stay.
fn without_feature_references(code: &str, tags: &HashSet<String>) -> String {
    let mut out: Vec<String> = Vec::new();
    for line in code.split('\n') {
        let (statements, comment) = line.split_at(line.find('#').unwrap_or(line.len()));
        let names_a_tag = |s: &str| {
            s.trim().strip_prefix("feature").filter(|rest| rest.starts_with(char::is_whitespace)).is_some_and(|tag| tags.contains(tag.trim()))
        };
        if !statements.contains(';') || !statements.split(';').any(names_a_tag) {
            out.push(line.to_string());
            continue;
        }
        let kept: String = statements.split_inclusive(';').filter(|s| !names_a_tag(s.trim_end_matches(';'))).collect();
        if !kept.trim().is_empty() || !comment.is_empty() {
            out.push(format!("{kept}{comment}"));
        }
    }
    out.join("\n")
}

/// The names of a list parameter: an array of names, or one text with the names separated by
/// commas or line breaks. Names are trimmed; empty ones are skipped.
fn name_list(param: &str, value: &Value) -> Result<Vec<String>, FeatureError> {
    let texts: Vec<&str> = match value {
        Value::Array(items) => items
            .items
            .iter()
            .map(|item| item.as_str().ok_or_else(|| malformed(param, "lists something that is not a name")))
            .collect::<Result<_, _>>()?,
        Value::String(text) => text.as_str().split([',', '\n', '\r']).collect(),
        _ => return Err(malformed(param, "needs a list of names")),
    };
    let names: Vec<String> = texts.iter().map(|t| t.trim()).filter(|t| !t.is_empty()).map(str::to_string).collect();
    if names.len() > MAX_REMOVED_NAMES {
        return Err(malformed(param, &format!("lists more than {MAX_REMOVED_NAMES} names")));
    }
    Ok(names)
}

/// The `size` feature's code for an `Optical Size` value: `parameters` with the design size,
/// the subfamily and the range in decipoints, and the menu name for Windows and Mac.
fn size_feature(value: &Value) -> Result<String, FeatureError> {
    const WHAT: &str = "needs five values separated by semicolons: design size, subfamily, range start, range end (whole decipoints from 0 to 65535) and a menu name";
    let text = value.as_str().ok_or_else(|| malformed(OPTICAL_SIZE, WHAT))?;
    let mut parts = text.splitn(5, ';').map(str::trim);
    let mut number =
        || -> Result<u16, FeatureError> { parts.next().and_then(|p| p.parse::<u16>().ok()).ok_or_else(|| malformed(OPTICAL_SIZE, WHAT)) };
    let (design, subfamily, start, end) = (number()?, number()?, number()?, number()?);
    let name = parts.next().ok_or_else(|| malformed(OPTICAL_SIZE, WHAT))?;
    // The feature file specification: a subfamily of 0 has no range and no menu name.
    if subfamily == 0 {
        return Ok(format!("parameters {design} 0 0 0;"));
    }
    let mut code = format!("parameters {design} {subfamily} {start} {end};");
    if !name.is_empty() {
        code.push_str(&format!("\nsizemenuname 3 1 0x409 \"{}\";", windows_string(name)));
        if let Some(mac) = mac_string(name) {
            code.push_str(&format!("\nsizemenuname 1 0 0 \"{mac}\";"));
        }
    }
    Ok(code)
}

/// A string for a Windows name record: `"`, `\` and everything outside printable ASCII as
/// `\XXXX` UTF-16 code units.
fn windows_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c == ' ' || (c.is_ascii_graphic() && c != '"' && c != '\\') {
            out.push(c);
        } else {
            let mut units = [0u16; 2];
            for unit in c.encode_utf16(&mut units) {
                out.push_str(&format!("\\{unit:04x}"));
            }
        }
    }
    out
}

/// A string for a Mac name record (Mac Roman), or `None` when the text has characters outside
/// printable ASCII, which the Mac record is left out for.
fn mac_string(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\22"),
            '\\' => out.push_str("\\5c"),
            ' ' => out.push(' '),
            c if c.is_ascii_graphic() => out.push(c),
            _ => return None,
        }
    }
    Some(out)
}

#[cfg(test)]
#[path = "params_tests.rs"]
mod tests;
