//! The menu bar as a query: every engine command with a menu path, in the window's menu order, with the user's
//! shortcuts, the Option alternates folded into their base rows, whether each row can be chosen now and why not, the
//! recent files under File › Open Recent, the open documents at the end of the Window menu, and the rows of macros and
//! filter modules. A new UI draws its menus from this; the window's view commands (shell commands) are its own and are
//! not listed.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Map, Value, json};

use super::availability::{Context, refused};
use super::*;
use crate::menu_tables::{self, MENU_ORDER};
use crate::params::Params;
use crate::shortcuts::Custom;

/// The command a recent file's row runs; its submenu takes the place of its own row.
const OPEN_RECENT: &str = "file.openRecent";
/// The row after which the Open Recent submenu comes.
const OPEN: &str = "file.open";
/// The submenu of File that lists the recent files.
const RECENT_MENU: &[&str] = &["File", "Open Recent"];
/// The command a document's row runs.
const ACTIVATE: &str = "document.activate";
/// The menu the open documents are listed in.
const WINDOW: &str = "Window";
/// The Window menu, as a row's path.
const WINDOW_MENU: &[&str] = &[WINDOW];
/// The submenu of Window that lists the documents past [`MAX_LISTED`].
const MORE_MENU: &[&str] = &["Window", "More Documents"];
/// Most documents the Window menu lists itself, as the window does.
const MAX_LISTED: usize = 32;
/// Most documents listed at all.
const MAX_DOCUMENTS: usize = 512;
/// The query that gives the rows of macros and filter modules, when it is registered.
const DYNAMIC_ROWS: &str = "menus.dynamicRows";
/// Deepest folder nesting of the Script menu read from it.
const MAX_SCRIPT_DEPTH: usize = 16;
/// Most rows read from one of its sections.
const MAX_DYNAMIC_ROWS: usize = 512;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "menus.bar",
        "Get Menu Bar",
        [],
        None,
        "{view?: \"edit\"|\"fontView\" (default edit), targets?: {glyphs?, layer?, points?, segments?, shapes?, anchors?, guides?, annotations?, hints?, corners?, caps?, segmentComponents?, brushes?, extraNodes?, image?} (what is chosen, as commands.availability takes it), textMode?: bool, dialogs?: [id] (commands whose dialog asks for what is missing), dynamic?: {reporters?, strike?, magnification?} (menus.dynamicRows' parameters)} → {menus: [{title, rows: [row]}]}: the menu bar. Menus in the order File, Edit, Font, Glyph, Path, Filter, View, Script, Window, Help, those without rows left out; in each, the engine commands with a menu path in registry order. A row is `{command, label, path, shortcut, enabled, disabledReason?, params?, tooltip?, checked?, edited?, alternate?: {command, label, shortcut, enabled, disabledReason?}}` or `{separator: true, path}`; `path` is the menu and its submenus, `shortcut` the user's own where set, else the default, null for none. enabled and disabledReason are commands.availability's answer for the same parameters. A command run while Option is held is the `alternate` of its base row and has no row; rows a dialog takes are left out. Undo and Redo read \"Undo <step>\" and \"Redo <step>\" from the active document's history. File › Open Recent lists the recent files (`file.openRecent {path}`, a gone file disabled) and Clear Menu; the Window menu ends with the open documents (`document.activate {index}`, the active one `checked`, `edited` while unsaved, past 32 under Window › More Documents); the Script menu ends with the macros and the Filter menu with the filter modules, from menus.dynamicRows. The window's view commands are not listed",
        always,
        menu_bar
    )]
}

