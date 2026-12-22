//! `CustomFilter <title>.plist` beside a source: filters that belong to the files of one folder
//! (`docs/spec/05-font-view.md` § 6.5). The file is a property list holding a list of entries,
//! each a `name` with either a `predicate` or a `list` of glyph names. It is read, never written.

use std::collections::HashSet;

use glyphcraft_plist::Value as Plist;

use crate::filters::{check_filter_name, list_names};
use crate::predicate::{Expr, parse_predicate};
use crate::{MAX_FILTERS, MAX_GROUPS_BYTES, QueryError, fail, short};

/// Largest filter file read, in bytes.
pub const MAX_FILTER_FILE_BYTES: usize = MAX_GROUPS_BYTES;

/// The filters of one file, listed under `title`.
#[derive(Clone, Debug, PartialEq)]
pub struct FilterFile {
    pub title: String,
    pub filters: Vec<FileFilter>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FileFilter {
    pub name: String,
    pub rule: FileRule,
}

#[derive(Clone, Debug, PartialEq)]
pub enum FileRule {
    Predicate(Expr),
    /// Glyph names in the order Font View shows them.
    List(Vec<String>),
    /// Why the entry cannot be evaluated. It stays listed and matches nothing.
    Unreadable(String),
}

/// Reads a filter file (XML or old-style property list), keeping at most `room` entries of the
/// first [`MAX_FILTERS`]. Entries
/// without a usable name are left out and described in the second value, as are unreadable rules,
/// which stay listed; a file that cannot be read at all is an error.
pub fn parse_filter_file(title: &str, text: &str, room: usize) -> Result<(FilterFile, Vec<String>), QueryError> {
    let title = check_filter_name(title)?;
    if text.len() > MAX_FILTER_FILE_BYTES {
        return fail(format!("the filter file is larger than {MAX_FILTER_FILE_BYTES} bytes"));
    }
    let trimmed = text.trim_start_matches('\u{feff}').trim_start();
    let root = if trimmed.starts_with('<') {
        glyphcraft_plist::xmlplist::parse(trimmed).map(|d| d.root)
    } else {
        glyphcraft_plist::openstep::parse(trimmed).map(|d| d.root)
    }
    .map_err(|e| QueryError(format!("the filter file cannot be read: {e}")))?;
    let Plist::Array(entries) = root else { return fail("a filter file holds a list of filters") };
    let room = room.min(MAX_FILTERS);
    let mut problems = Vec::new();
    let mut filters: Vec<FileFilter> = Vec::new();
    let mut seen = HashSet::new();
    for (i, entry) in entries.items.iter().enumerate() {
        // Unusable entries count too, as each leaves a message.
        if i >= MAX_FILTERS {
            problems.push(format!("only the first {MAX_FILTERS} entries are read"));
            break;
        }
        if filters.len() >= room {
            problems.push(format!("only the first {room} filters are read"));
            break;
        }
        let Plist::Dict(d) = entry else {
            problems.push("an entry is not a dictionary".to_string());
            continue;
        };
        let name = match d.get("name") {
            Some(Plist::String(s)) => check_filter_name(s.as_str()),
            _ => fail("an entry has no `name`"),
        };
        let name = match name {
            Ok(n) => n,
            Err(e) => {
                problems.push(e.0);
                continue;
            }
        };
        if !seen.insert(name.clone()) {
            problems.push(format!("a second filter named `{}` is left out", short(&name)));
            continue;
        }
        let rule = match (d.get("predicate"), d.get("list")) {
            (Some(Plist::String(p)), _) => parse_predicate(p.as_str()).map(FileRule::Predicate),
            (None, Some(Plist::Array(list))) => list
                .items
                .iter()
                .map(|v| match v {
                    Plist::String(s) => Ok(s.as_str()),
                    _ => fail("`list` holds a value that is not text"),
                })
                .collect::<Result<Vec<_>, _>>()
                .and_then(list_names)
                .map(FileRule::List),
            _ => fail("the entry has neither a `predicate` text nor a `list`"),
        };
        let rule = rule.unwrap_or_else(|e| {
            problems.push(format!("{}: {}", short(&name), e.0));
            FileRule::Unreadable(e.0)
        });
        filters.push(FileFilter { name, rule });
    }
    Ok((FilterFile { title, filters }, problems))
}
