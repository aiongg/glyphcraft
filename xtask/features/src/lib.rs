//! `cargo features`: checks the feature list (`spec/features/*.toml`) and its status file (`spec/status.toml`).
//!
//! `spec/README.md` has the rules: numbers are unique and stand in their area and sub-group, an entry has only known
//! fields of the right kind, a part of the window names features that exist, and every number except those marked
//! `no` has exactly one status line with valid grades.

pub mod handbook;
pub mod layers;

mod dialogs;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use toml::{Table, Value};

/// Areas from this number on hold parts of the window: more fields, and no engine grade.
const FIRST_PART: u64 = 18;
const WHEN: &[&str] = &["v1", "later", "no"];
const GRADES: &[&str] = &["complete", "mostly", "partial", "none", "n/a"];
/// Where a row's key works.
const AT: &[&str] = &["letter", "line", "glyphs", "code", "select", "pen", "page", "box", "field"];

#[derive(Clone, Copy)]
enum Kind {
    Text,
    Texts,
    TextOrTexts,
    /// Pairs of a question and a suggestion.
    Pairs,
    Rows,
    Number,
    True,
}

const REQUIRED: &[&str] = &["id", "name", "what", "when", "ref"];
const FIELDS: &[(&str, Kind)] = &[
    ("id", Kind::Text),
    ("name", Kind::Text),
    ("what", Kind::Text),
    ("how", Kind::TextOrTexts),
    ("when", Kind::Text),
    ("ref", Kind::Text),
    ("fix", Kind::Text),
    ("why", Kind::Text),
    ("details", Kind::Texts),
    ("open", Kind::Pairs),
];
const PART_FIELDS: &[(&str, Kind)] =
    &[("serves", Kind::Texts), ("key", Kind::Text), ("buttons", Kind::Text), ("kind", Kind::Text), ("loses", Kind::Text), ("rows", Kind::Rows)];
const ROW: &[(&str, Kind)] = &[
    ("label", Kind::Text),
    ("level", Kind::Number),
    ("key", Kind::Text),
    ("at", Kind::Text),
    ("serves", Kind::Texts),
    ("note", Kind::Text),
    ("when", Kind::Text),
    ("system", Kind::True),
];
const HEADING: &[(&str, Kind)] = &[("heading", Kind::Text), ("serves", Kind::Texts), ("note", Kind::Text), ("when", Kind::Text)];
const LINE: &[(&str, Kind)] = &[("line", Kind::True), ("level", Kind::Number)];
const STATUS: &[(&str, Kind)] = &[("engine", Kind::Text), ("window", Kind::Text), ("old_window", Kind::Text), ("missing", Kind::Text)];

fn fits(value: &Value, kind: Kind) -> bool {
    let text = |v: &Value| v.as_str().is_some_and(|s| !s.trim().is_empty());
    let all = |test: &dyn Fn(&Value) -> bool| value.as_array().is_some_and(|a| a.iter().all(test));
    match kind {
        Kind::Text => text(value),
        Kind::Texts => all(&text),
        Kind::TextOrTexts => text(value) || all(&text),
        Kind::Pairs => all(&|v| v.as_array().is_some_and(|p| p.len() == 2 && p.iter().all(text))),
        Kind::Rows => all(&|v| v.is_table()),
        Kind::Number => value.as_integer().is_some_and(|n| n >= 0),
        Kind::True => value.as_bool() == Some(true),
    }
}

/// Unknown fields and fields of the wrong kind.
fn check_fields(place: &str, table: &Table, known: &[&[(&str, Kind)]], errors: &mut Vec<String>) {
    for (name, value) in table {
        match known.iter().copied().flatten().find(|(k, _)| k == name) {
            None => errors.push(format!("{place}: unknown field `{name}`")),
            Some((_, kind)) if !fits(value, *kind) => errors.push(format!("{place}: `{name}` is empty or of the wrong kind")),
            Some(_) => {}
        }
    }
}

fn text<'a>(table: &'a Table, key: &str) -> &'a str {
    table.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn tables<'a>(table: &'a Table, key: &str) -> Vec<&'a Table> {
    table.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_table).collect()
}

