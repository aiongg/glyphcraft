//! Checking and comparing the records of custom glyph data files, for the commands that edit
//! them (`glyphData.readFile`, `.writeFile`, `.setEntries`, `.compareFiles`).
//!
//! [`problems`] finds what makes a file ambiguous for lookup: two records with one name or one
//! code point, and names that break the naming rules. [`compare`] matches two files' records by
//! name and lists the fields that differ.

use std::collections::{HashMap, HashSet};

use crate::names::validate;
use crate::record::{FIELDS, Record};

/// Most problems [`problems`] lists; the rest are counted in the last one.
pub const MAX_PROBLEMS: usize = 1000;

/// Something wrong with one record, or with a file as a whole when `name` is `None`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub name: Option<String>,
    /// The line the record starts on, when the records came from a file.
    pub line: Option<usize>,
    pub message: String,
}

/// The problems of `records`, in record order. `lines` gives each record's line in its file
/// (parallel to `records`; empty when they did not come from a file).
pub fn problems(records: &[Record], lines: &[usize]) -> Vec<Problem> {
    let mut out = Vec::new();
    let mut skipped = 0usize;
    let mut push = |out: &mut Vec<Problem>, r: &Record, line: Option<usize>, message: String| {
        if out.len() < MAX_PROBLEMS {
            out.push(Problem { name: Some(r.name.clone()), line, message });
        } else {
            skipped += 1;
        }
    };
    let mut names: HashMap<&str, Option<usize>> = HashMap::new();
    let mut code_points: HashMap<u32, &str> = HashMap::new();
    for (i, r) in records.iter().enumerate() {
        let line = lines.get(i).copied();
        if let Err(e) = validate(&r.name, false) {
            push(&mut out, r, line, format!("invalid name `{}`: {e}", r.name));
        }
        if let Some(production) = r.production.as_deref().filter(|p| !p.is_empty())
            && let Err(e) = validate(production, false)
        {
            push(&mut out, r, line, format!("invalid production name `{production}`: {e}"));
        }
        for alt in &r.alt_names {
            if let Err(e) = validate(alt, false) {
                push(&mut out, r, line, format!("invalid alternative name `{alt}`: {e}"));
            }
        }
        match names.get(r.name.as_str()) {
            Some(first) => {
                let at = first.map(|l| format!(" (first on line {l})")).unwrap_or_default();
                push(&mut out, r, line, format!("the name `{}` is given twice{at}", r.name));
            }
            None => {
                names.insert(&r.name, line);
            }
        }
        if let Some(cp) = r.unicode {
            match code_points.get(&cp) {
                Some(other) if *other != r.name => push(&mut out, r, line, format!("U+{cp:04X} is also the code point of `{other}`")),
                Some(_) => {}
                None => {
                    code_points.insert(cp, &r.name);
                }
            }
        }
    }
    if skipped > 0 {
        out.push(Problem { name: None, line: None, message: format!("more problems, not listed: {skipped}") });
    }
    out
}

/// One record present in both files with different fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub name: String,
    /// Attribute name (from [`FIELDS`]), the value in the first file, the value in the second.
    pub fields: Vec<(&'static str, Option<String>, Option<String>)>,
}

/// Two files compared record by record, matched by name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Comparison {
    /// Names only the second file has, in its order.
    pub added: Vec<String>,
    /// Names only the first file has, in its order.
    pub removed: Vec<String>,
    /// Records in both whose fields differ, in the first file's order.
    pub changed: Vec<Change>,
}

/// Compares `a` with `b`. When a file gives a name twice, its first record counts.
pub fn compare(a: &[Record], b: &[Record]) -> Comparison {
    let mut by_name: HashMap<&str, &Record> = HashMap::new();
    for r in b {
        by_name.entry(&r.name).or_insert(r);
    }
    let mut seen: HashSet<&str> = HashSet::new();
    let mut out = Comparison::default();
    for r in a {
        if !seen.insert(&r.name) {
            continue;
        }
        let Some(other) = by_name.get(r.name.as_str()) else {
            out.removed.push(r.name.clone());
            continue;
        };
        let fields: Vec<_> = FIELDS
            .iter()
            .filter_map(|key| {
                let (x, y) = (r.field(key), other.field(key));
                (x != y).then_some((*key, x, y))
            })
            .collect();
        if !fields.is_empty() {
            out.changed.push(Change { name: r.name.clone(), fields });
        }
    }
    let mut added: HashSet<&str> = HashSet::new();
    for r in b {
        if !seen.contains(r.name.as_str()) && added.insert(&r.name) {
            out.added.push(r.name.clone());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Category;

    fn rec(name: &str, cp: Option<u32>) -> Record {
        Record { name: name.into(), category: Some(Category::Letter), unicode: cp, ..Record::default() }
    }

    #[test]
    fn problems_name_duplicates_code_points_and_bad_names() {
        let records = [rec("A", Some(0x41)), rec("A", None), rec("B", Some(0x41)), rec("b c", None)];
        let p = problems(&records, &[3, 4, 5, 6]);
        let messages: Vec<_> = p.iter().map(|p| (p.line, p.message.as_str())).collect();
        assert_eq!(p.len(), 3, "{messages:?}");
        assert_eq!(p[0].line, Some(4));
        assert!(p[0].message.contains("given twice"));
        assert!(p[1].message.contains("U+0041"));
        assert!(p[2].message.contains("invalid name"));
        assert!(problems(&[rec("A", Some(0x41)), rec("B", Some(0x42))], &[]).is_empty());
    }

    #[test]
    fn compare_lists_added_removed_and_changed_fields() {
        let mut changed = rec("B", Some(0x42));
        changed.script = Some("latin".into());
        let c = compare(&[rec("A", None), rec("B", Some(0x42)), rec("C", None)], &[changed, rec("C", None), rec("D", None)]);
        assert_eq!(c.added, ["D"]);
        assert_eq!(c.removed, ["A"]);
        assert_eq!(c.changed, [Change { name: "B".into(), fields: vec![("script", None, Some("latin".into()))] }]);
    }
}
