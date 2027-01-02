//! The list of all differences as a file to send on: a web page, Markdown or plain text, by the ending of its name. It is in
//! English whatever language the window is in.

use std::fmt::Write as _;
use std::path::Path;

use super::data::{self, GLYPHS, KINDS, Made, SECTIONS, Words};

/// What a cell says of a font that lacks the value.
const NONE: &str = "–";

/// One table: its title, the heads of its columns and its rows.
struct Table {
    title: &'static str,
    head: Vec<String>,
    rows: Vec<Vec<String>>,
}

/// The tables of a comparison. `names` are those of its columns; `on` the kinds of glyph differences that are listed.
fn tables(made: &Made, names: &[String], on: [bool; 6]) -> Vec<Table> {
    let mut all = Vec::new();
    for (section, (title, _)) in SECTIONS.into_iter().enumerate() {
        let (head, rows) = if section == GLYPHS {
            let head = ["Glyph", "Difference"].into_iter().map(str::to_owned).chain(names.iter().cloned()).collect();
            (head, glyph_rows(made, on))
        } else {
            let head = std::iter::once(String::new()).chain(names.iter().cloned()).collect();
            let rows = made.rows.get(section).into_iter().flatten();
            let rows = rows
                .map(|row| {
                    let cells = row.cells.iter().map(|cell| cell.as_ref().map_or_else(|| NONE.to_owned(), Words::english));
                    std::iter::once(row.label.english()).chain(cells).collect()
                })
                .collect();
            (head, rows)
        };
        if !rows.is_empty() {
            all.push(Table { title, head, rows });
        }
    }
    all
}

/// A row for each way in which a glyph differs.
fn glyph_rows(made: &Made, on: [bool; 6]) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    for glyph in made.glyphs.iter().filter(|glyph| glyph.listed(on)) {
        let row = |what: &str, cells: Vec<String>| [glyph.name.clone(), what.to_owned()].into_iter().chain(cells).collect::<Vec<_>>();
        if glyph.missing() {
            let cells = glyph.has.iter().map(|has| if *has { "Yes" } else { "Missing" }.to_owned()).collect();
            rows.push(row("Glyph", cells));
        }
        for (kind, (name, _)) in KINDS.into_iter().enumerate() {
            if on.get(kind) != Some(&true) || !glyph.differs(kind) {
                continue;
            }
            let classes = glyph.same.get(kind);
            let cells = made.columns.iter().enumerate().map(|(at, column)| {
                let words = data::shown(column, &glyph.name, kind).english().to_owned();
                if words.is_empty() {
                    return NONE.to_owned();
                }
                // Two drawings can have the same number of paths, and two places of anchors the same names.
                let other = classes.and_then(|classes| classes.get(at)).is_some_and(|class| *class != 0);
                let as_first = made.columns.first().is_some_and(|first| data::shown(first, &glyph.name, kind).english() == words);
                if other && as_first { format!("{words}, changed") } else { words }
            });
            rows.push(row(name, cells.collect()));
        }
        if on == [true; 6] {
            for other in &glyph.other {
                rows.push(row(super::body::other_name(other), made.columns.iter().map(|_| String::new()).collect()));
            }
        }
    }
    rows
}

/// The text of the report, in the form the ending of `path` names.
pub fn text(path: &Path, made: &Made, names: &[String], on: [bool; 6]) -> String {
    let tables = tables(made, names, on);
    let title = "Differences";
    let under = names.join(" ↔ ");
    let none = tables.is_empty().then_some("No differences");
    let more = made.more.then_some("There are more differences than are listed here.");
    match path.extension().and_then(|end| end.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("md") => markdown(title, &under, &tables, none.or(more)),
        Some("txt") => plain(title, &under, &tables, none.or(more)),
        _ => html(title, &under, &tables, none.or(more)),
    }
}

fn html(title: &str, under: &str, tables: &[Table], note: Option<&str>) -> String {
    let safe = |words: &str| words.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let mut out = format!(
        "<!doctype html>\n<meta charset=\"utf-8\">\n<title>{title}</title>\n<style>body{{font:14px/1.5 system-ui,sans-serif;margin:32px}}\
         table{{border-collapse:collapse;margin-bottom:24px}}th,td{{border-bottom:1px solid #ddd;padding:4px 16px 4px 0;text-align:left;\
         vertical-align:top}}</style>\n<h1>{title}</h1>\n<p>{}</p>\n",
        safe(under)
    );
    for table in tables {
        let line = |cells: &[String], tag: &str| cells.iter().map(|cell| format!("<{tag}>{}</{tag}>", safe(cell))).collect::<String>();
        let _ = writeln!(out, "<h2>{}</h2>\n<table>\n<tr>{}</tr>", table.title, line(&table.head, "th"));
        for row in &table.rows {
            let _ = writeln!(out, "<tr>{}</tr>", line(row, "td"));
        }
        out.push_str("</table>\n");
    }
    if let Some(note) = note {
        let _ = writeln!(out, "<p>{note}</p>");
    }
    out
}

fn markdown(title: &str, under: &str, tables: &[Table], note: Option<&str>) -> String {
    let line =
        |cells: &[String]| format!("| {} |", cells.iter().map(|cell| cell.replace('\\', "\\\\").replace('|', "\\|")).collect::<Vec<_>>().join(" | "));
    let mut out = format!("# {title}\n\n{under}\n");
    for table in tables {
        let _ = writeln!(out, "\n## {}\n\n{}\n|{}", table.title, line(&table.head), " --- |".repeat(table.head.len()));
        for row in &table.rows {
            let _ = writeln!(out, "{}", line(row));
        }
    }
    if let Some(note) = note {
        let _ = writeln!(out, "\n{note}");
    }
    out
}

fn plain(title: &str, under: &str, tables: &[Table], note: Option<&str>) -> String {
    let mut out = format!("{title}\n{under}\n");
    for table in tables {
        let _ = writeln!(out, "\n{}\n{}", table.title, table.head.join("\t"));
        for row in &table.rows {
            let _ = writeln!(out, "{}", row.join("\t"));
        }
    }
    if let Some(note) = note {
        let _ = writeln!(out, "\n{note}");
    }
    out
}