fn menu_bar(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("menus.bar", v)?;
    let ctx = Context::read(&p, s)?;
    let dynamic = match p.opt_object("dynamic")? {
        Some(m) => Value::Object(m.clone()),
        None => json!({}),
    };
    let custom = Custom::of(s.settings());
    let mut menus: Vec<(&'static str, Vec<Value>)> = MENU_ORDER.iter().map(|t| (*t, Vec::new())).collect();
    for spec in super::registry::command_specs() {
        if spec.menu.is_empty() || spec.id == OPEN_RECENT || menu_tables::is_alternate(spec.id) || menu_tables::row_taken_by_dialog(spec.id) {
            continue;
        }
        let mut row = command_row(s, spec, &ctx, &custom);
        if let Some(label) = history_label(s, spec.id) {
            row.insert("label".into(), json!(label));
        }
        if let Some(alt) = menu_tables::alternate(spec.id).and_then(super::find_command) {
            let mut alt_row = Map::new();
            alt_row.insert("command".into(), json!(alt.id));
            alt_row.insert("label".into(), json!(alt.label));
            alt_row.insert("shortcut".into(), json!(custom.shortcut(alt.id, alt.shortcut)));
            availability_into(&mut alt_row, refused(s, alt, &ctx));
            row.insert("alternate".into(), Value::Object(alt_row));
        }
        place(&mut menus, spec.menu, Value::Object(row));
        if spec.id == OPEN {
            for row in recent_rows(s) {
                place(&mut menus, RECENT_MENU, row);
            }
        }
    }
    if let Some(spec) = super::find_command(DYNAMIC_ROWS) {
        let rows = (spec.run)(s, &dynamic)?;
        for row in script_rows(rows.get("script"), &["Script"], 0) {
            place(&mut menus, &["Script"], row);
        }
        let filters = rows.get("filter").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        for row in filters.iter().take(MAX_DYNAMIC_ROWS) {
            place(&mut menus, &["Filter"], dynamic_row(row, &["Filter"]));
        }
    }
    for row in document_rows(s) {
        place(&mut menus, WINDOW_MENU, row);
    }
    let menus: Vec<Value> =
        menus.into_iter().filter(|(_, rows)| !rows.is_empty()).map(|(title, rows)| json!({"title": title, "rows": rows})).collect();
    Ok(json!({ "menus": menus }))
}

/// Adds `row` to the menu its `path` starts with; a path outside [`MENU_ORDER`] is not shown.
fn place(menus: &mut [(&'static str, Vec<Value>)], path: &[&str], row: Value) {
    let Some(first) = path.first() else { return };
    if let Some((_, rows)) = menus.iter_mut().find(|(title, _)| title == first) {
        rows.push(row);
    }
}

/// The row of an engine command, with its shortcut and whether it can be chosen.
fn command_row(s: &Session, spec: &CommandSpec, ctx: &Context, custom: &Custom) -> Map<String, Value> {
    let mut row = Map::new();
    row.insert("command".into(), json!(spec.id));
    row.insert("label".into(), json!(spec.label));
    row.insert("path".into(), json!(spec.menu));
    row.insert("shortcut".into(), json!(custom.shortcut(spec.id, spec.shortcut)));
    availability_into(&mut row, refused(s, spec, ctx));
    row
}

fn availability_into(row: &mut Map<String, Value>, refused: Option<String>) {
    row.insert("enabled".into(), json!(refused.is_none()));
    if let Some(reason) = refused {
        row.insert("disabledReason".into(), json!(reason));
    }
}

/// "Undo <step>" and "Redo <step>": the label of the step Undo or Redo would take back in the active document.
fn history_label(s: &Session, id: &str) -> Option<String> {
    let history = &s.active()?.history;
    match id {
        "edit.undo" => history.undo.last().map(|step| format!("Undo {}", step.label)),
        "edit.redo" => history.redo.last().map(|step| format!("Redo {}", step.label)),
        _ => None,
    }
}

/// A row with no command of its own: a separator line in the menu at `path`.
fn separator(path: &[&str]) -> Value {
    json!({"separator": true, "path": path})
}

/// A row that runs `command` with `params`.
fn param_row(path: &[&str], command: &str, params: Value, label: &str) -> Map<String, Value> {
    let mut row = Map::new();
    row.insert("command".into(), json!(command));
    row.insert("params".into(), params);
    row.insert("label".into(), json!(label));
    row.insert("path".into(), json!(path));
    row.insert("shortcut".into(), Value::Null);
    row.insert("enabled".into(), json!(true));
    row
}

/// File › Open Recent: the recent files newest first, a gone file disabled, then Clear Menu; "No Recent Files" when
/// the list is empty.
fn recent_rows(s: &Session) -> Vec<Value> {
    let entries = super::recent::entries(s);
    if entries.is_empty() {
        let mut row = param_row(RECENT_MENU, OPEN_RECENT, json!({}), "No Recent Files");
        availability_into(&mut row, Some("no document has been opened or saved yet".into()));
        return vec![Value::Object(row)];
    }
    let mut rows: Vec<Value> = entries
        .into_iter()
        .map(|e| {
            let label = match &e.folder {
                Some(folder) => format!("{} — {folder}", e.name),
                None => e.name.clone(),
            };
            let mut row = param_row(RECENT_MENU, OPEN_RECENT, json!({"path": e.path}), &label);
            if e.exists {
                row.insert("tooltip".into(), json!(e.path));
            } else {
                availability_into(&mut row, Some(format!("{} no longer exists", e.path)));
            }
            Value::Object(row)
        })
        .collect();
    rows.push(separator(RECENT_MENU));
    rows.push(Value::Object(param_row(RECENT_MENU, OPEN_RECENT, json!({"clear": true}), "Clear Menu")));
    rows
}

/// The end of the Window menu: a separator, then one row per open document in the session's order, the active one
/// checked, an unsaved one `edited`; past [`MAX_LISTED`] under More Documents.
fn document_rows(s: &Session) -> Vec<Value> {
    let documents = s.documents();
    if documents.is_empty() {
        return Vec::new();
    }
    let active = s.active().map(|d| d.id);
    let listed = documents.get(..MAX_DOCUMENTS.min(documents.len())).unwrap_or_default();
    let names: Vec<(&str, Option<&Path>)> = listed.iter().map(|d| (d.title.as_str(), d.path.as_deref())).collect();
    let mut rows = vec![separator(WINDOW_MENU)];
    for (index, (d, label)) in listed.iter().zip(told_apart(&names)).enumerate() {
        let path = if index < MAX_LISTED { WINDOW_MENU } else { MORE_MENU };
        let mut row = param_row(path, ACTIVATE, json!({"index": index}), &label);
        row.insert("checked".into(), json!(active == Some(d.id)));
        row.insert("edited".into(), json!(d.modified()));
        rows.push(Value::Object(row));
    }
    rows
}

/// Each title, with its file's folder after it where two titles are the same.
fn told_apart(names: &[(&str, Option<&Path>)]) -> Vec<String> {
    let mut count: BTreeMap<&str, usize> = BTreeMap::new();
    for (name, _) in names {
        *count.entry(*name).or_default() += 1;
    }
    names
        .iter()
        .map(|(name, path)| {
            let repeated = count.get(name).is_some_and(|n| *n > 1);
            let folder = path.and_then(Path::parent).and_then(Path::file_name).map(|f| f.to_string_lossy().into_owned());
            match folder {
                Some(folder) if repeated => format!("{name} — {folder}"),
                _ => (*name).to_string(),
            }
        })
        .collect()
}

/// The Script menu's macros as rows: a folder's macros under a submenu named after it.
fn script_rows(nodes: Option<&Value>, path: &[&str], depth: usize) -> Vec<Value> {
    let Some(nodes) = nodes.and_then(Value::as_array) else { return Vec::new() };
    if depth > MAX_SCRIPT_DEPTH {
        return Vec::new();
    }
    let mut rows = Vec::new();
    for node in nodes.iter().take(MAX_DYNAMIC_ROWS) {
        match node.get("folder").and_then(Value::as_str) {
            Some(folder) => {
                let mut inner: Vec<&str> = path.to_vec();
                inner.push(folder);
                rows.extend(script_rows(node.get("children"), &inner, depth.saturating_add(1)));
            }
            None => rows.push(dynamic_row(node, path)),
        }
        if rows.len() >= MAX_DYNAMIC_ROWS {
            rows.truncate(MAX_DYNAMIC_ROWS);
            break;
        }
    }
    rows
}

/// A row of menus.dynamicRows in this query's shape: a greyed row's tooltip is its disabled reason.
fn dynamic_row(row: &Value, path: &[&str]) -> Value {
    let text = |key: &str| row.get(key).and_then(Value::as_str).unwrap_or_default();
    let mut out = param_row(path, text("command"), row.get("params").cloned().unwrap_or_else(|| json!({})), text("label"));
    let enabled = row.get("enabled").and_then(Value::as_bool).unwrap_or(true);
    let tooltip = row.get("tooltip").and_then(Value::as_str).map(str::to_string);
    match (enabled, tooltip) {
        (true, Some(tooltip)) => {
            out.insert("tooltip".into(), json!(tooltip));
        }
        (true, None) => {}
        (false, tooltip) => availability_into(&mut out, Some(tooltip.unwrap_or_else(|| "not available now".into()))),
    }
    if let Some(checked) = row.get("checked").and_then(Value::as_bool) {
        out.insert("checked".into(), json!(checked));
    }
    Value::Object(out)
}
