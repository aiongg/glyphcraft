//! Menu rows that come from the installed modules and the Macros folder rather than from the command catalog, as a
//! query: the Script menu's tree of macros, one Filter row per filter module, one View row per reporter module and the
//! Font View Strike rows. Each row carries the fixed command and parameters that choosing it runs, so the catalog stays
//! fixed. Script module kinds are not covered.

use glyphcraft_plugins::{Installed, Kind};
use serde_json::{Map, Value, json};

use super::*;
use crate::extensions::MAX_MACRO_FOLDER_DEPTH;
use crate::macros::natural_cmp;
use crate::params::Params;

/// The command a macro's row runs.
const RUN_MACRO: &str = "script.run";
/// The command a filter module's row runs.
const RUN_FILTER: &str = "plugin.runFilter";
/// The command a reporter's row runs.
const SHOW_REPORTER: &str = "view.showReporter";
/// The command a strike row runs.
const SET_STRIKE: &str = "view.setFontViewStrike";
/// Most rows one menu section lists; the rest are left out.
pub const MAX_ROWS: usize = 512;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "menus.dynamicRows",
        "Get Dynamic Menu Rows",
        [],
        None,
        "{reporters?: [id] (the reporter modules shown), strike?: {ppem, depth}|null (the bitmap strike Font View shows; none: outlines), magnification?: int (default 1)} the menu rows that come from the Macros folder and the installed modules, each with the command and `params` choosing it runs → {script: [node] (the Script menu: macros in the folder listing's order, folders as `{folder: label, children: [node]}`; a macro is `{label, command: \"script.run\", params: {macro: path}, enabled, tooltip?}`, greyed with the read error as its tooltip when the file cannot be read, else the description), filter: [row] (one `plugin.runFilter {id}` row per filter module, by name; a module that cannot run now is greyed with the reason as tooltip), view: [row] (one \"Show <name>\" row per reporter module, `view.showReporter {id, on}` with `checked` while shown), strikes: {menu: [\"View\", \"Font View Strike\"], rows: [row]} (Outlines, then one row per bitmap strike of the active font with `checked` on the shown one; no rows when the font has none)}; a row is `{label, command, params, enabled, tooltip?, checked?}`; at most 512 rows per section",
        always,
        dynamic_rows
    )]
}

fn dynamic_rows(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("menus.dynamicRows", v)?;
    let reporters: Vec<&str> = p.opt_strings("reporters")?.unwrap_or_default();
    let magnification = p.opt_int("magnification", 1, 64)?.unwrap_or(1);
    let strike = match p.opt_object("strike")? {
        None => None,
        Some(m) => {
            let field = |k: &str| m.get(k).and_then(Value::as_u64).ok_or_else(|| p.bad(format!("`strike.{k}` must be a whole number")));
            Some((field("ppem")?, field("depth")?))
        }
    };
    Ok(json!({
        "script": script_nodes(s),
        "filter": filter_rows(s),
        "view": reporter_rows(s, &reporters),
        "strikes": {"menu": ["View", "Font View Strike"], "rows": strike_rows(s, strike, magnification)},
    }))
}

/// A row of a menu: the label, what choosing it runs, whether it can be chosen and its tooltip.
fn row(label: &str, command: &str, params: Value, enabled: bool, tooltip: Option<String>) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("label".into(), json!(label));
    m.insert("command".into(), json!(command));
    m.insert("params".into(), params);
    m.insert("enabled".into(), json!(enabled));
    if let Some(t) = tooltip {
        m.insert("tooltip".into(), json!(t));
    }
    m
}

/// The Script menu's nodes: one row per macro, subfolders as submenus in the order the listing meets them.
fn script_nodes(s: &Session) -> Vec<Value> {
    let mut root: Vec<Value> = Vec::new();
    for e in s.extensions().macros.iter().take(MAX_ROWS) {
        let mut folders: Vec<&str> = e.path.split('/').collect();
        folders.pop();
        folders.truncate(MAX_MACRO_FOLDER_DEPTH);
        let tooltip = match &e.error {
            Some(error) => Some(format!("This macro cannot be read: {error}")),
            None => Some(e.description.clone()).filter(|d| !d.trim().is_empty()),
        };
        let leaf = row(&e.title, RUN_MACRO, json!({"macro": e.path}), e.error.is_none(), tooltip);
        insert(&mut root, &folders, Value::Object(leaf));
    }
    root
}

