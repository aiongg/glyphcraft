//! `cargo xtask panels`: the generated panel reference.
//!
//! Reads `spec/panels.toml` (its header documents the fields), checks every query and command id
//! against the engine's command registry, and writes `docs/panels.md`: per panel the queries it reads
//! with the first sentence of each one's parameters doc, the commands it runs and the events after
//! which it re-reads, then the queries no panel reads. It also scans each panel's window modules for
//! engine ids written as string literals and warns about those the panel does not list, and compares
//! the window's own command tables with the engine's table of window commands. Not part of
//! `ci`: the modules belong to the egui window, which is being replaced.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use toml::{Table, Value};

const SPEC: &str = "spec/panels.toml";
const OUT: &str = "docs/panels.md";
/// Where `modules` paths start.
const UI_SRC: &str = "crates/ui/src";
/// The longest summary of a parameters doc the reference shows, in characters.
const SUMMARY_CHARS: usize = 200;

/// The change areas of a command event (`glyphcraft_engine::changes`, `docs/control-protocol.md`
/// § Events). Keep in step with the engine's list.
const AREAS: &[&str] = &[
    "glyphs",
    "axes",
    "metrics",
    "stems",
    "numbers",
    "masters",
    "instances",
    "info",
    "kerning",
    "features",
    "groups",
    "displayStrings",
    "files",
    "bitmapStrikes",
    "extra",
    "names",
];
/// Event kinds a `refresh` entry may name on its own.
const KINDS: &[&str] = &["document", "command", "interaction", "selection", "tool", "dialog", "error"];

/// What the reference needs to know about one engine command.
#[derive(Clone, Copy, Debug)]
pub struct Spec<'a> {
    pub id: &'a str,
    pub label: &'a str,
    pub params: &'a str,
    pub query: bool,
}

/// One `[[panel]]` table.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Panel {
    pub id: String,
    pub title: String,
    pub modules: Vec<String>,
    pub queries: Vec<String>,
    pub commands: Vec<String>,
    pub refresh: Vec<String>,
    pub notes: String,
}

fn strings(table: &Table, key: &str, panel: &str, errors: &mut Vec<String>) -> Vec<String> {
    match table.get(key) {
        None => Vec::new(),
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|v| match v.as_str() {
                Some(s) => Some(s.to_string()),
                None => {
                    errors.push(format!("panel `{panel}`: `{key}` must hold only strings"));
                    None
                }
            })
            .collect(),
        Some(_) => {
            errors.push(format!("panel `{panel}`: `{key}` must be a list of strings"));
            Vec::new()
        }
    }
}

/// The panels of `text`, in file order, or every problem with their shape.
pub fn parse(text: &str) -> Result<Vec<Panel>, Vec<String>> {
    let table = text.parse::<Table>().map_err(|e| vec![format!("{SPEC}: {e}")])?;
    let Some(rows) = table.get("panel").and_then(Value::as_array) else {
        return Err(vec![format!("{SPEC}: expected [[panel]] tables")]);
    };
    let mut errors = Vec::new();
    let mut panels = Vec::new();
    let mut ids = BTreeSet::new();
    for (n, row) in rows.iter().enumerate() {
        let Some(t) = row.as_table() else {
            errors.push(format!("{SPEC}: panel {} is not a table", n + 1));
            continue;
        };
        let text_of = |key: &str| t.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
        let id = text_of("id");
        if id.is_empty() {
            errors.push(format!("{SPEC}: panel {} has no `id`", n + 1));
            continue;
        }
        if !ids.insert(id.clone()) {
            errors.push(format!("panel `{id}`: the id is used twice"));
        }
        let title = text_of("title");
        if title.is_empty() {
            errors.push(format!("panel `{id}`: no `title`"));
        }
        panels.push(Panel {
            modules: strings(t, "modules", &id, &mut errors),
            queries: strings(t, "queries", &id, &mut errors),
            commands: strings(t, "commands", &id, &mut errors),
            refresh: strings(t, "refresh", &id, &mut errors),
            notes: text_of("notes"),
            title,
            id,
        });
    }
    if errors.is_empty() { Ok(panels) } else { Err(errors) }
}

