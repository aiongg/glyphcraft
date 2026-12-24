//! Menu rows that come from the installed modules and the Macros folder rather than from the command catalog, as a
//! query: the Script menu's tree of macros and its script modules, one Filter row per filter module, one View row per
//! reporter module and the Font View Strike rows. Each row carries the fixed command and parameters that choosing it
//! runs, so the catalog stays fixed.

use glyphcraft_plugins::Mode;
use glyphcraft_plugins::{Installed, Kind};
use serde_json::{Map, Value, json};

use super::*;
use crate::extensions::{MAX_MACRO_FOLDER_DEPTH, shown_reporters};
use crate::macros::natural_cmp;
use crate::params::Params;

/// The command a macro's or a script module's row runs.
const RUN_SCRIPT: &str = "script.run";
/// The command a filter module's row runs.
const RUN_FILTER: &str = "plugin.runFilter";
/// The command a format module's Export row runs.
const EXPORT_FORMAT: &str = "file.exportWithModule";
/// The command a reporter's row runs.
const SHOW_REPORTER: &str = "view.showReporter";
/// The command a strike row runs.
const SET_STRIKE: &str = "view.setFontViewStrike";
/// Most rows one menu section lists; the rest are left out.
pub const MAX_ROWS: usize = 512;
/// Most target sets `targets` may hold.
const MAX_TARGET_SETS: usize = 4_096;
/// What runs several commands as one undo step.
const BATCH: &str = "command.batch";

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "menus.dynamicRows",
        "Get Dynamic Menu Rows",
        [],
        None,
        "{reporters?: [id] (the reporter modules shown; left out: those view.showReporter switched on), strike?: {ppem, depth}|null (the bitmap strike Font View shows; none: outlines), magnification?: int (default 1), targets?: [{glyph?, glyphs?, layer?, points?, …}] (what a menu command acts on now, one object per layer: the edited glyph and layer with the selected objects, Font View's selected glyphs in their master, or the text selection's glyphs grouped by layer; `[]` when no glyph is chosen)} the menu rows that come from the Macros folder and the installed modules (script and format modules included), each with the command and `params` choosing it runs → {script: [node] (the Script menu: macros in the folder listing's order, folders as `{folder: label, children: [node]}`; a macro is `{label, command: \"script.run\", params: {macro: path}, enabled, tooltip?}`, grayed with the read error as its tooltip when the file cannot be read, else the description; after the macros, one `script.run {module: id}` row per script module, by name, grayed with the reason as tooltip while it cannot run, for example until its commands are allowed), filter: [row] (one `plugin.runFilter {id}` row per filter module, by name; a module that cannot run now is grayed with the reason as tooltip), export: [row] (File › Export: one `file.exportWithModule {module}` row per format module that exports, by name, grayed with the reason as tooltip while it cannot run or no font is open), view: [row] (one \"Show <name>\" row per reporter module, `view.showReporter {id, on}` with `checked` while shown), strikes: {menu: [\"View\", \"Font View Strike\"], rows: [row]} (Outlines, then one row per bitmap strike of the active font with `checked` on the shown one; no rows when the font has none)}; a row is `{label, command, params, enabled, tooltip?, checked?}`; at most 512 rows per section. With `targets`, the Script menu rows take the edited glyph and its layer as `glyphs` and `layers` lists, or the selected glyphs as `glyphs`, each once; the filter rows take the one target object, or run once per object as one `command.batch`; with no targets a macro or script runs without them and a filter row is grayed out with `<label>: select a glyph first`",
        always,
        dynamic_rows
    )]
}

fn dynamic_rows(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("menus.dynamicRows", v)?;
    let stored;
    let reporters: Vec<&str> = match p.opt_strings("reporters")? {
        Some(given) => given,
        None => {
            stored = shown_reporters(s.settings());
            stored.iter().map(String::as_str).collect()
        }
    };
    let magnification = p.opt_int("magnification", 1, 64)?.unwrap_or(1);
    let strike = match p.opt_object("strike")? {
        None => None,
        Some(m) => {
            let field = |k: &str| m.get(k).and_then(Value::as_u64).ok_or_else(|| p.bad(format!("`strike.{k}` must be a whole number")));
            Some((field("ppem")?, field("depth")?))
        }
    };
    let targets = match p.get("targets") {
        None => None,
        Some(Value::Array(list)) if list.len() > MAX_TARGET_SETS => {
            return Err(p.bad(format!("`targets` holds {} objects; at most {MAX_TARGET_SETS} are allowed", list.len())));
        }
        Some(Value::Array(list)) => Some(
            list.iter()
                .map(|set| set.as_object().cloned().ok_or_else(|| p.bad("`targets` holds target objects")))
                .collect::<Result<Vec<Map<String, Value>>>>()?,
        ),
        Some(_) => return Err(p.bad("`targets` is a list of target objects")),
    };
    let mut script = script_nodes(s);
    let mut filter = filter_rows(s);
    if let Some(sets) = &targets {
        let given = macro_targets(sets);
        for node in &mut script {
            add_macro_targets(node, &given, 0);
        }
        for row in &mut filter {
            fill_filter(row, sets);
        }
    }
    Ok(json!({
        "script": script,
        "filter": filter,
        "export": export_rows(s),
        "view": reporter_rows(s, &reporters),
        "strikes": {"menu": ["View", "Font View Strike"], "rows": strike_rows(s, strike, magnification)},
    }))
}