/// `leaf` into the submenu `folders` of `nodes`, making the submenus that are missing.
fn insert(nodes: &mut Vec<Value>, folders: &[&str], leaf: Value) {
    let Some((first, rest)) = folders.split_first() else {
        nodes.push(leaf);
        return;
    };
    let at = nodes.iter().position(|n| n.get("folder").and_then(Value::as_str) == Some(*first));
    let at = at.unwrap_or_else(|| {
        nodes.push(json!({"folder": first, "children": []}));
        nodes.len().saturating_sub(1)
    });
    if let Some(Value::Array(children)) = nodes.get_mut(at).and_then(|n| n.get_mut("children")) {
        insert(children, rest, leaf);
    }
}

/// The installed modules of `kind`, in the order of their names.
fn modules_of(s: &Session, kind: Kind) -> Vec<&Installed> {
    let mut list: Vec<&Installed> = s.extensions().registry.list().iter().filter(|m| m.plugin.kind() == kind).collect();
    list.sort_by(|a, b| {
        let (a, b) = (a.plugin.manifest(), b.plugin.manifest());
        natural_cmp(&a.name, &b.name).then_with(|| a.id.cmp(&b.id))
    });
    list.truncate(MAX_ROWS);
    list
}

/// The module's description, if it has one.
fn description(m: &Installed) -> Option<String> {
    Some(m.plugin.manifest().description.clone()).filter(|d| !d.trim().is_empty())
}

/// One row per filter module, run with its default parameters on the targets; a module that cannot run now (turned off,
/// safe mode) is greyed out with the reason as tooltip.
fn filter_rows(s: &Session) -> Vec<Value> {
    let ext = s.extensions();
    modules_of(s, Kind::Filter)
        .into_iter()
        .map(|m| {
            let id = m.plugin.id();
            let why = ext.runnable(id, Kind::Filter).err();
            let enabled = why.is_none();
            Value::Object(row(&m.plugin.manifest().name, RUN_FILTER, json!({"id": id}), enabled, why.or_else(|| description(m))))
        })
        .collect()
}

/// One Show row per reporter module, checked while it is shown. A module that cannot run now keeps its row, so its
/// switch can still be turned off; the tooltip says why nothing is drawn.
fn reporter_rows(s: &Session, shown: &[&str]) -> Vec<Value> {
    let ext = s.extensions();
    modules_of(s, Kind::Reporter)
        .into_iter()
        .map(|m| {
            let id = m.plugin.id();
            let on = shown.contains(&id);
            let tooltip = ext.runnable(id, Kind::Reporter).err().or_else(|| description(m));
            let mut r = row(&format!("Show {}", m.plugin.manifest().name), SHOW_REPORTER, json!({"id": id, "on": !on}), true, tooltip);
            r.insert("checked".into(), json!(on));
            Value::Object(r)
        })
        .collect()
}

/// Outlines, then each bitmap strike of the active font, the shown one checked; none when the font has no strikes.
fn strike_rows(s: &Session, shown: Option<(u64, u64)>, magnification: i64) -> Vec<Value> {
    let Ok(font) = s.font() else { return Vec::new() };
    if font.bitmap_strikes.is_empty() {
        return Vec::new();
    }
    let mut outlines = row("Outlines", SET_STRIKE, json!({"strike": null}), true, None);
    outlines.insert("checked".into(), json!(shown.is_none()));
    let mut out = vec![Value::Object(outlines)];
    for strike in font.bitmap_strikes.iter().take(MAX_ROWS) {
        let params = json!({"strike": {"ppem": strike.ppem, "depth": strike.depth}, "magnification": magnification});
        let mut r = row(&strike.label(), SET_STRIKE, params, true, None);
        r.insert("checked".into(), json!(shown == Some((u64::from(strike.ppem), u64::from(strike.depth)))));
        out.push(Value::Object(r));
    }
    out
}