/// Is `entry` a `refresh` value the header of `spec/panels.toml` documents?
fn known_refresh(entry: &str) -> bool {
    match entry.strip_prefix("command:") {
        Some(area) => area == "glyphOrder" || AREAS.contains(&area),
        None => KINDS.contains(&entry),
    }
}

/// Errors: unknown ids, a `queries` entry that is not a query, an unknown `refresh` entry.
pub fn check(panels: &[Panel], specs: &[Spec]) -> Vec<String> {
    let by_id: BTreeMap<&str, &Spec> = specs.iter().map(|s| (s.id, s)).collect();
    let mut errors = Vec::new();
    for p in panels {
        for q in &p.queries {
            match by_id.get(q.as_str()) {
                None => errors.push(format!("panel `{}`: query `{q}` is not an engine command", p.id)),
                Some(s) if !s.query => errors.push(format!("panel `{}`: `{q}` is listed under queries but changes the document", p.id)),
                Some(_) => {}
            }
        }
        for c in &p.commands {
            if !by_id.contains_key(c.as_str()) {
                errors.push(format!("panel `{}`: command `{c}` is not an engine command", p.id));
            }
        }
        for r in &p.refresh {
            if !known_refresh(r) {
                errors.push(format!("panel `{}`: unknown refresh event `{r}` (see the header of {SPEC})", p.id));
            }
        }
    }
    errors
}

/// The strings written as literals in Rust `code` that are made only of command-id characters and
/// hold a dot: `"glyph.newGlyph"`. A candidate is whatever sits between two quotes, so a literal
/// with spaces or escapes never matches.
pub fn id_literals(code: &str) -> BTreeSet<&str> {
    let mut found = BTreeSet::new();
    let mut rest = code;
    while let Some(open) = rest.find('"') {
        let after = rest.get(open + 1..).unwrap_or_default();
        let len = after.find(|c: char| !(c.is_ascii_alphanumeric() || c == '.')).unwrap_or(after.len());
        let candidate = after.get(..len).unwrap_or_default();
        if after.get(len..).is_some_and(|t| t.starts_with('"'))
            && candidate.starts_with(|c: char| c.is_ascii_alphabetic())
            && candidate.contains('.')
            && candidate.split('.').all(|part| !part.is_empty())
        {
            found.insert(candidate);
        }
        rest = after;
    }
    found
}

/// Test code of the window: whole files and the `#[cfg(test)]` tail of the others are skipped.
fn is_test_file(path: &Path) -> bool {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    name.contains("tests") || name == "testing.rs" || path.components().any(|c| c.as_os_str() == "tests")
}

fn rust_files(path: &Path, out: &mut Vec<std::path::PathBuf>) {
    if path.is_dir() {
        let mut entries: Vec<_> = std::fs::read_dir(path).into_iter().flatten().flatten().map(|e| e.path()).collect();
        entries.sort();
        for e in entries {
            rust_files(&e, out);
        }
    } else if path.extension().is_some_and(|x| x == "rs") && !is_test_file(path) {
        out.push(path.to_path_buf());
    }
}