/// The arguments a macro or script gets from the targets: the edited glyph as a one-item list, or the selected glyphs, each
/// once, and the layer when it is the same for all.
fn macro_targets(sets: &[Map<String, Value>]) -> Map<String, Value> {
    let mut out = Map::new();
    if let Some(one) = sets.first()
        && let Some(glyph) = one.get("glyph")
    {
        out.insert("glyphs".into(), json!([glyph]));
        if let Some(layer) = one.get("layer") {
            out.insert("layers".into(), json!([layer]));
        }
        return out;
    }
    let named = sets.iter().filter_map(|set| set.get("glyphs").and_then(Value::as_array)).flatten();
    let mut seen = std::collections::HashSet::new();
    let glyphs: Vec<&str> = named.filter_map(Value::as_str).filter(|name| seen.insert(*name)).collect();
    if !glyphs.is_empty() {
        out.insert("glyphs".into(), json!(glyphs));
        // Glyphs of several layers have no layer in common.
        let mut layers: Vec<&Value> = sets.iter().filter_map(|set| set.get("layer")).collect();
        layers.dedup();
        if let [layer] = layers.as_slice() {
            out.insert("layers".into(), json!([layer]));
        }
    }
    out
}

/// `given` into the parameters of every Script menu row under `node`. `depth` counts the folders passed.
fn add_macro_targets(node: &mut Value, given: &Map<String, Value>, depth: usize) {
    if depth > MAX_MACRO_FOLDER_DEPTH {
        return;
    }
    if let Some(Value::Array(children)) = node.get_mut("children") {
        for child in children {
            add_macro_targets(child, given, depth.saturating_add(1));
        }
        return;
    }
    if let Some(Value::Object(params)) = node.get_mut("params") {
        for (k, v) in given {
            params.entry(k.clone()).or_insert_with(|| v.clone());
        }
    }
}

/// A filter row's command with the targets: the one target object merged into its parameters, or one run per object as
/// a `command.batch`; greyed out with no targets.
fn fill_filter(row: &mut Value, sets: &[Map<String, Value>]) {
    let label = crate::find_command(RUN_FILTER).map_or(RUN_FILTER, |spec| spec.label);
    let Some(m) = row.as_object_mut() else { return };
    let base = m.get("params").and_then(Value::as_object).cloned().unwrap_or_default();
    let with = |set: &Map<String, Value>| {
        let mut params = base.clone();
        params.extend(set.clone());
        params
    };
    match sets {
        [] => {
            m.insert("enabled".into(), json!(false));
            m.insert("tooltip".into(), json!(format!("{label}: select a glyph first")));
        }
        [one] => {
            m.insert("params".into(), Value::Object(with(one)));
        }
        several => {
            let steps: Vec<Value> = several.iter().map(|set| json!({"command": RUN_FILTER, "params": with(set)})).collect();
            m.insert("command".into(), json!(BATCH));
            m.insert("params".into(), json!({"label": label, "steps": steps}));
        }
    }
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

/// One row per script module, run with its default parameters; one that cannot run now is greyed out with the reason
/// as tooltip.
fn module_script_rows(s: &Session) -> Vec<Value> {
    modules_of(s, Kind::Script)
        .into_iter()
        .map(|m| {
            let id = m.plugin.id();
            let why = super::script_module::ready(s, id).err();
            let enabled = why.is_none();
            Value::Object(row(&m.plugin.manifest().name, RUN_SCRIPT, json!({"module": id}), enabled, why.or_else(|| description(m))))
        })
        .collect()
}

/// The Script menu's nodes: one row per macro, subfolders as submenus in the order the listing meets them, then one
/// row per script module.
fn script_nodes(s: &Session) -> Vec<Value> {
    let mut root: Vec<Value> = Vec::new();
    let modules = module_script_rows(s);
    for e in s.extensions().macros.iter().take(MAX_ROWS.saturating_sub(modules.len())) {
        let mut folders: Vec<&str> = e.path.split('/').collect();
        folders.pop();
        folders.truncate(MAX_MACRO_FOLDER_DEPTH);
        let tooltip = match &e.error {
            Some(error) => Some(format!("This macro cannot be read: {error}")),
            None => Some(e.description.clone()).filter(|d| !d.trim().is_empty()),
        };
        let leaf = row(&e.title, RUN_SCRIPT, json!({"macro": e.path}), e.error.is_none(), tooltip);
        insert(&mut root, &folders, Value::Object(leaf));
    }
    root.extend(modules);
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

/// One File › Export row per format module that exports; one that cannot run now, or has no font to write, is greyed
/// out with the reason as tooltip.
fn export_rows(s: &Session) -> Vec<Value> {
    let ext = s.extensions();
    modules_of(s, Kind::Format)
        .into_iter()
        .filter(|m| m.plugin.manifest().supports(Mode::Export))
        .map(|m| {
            let id = m.plugin.id();
            let why = ext.runnable(id, Kind::Format).err().or_else(|| s.active().is_none().then(|| "no font is open".to_string()));
            let enabled = why.is_none();
            Value::Object(row(&m.plugin.manifest().name, EXPORT_FORMAT, json!({"module": id}), enabled, why.or_else(|| description(m))))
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