fn is_part(id: &str) -> bool {
    id.split('.').next().and_then(|n| n.parse::<u64>().ok()).is_some_and(|n| n >= FIRST_PART)
}

/// Is `id` the number `group` with one more level, a counting number from 1?
fn belongs(id: &str, group: &str) -> bool {
    id.strip_prefix(group)
        .and_then(|r| r.strip_prefix('.'))
        .is_some_and(|n| !n.starts_with('0') && n.bytes().all(|b| b.is_ascii_digit()) && !n.is_empty())
}

/// A dialog without a title bar is a question. It ends with one of its buttons, and the one that loses something stands apart.
fn check_question(place: &str, id: &str, f: &Table, errors: &mut Vec<String>) {
    let (kind, buttons, loses) = (text(f, "kind"), text(f, "buttons"), text(f, "loses"));
    if f.contains_key("kind") && (kind != "question" || !id.starts_with("23.")) {
        errors.push(format!("{place}: `kind` is only for a dialog of area 23, and only \"question\""));
    }
    if kind == "question" && buttons.is_empty() {
        errors.push(format!("{place}: a question needs `buttons`"));
    }
    if !loses.is_empty() && kind != "question" {
        errors.push(format!("{place}: only a question has `loses`"));
    } else if !loses.is_empty() && !buttons.contains(&format!("*{loses}*")) {
        errors.push(format!("{place}: `loses` = \"{loses}\" is none of its buttons"));
    }
}

fn check_row(place: &str, row: &Table, errors: &mut Vec<String>) {
    let known = if row.contains_key("line") {
        LINE
    } else if row.contains_key("heading") {
        HEADING
    } else {
        if !row.contains_key("label") {
            errors.push(format!("{place}: a row has no label, heading or line"));
        }
        ROW
    };
    check_fields(place, row, &[known], errors);
    if row.contains_key("when") && text(row, "when") != "later" {
        errors.push(format!("{place}: a row's `when` can only be \"later\""));
    }
    if row.contains_key("at") && !AT.contains(&text(row, "at")) {
        errors.push(format!("{place}: `at` = \"{}\" is none of {AT:?}", text(row, "at")));
    }
}