/// Warnings: module paths that do not exist, and engine ids in a panel's modules that it does not list.
pub fn scan(root: &Path, panels: &[Panel], specs: &[Spec]) -> Vec<String> {
    let known: BTreeSet<&str> = specs.iter().map(|s| s.id).collect();
    let mut warnings = Vec::new();
    for p in panels {
        let listed: BTreeSet<&str> = p.queries.iter().chain(&p.commands).map(String::as_str).collect();
        let mut files = Vec::new();
        for m in &p.modules {
            let path = root.join(UI_SRC).join(m);
            if !path.exists() {
                warnings.push(format!("panel `{}`: module `{m}` does not exist under {UI_SRC}", p.id));
                continue;
            }
            rust_files(&path, &mut files);
        }
        let mut missing = BTreeSet::new();
        for f in files {
            let Ok(text) = std::fs::read_to_string(&f) else { continue };
            let code = text.split("#[cfg(test)]").next().unwrap_or_default();
            for id in id_literals(code) {
                if known.contains(id) && !listed.contains(id) {
                    missing.insert(id.to_string());
                }
            }
        }
        for id in missing {
            warnings.push(format!("panel `{}`: `{id}` is in its modules but not in queries or commands", p.id));
        }
    }
    warnings
}

/// The first sentence of a parameters doc: the text after the leading `{…}` parameter list, up to
/// the first full stop or the result arrow.
pub fn summary(params: &str) -> String {
    let text = params.trim_start();
    let mut body = text;
    if text.starts_with('{') {
        let mut depth = 0usize;
        for (i, c) in text.char_indices() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        body = text.get(i + 1..).unwrap_or_default();
                        break;
                    }
                }
                _ => {}
            }
        }
    }
    let body = body.trim();
    let end = [body.find(". "), body.find(" →"), body.find('→')].into_iter().flatten().min().unwrap_or(body.len());
    let sentence = body.get(..end).unwrap_or(body).trim().trim_end_matches('.');
    let mut out: String = sentence.chars().take(SUMMARY_CHARS).collect();
    if sentence.chars().count() > SUMMARY_CHARS {
        out.push('…');
    }
    out
}

fn cell(text: &str) -> String {
    text.replace('|', "\\|").replace('\n', " ")
}

fn code_list(items: &[String]) -> String {
    if items.is_empty() { "none".into() } else { items.iter().map(|i| format!("`{i}`")).collect::<Vec<_>>().join(", ") }
}

pub fn render(panels: &[Panel], specs: &[Spec]) -> String {
    let by_id: BTreeMap<&str, &Spec> = specs.iter().map(|s| (s.id, s)).collect();
    let read: BTreeSet<&str> = panels.iter().flat_map(|p| p.queries.iter().map(String::as_str)).collect();
    let queries: Vec<&Spec> = specs.iter().filter(|s| s.query).collect();
    let unread: Vec<&&Spec> = queries.iter().filter(|s| !read.contains(s.id)).collect();
    let mut out = String::new();
    let _ = writeln!(out, "# Panel reference\n");
    let _ = writeln!(out, "Generated by `cargo xtask panels` from `{SPEC}`; do not edit.\n");
    let _ = writeln!(
        out,
        "For each panel, dialog group and window area a UI shows: the engine queries that give it what to draw, the commands its controls run, and the events after which it reads its queries again (`docs/control-protocol.md` § Events; the header of `{SPEC}` explains the refresh names). The modules are the files of the current window that build the panel.\n"
    );
    let _ = writeln!(
        out,
        "**{} panels. {} of {} queries are read by a panel; {} are not.**\n",
        panels.len(),
        queries.len() - unread.len(),
        queries.len(),
        unread.len()
    );
    for p in panels {
        let _ = writeln!(out, "## {} (`{}`)\n", p.title, p.id);
        if !p.notes.is_empty() {
            let _ = writeln!(out, "{}\n", p.notes);
        }
        let _ = writeln!(out, "- Refresh on: {}", code_list(&p.refresh));
        let _ = writeln!(out, "- Modules: {}\n", code_list(&p.modules));
        if !p.queries.is_empty() {
            let _ = writeln!(out, "| Query | Label | Reads |\n|---|---|---|");
            for q in &p.queries {
                let (label, what) = by_id.get(q.as_str()).map(|s| (s.label, summary(s.params))).unwrap_or_default();
                let _ = writeln!(out, "| `{q}` | {} | {} |", cell(label), cell(&what));
            }
            let _ = writeln!(out);
        }
        if !p.commands.is_empty() {
            let items: Vec<String> = p
                .commands
                .iter()
                .map(|c| match by_id.get(c.as_str()) {
                    Some(s) => format!("`{c}` ({})", s.label),
                    None => format!("`{c}`"),
                })
                .collect();
            let _ = writeln!(out, "Commands: {}.\n", items.join(", "));
        }
    }
    let _ = writeln!(out, "## Queries no panel reads\n");
    if unread.is_empty() {
        let _ = writeln!(out, "None.");
    } else {
        let _ = writeln!(out, "| Query | Label | Reads |\n|---|---|---|");
        for s in unread {
            let _ = writeln!(out, "| `{}` | {} | {} |", s.id, cell(s.label), cell(&summary(s.params)));
        }
    }
    out
}

/// Window commands that belong to the window's own docking, which `glyphcraft_engine::window_commands` leaves out.
const DOCK_COMMANDS: &[&str] = &["window.togglePanel", "window.resetLayout"];

/// One line per difference between the window's own command tables and the engine's table of window commands.
fn window_table_drift() -> Vec<String> {
    use glyphcraft_engine::window_commands::{WINDOW_COMMANDS, find};
    use glyphcraft_ui::shell::commands::{MODULES, shown_shortcut};
    let own = || MODULES.iter().flat_map(|m| m.commands.iter());
    let mut out = Vec::new();
    for c in own().filter(|c| !DOCK_COMMANDS.contains(&c.id)) {
        let Some(row) = find(c.id) else {
            out.push(format!("{}: not in the engine's table", c.id));
            continue;
        };
        if (row.label, row.menu, row.shortcut) != (c.label, c.menu, shown_shortcut(c)) {
            out.push(format!("{}: another label, menu or shortcut in the engine's table", c.id));
        }
        if row.params != c.params {
            out.push(format!("{}: another params doc in the engine's table", c.id));
        }
    }
    out.extend(WINDOW_COMMANDS.iter().filter(|row| !own().any(|c| c.id == row.id)).map(|row| format!("{}: not a window command", row.id)));
    out
}