/// Every problem of the list `files` (name and content) and the status file. Without problems, the counts of features
/// and of parts of the window.
fn check(files: &[(String, String)], status: &str) -> Result<(usize, usize), Vec<String>> {
    let mut errors = Vec::new();
    let mut entries: BTreeMap<String, String> = BTreeMap::new(); // id, when
    let mut names: BTreeSet<(String, String)> = BTreeSet::new();
    let mut numbers: BTreeSet<String> = BTreeSet::new(); // of areas and sub-groups
    let mut serves: Vec<(String, String)> = Vec::new();
    for (file, content) in files {
        let area = match content.parse::<Table>() {
            Ok(t) => t,
            Err(e) => {
                errors.push(format!("{file}: {e}"));
                continue;
            }
        };
        let number = area.get("number").and_then(Value::as_integer).unwrap_or_default().to_string();
        if number == "0" || text(&area, "area").is_empty() || text(&area, "intro").is_empty() {
            errors.push(format!("{file}: an area needs number, area and intro"));
        }
        let groups = tables(&area, "group");
        for group in &groups {
            let g = text(group, "number");
            if text(group, "title").is_empty() || !(g == number && groups.len() == 1 || belongs(g, &number)) {
                errors.push(format!("{file}: the sub-group \"{g}\" has no title or stands in the wrong area"));
            }
            if !numbers.insert(g.to_string()) {
                errors.push(format!("{file}: the sub-group {g} is there twice"));
            }
            for f in tables(group, "f") {
                let id = text(f, "id");
                let place = format!("{file}: {id}");
                let part = is_part(id);
                if !belongs(id, g) {
                    errors.push(format!("{place} stands in the sub-group {g}"));
                }
                if entries.insert(id.to_string(), text(f, "when").to_string()).is_some() {
                    errors.push(format!("{place}: the number is given twice"));
                }
                // The names of the parts repeat what stands on the screen: unique only in their sub-group.
                let within = if part { g } else { "" };
                if !names.insert((within.to_string(), text(f, "name").to_string())) {
                    errors.push(format!("{place}: another entry has the name \"{}\"", text(f, "name")));
                }
                for key in REQUIRED.iter().filter(|k| !f.contains_key(**k)) {
                    errors.push(format!("{place}: no `{key}`"));
                }
                check_fields(&place, f, if part { &[FIELDS, PART_FIELDS] } else { &[FIELDS] }, &mut errors);
                match text(f, "when") {
                    "no" if !f.contains_key("why") => errors.push(format!("{place}: marked no, without `why`")),
                    when if !WHEN.contains(&when) => errors.push(format!("{place}: `when` = \"{when}\" is none of {WHEN:?}")),
                    "v1" if !part && !f.contains_key("how") => errors.push(format!("{place}: a v1 feature needs `how`")),
                    _ => {}
                }
                check_question(&place, text(f, "id"), f, &mut errors);
                if part && !f.contains_key("serves") {
                    errors.push(format!("{place}: no `serves`"));
                }
                let rows = tables(f, "rows");
                for row in &rows {
                    check_row(&place, row, &mut errors);
                }
                for t in std::iter::once(&f).chain(&rows) {
                    let named = t.get("serves").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
                    serves.extend(named.map(|s| (place.clone(), s.to_string())));
                }
            }
        }
    }
    for (place, id) in &serves {
        if is_part(id) || !entries.contains_key(id) {
            errors.push(format!("{place}: serves {id}, which is no feature"));
        }
    }
    match status.parse::<Table>() {
        Err(e) => errors.push(format!("status: {e}")),
        Ok(lines) => {
            for (id, line) in &lines {
                let place = format!("status: {id}");
                match entries.get(id).map(String::as_str) {
                    None => errors.push(format!("{place} is not in the list")),
                    Some("no") => errors.push(format!("{place} is marked no in the list and needs no line")),
                    Some(_) => {}
                }
                let Some(line) = line.as_table() else {
                    errors.push(format!("{place}: expected {{ engine = …, window = … }}"));
                    continue;
                };
                check_fields(&place, line, &[STATUS], &mut errors);
                if !line.contains_key("window") || line.contains_key("engine") == is_part(id) {
                    errors.push(format!("{place}: a feature has engine and window, a part of the window only window"));
                }
                for key in ["engine", "window", "old_window"] {
                    if line.contains_key(key) && !GRADES.contains(&text(line, key)) {
                        errors.push(format!("{place}: {key} = \"{}\" is none of {GRADES:?}", text(line, key)));
                    }
                }
            }
            errors.extend(
                entries.iter().filter(|(id, when)| *when != "no" && !lines.contains_key(*id)).map(|(id, _)| format!("status: no line for {id}")),
            );
        }
    }
    let parts = entries.keys().filter(|id| is_part(id)).count();
    if errors.is_empty() { Ok((entries.len() - parts, parts)) } else { Err(errors) }
}

/// The numbers of every entry and sub-group (Font Info is one, `22.1`).
fn numbers(files: &[(String, String)]) -> BTreeSet<String> {
    let mut numbers = BTreeSet::new();
    for (_, content) in files {
        let groups = content.parse::<Table>().ok().and_then(|area| area.get("group").and_then(Value::as_array).cloned());
        for group in groups.unwrap_or_default() {
            numbers.extend(group.get("number").and_then(Value::as_str).map(str::to_owned));
            let entries = group.get("f").and_then(Value::as_array).cloned().unwrap_or_default();
            numbers.extend(entries.iter().filter_map(|entry| entry.get("id").and_then(Value::as_str).map(str::to_owned)));
        }
    }
    numbers
}