pub fn run(root: &Path, check_only: bool) -> Result<(), String> {
    let text = std::fs::read_to_string(root.join(SPEC)).map_err(|e| format!("{SPEC}: {e}"))?;
    let panels = parse(&text).map_err(|errors| {
        for e in &errors {
            eprintln!("  {e}");
        }
        format!("{} problem(s) in {SPEC}", errors.len())
    })?;
    let specs: Vec<Spec> =
        glyphcraft_engine::command_specs().iter().map(|c| Spec { id: c.id, label: c.label, params: c.params, query: !c.journal }).collect();
    let errors = check(&panels, &specs);
    for w in scan(root, &panels, &specs) {
        eprintln!("warning: {w}");
    }
    if !errors.is_empty() {
        for e in &errors {
            eprintln!("  {e}");
        }
        return Err(format!("{} problem(s) in {SPEC}", errors.len()));
    }
    let drift = window_table_drift();
    if !drift.is_empty() {
        for d in &drift {
            eprintln!("  {d}");
        }
        return Err(format!(
            "{} window command(s) differ between crates/ui and crates/engine-automation/src/window_commands/table.rs: change one so they agree",
            drift.len()
        ));
    }
    let doc = render(&panels, &specs);
    let path = root.join(OUT);
    if check_only {
        let current = std::fs::read_to_string(&path).unwrap_or_default();
        if current != doc {
            return Err(format!("{OUT} is out of date: run `cargo xtask panels` and commit the result"));
        }
        println!("panels: {OUT} is up to date");
    } else {
        std::fs::write(&path, &doc).map_err(|e| format!("{}: {e}", path.display()))?;
        println!("panels: wrote {OUT} ({} panels)", panels.len());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOML: &str = r#"
[[panel]]
id = "fontView"
title = "Font View"
modules = ["panels/font_view"]
queries = ["fontView.queryGlyphs"]
commands = ["glyph.newGlyph"]
refresh = ["document", "command:glyphs", "command:glyphOrder"]
notes = "The glyphs | as cells."

[[panel]]
id = "infoBox"
title = "Info box"
queries = ["glyph.newGlyph", "info.unknown"]
refresh = ["selection", "command:colours"]

[[panel]]
id = "kerning.window"
title = "Kerning window"
commands = ["kerning.missing"]
"#;

    fn specs() -> Vec<Spec<'static>> {
        vec![
            Spec {
                id: "fontView.queryGlyphs",
                label: "Query Glyphs",
                params: "{text?: string, filter?: {kind: 'category'}} the shown glyphs in order. More text → {glyphs}",
                query: true,
            },
            Spec { id: "glyph.newGlyph", label: "New Glyph", params: "{name: string} add a glyph → {name}", query: false },
            Spec { id: "kerning.listPairs", label: "List Kerning Pairs", params: "{master?: id} every pair", query: true },
        ]
    }

    #[test]
    fn three_panels_parse_check_and_render() {
        let panels = parse(TOML).unwrap();
        assert_eq!(panels.len(), 3);
        assert_eq!(panels[0].modules, ["panels/font_view"]);
        assert!(panels[2].queries.is_empty());

        let errors = check(&panels, &specs());
        assert_eq!(errors.len(), 4, "{errors:#?}");
        assert!(errors.iter().any(|e| e.contains("`glyph.newGlyph` is listed under queries")), "{errors:#?}");
        assert!(errors.iter().any(|e| e.contains("query `info.unknown` is not an engine command")), "{errors:#?}");
        assert!(errors.iter().any(|e| e.contains("refresh event `command:colours`")), "{errors:#?}");
        assert!(errors.iter().any(|e| e.contains("command `kerning.missing`")), "{errors:#?}");
        assert!(check(&panels[..1], &specs()).is_empty());

        let doc = render(&panels[..1], &specs());
        assert!(doc.contains("## Font View (`fontView`)"), "{doc}");
        assert!(doc.contains("| `fontView.queryGlyphs` | Query Glyphs | the shown glyphs in order |"), "{doc}");
        assert!(doc.contains("Commands: `glyph.newGlyph` (New Glyph)."), "{doc}");
        assert!(doc.contains("- Refresh on: `document`, `command:glyphs`, `command:glyphOrder`"), "{doc}");
        assert!(doc.contains("**1 panels. 1 of 2 queries are read by a panel; 1 are not.**"), "{doc}");
        let unread = doc.find("## Queries no panel reads").unwrap();
        assert!(doc[unread..].contains("| `kerning.listPairs` | List Kerning Pairs | every pair |"), "{doc}");
    }

    #[test]
    fn a_reused_id_and_a_missing_title_are_refused() {
        let errors = parse("[[panel]]\nid = \"a\"\ntitle = \"A\"\n[[panel]]\nid = \"a\"\n").unwrap_err();
        assert_eq!(errors.len(), 2, "{errors:#?}");
    }

    #[test]
    fn id_literals_finds_only_whole_id_strings() {
        let code = r#"app.run("glyph.newGlyph", json!({"name": "a.alt"})); let s = "not an.id"; let t = "x."; f("kerning.getPair")"#;
        let found: Vec<&str> = id_literals(code).into_iter().collect();
        assert_eq!(found, ["a.alt", "glyph.newGlyph", "kerning.getPair"]);
    }

    #[test]
    fn summary_skips_the_parameter_list_and_stops_at_the_first_sentence() {
        assert_eq!(summary("{a: {b: 1}} every pair. Then more"), "every pair");
        assert_eq!(summary("{} the state → {on}"), "the state");
        assert_eq!(summary("no braces here"), "no braces here");
    }
}