pub fn run(root: &Path) -> Result<(), String> {
    let read = |path: &Path| std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()));
    let dir = root.join("spec/features");
    let mut paths: Vec<_> = std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?.flatten().map(|e| e.path()).collect();
    paths.retain(|p| p.extension().is_some_and(|e| e == "toml"));
    paths.sort();
    let mut files = Vec::new();
    for path in &paths {
        files.push((path.file_name().unwrap_or_default().to_string_lossy().into_owned(), read(path)?));
    }
    match check(&files, &read(&root.join("spec/status.toml"))?) {
        Ok((features, parts)) => {
            println!("features: {features} features and {parts} parts of the window in {} areas, each with its status", files.len());
            match handbook::check(root, &numbers(&files)) {
                Ok(named) => println!("handbook: the {named} pages that are named exist"),
                Err(wrong) => {
                    for line in &wrong {
                        eprintln!("  {line}");
                    }
                    return Err(format!("{} problem(s) in docs/handbook/pages.toml", wrong.len()));
                }
            }
            Ok(())
        }
        Err(errors) => {
            for e in &errors {
                eprintln!("  {e}");
            }
            Err(format!("{} problem(s) in spec/features and spec/status.toml (the rules are in spec/README.md)", errors.len()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRAWING: &str = r#"
number = 1
area = "Drawing"
intro = "Words."
[[group]]
number = "1.1"
title = "Lines"
[[group.f]]
id = "1.1.1"
name = "Draw a line"
what = "Click twice."
how = ["Pen", "Click"]
when = "v1"
ref = "Glyphs"
open = [["How long?", "any length"]]
[[group.f]]
id = "1.1.2"
name = "Draw by formula"
what = "Type it."
when = "no"
why = "Few need it."
ref = "ours"
"#;
    const PANELS: &str = r#"
number = 20
area = "Panels"
intro = "Words."
[[group]]
number = "20"
title = "Panels"
[[group.f]]
id = "20.1"
name = "Lines"
what = "The lines."
when = "v1"
ref = "Glyphs"
serves = ["1.1.1"]
rows = [{ heading = "Top" }, { label = "Length", key = "L", at = "letter", when = "later" }, { line = true }]
"#;
    const STATUS: &str = "\"1.1.1\" = { engine = \"mostly\", window = \"none\", missing = \"Curves\" }\n\"20.1\" = { window = \"none\" }\n";

    #[test]
    fn a_sound_list_passes_and_each_kind_of_mistake_is_named() {
        let run = |drawing: &str, panels: &str, status: &str| check(&[("a".into(), drawing.into()), ("b".into(), panels.into())], status);
        assert_eq!(run(DRAWING, PANELS, STATUS), Ok((2, 1)));
        let drawing = |from: &str, to: &str| run(&DRAWING.replacen(from, to, 1), PANELS, STATUS);
        let panels = |from: &str, to: &str| run(DRAWING, &PANELS.replacen(from, to, 1), STATUS);
        let status = |from: &str, to: &str| run(DRAWING, PANELS, &STATUS.replacen(from, to, 1));
        for (result, words) in [
            (drawing("id = \"1.1.2\"", "id = \"1.1.1\""), "given twice"),
            (drawing("id = \"1.1.2\"", "id = \"1.2.2\""), "stands in the sub-group"),
            (drawing("Draw by formula", "Draw a line"), "has the name"),
            (drawing("what = \"Type it.\"\n", ""), "no `what`"),
            (drawing("when = \"v1\"", "when = \"soon\""), "none of"),
            (drawing("how = [\"Pen\", \"Click\"]\n", ""), "needs `how`"),
            (drawing("why = \"Few need it.\"\n", ""), "without `why`"),
            (drawing("how =", "hwo ="), "unknown field `hwo`"),
            (drawing("[[\"How long?\", \"any length\"]]", "[\"How long?\"]"), "wrong kind"),
            (panels("[\"1.1.1\"]", "[\"1.1.9\"]"), "no feature"),
            (panels("label = \"Length\"", "lable = \"Length\""), "no label"),
            (panels("at = \"letter\"", "at = \"moon\""), "none of"),
            (status("\"20.1\"", "\"20.2\""), "no line for 20.1"),
            (status("\"20.1\"", "\"1.1.2\""), "marked no"),
            (status("mostly", "nearly"), "none of"),
            (status("{ window", "{ engine = \"none\", window"), "only window"),
        ] {
            let errors = result.unwrap_err();
            assert!(errors.iter().any(|e| e.contains(words)), "{words}: {errors:#?}");
        }
    }
}
