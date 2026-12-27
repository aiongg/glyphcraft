//! Module commands: install from a file or bytes or an index entry, remove, list, run a filter,
//! module info, `app.info` and `app.loadExtensions`. Rows: `plugin.installFromFile`,
//! `pluginManager.install`, `pluginManager.remove`, `pluginManager.list`, `plugin.uninstall`,
//! `plugin.runFilter`, `plugin.info`, `app.launchWithoutPlugins`, `plugin.lockedPathsAndGlyphs`,
//! `app.info`. The registry, the folders and the switches are in `crate::extensions`; the host is
//! `glyphcraft_plugins`.
//!
//! Installing validates the file first (a module is loaded: manifest, ABI version, no imports,
//! limits; a macro is parsed), then writes it into the Modules or Macros folder, then lists it:
//! a refused file writes nothing. A session without folders (headless, the web build) keeps
//! installed modules for the session only. Removing moves the file into the Removed folder
//! beside the two folders, so it can be taken back by hand.
//!
//! `plugin.runFilter` runs a filter module on every target layer before it changes anything:
//! each output is checked against the model's limits, then one edit applies them all as one
//! undo step. A failing module or a broken output changes nothing. A locked glyph refuses the run
//! when it is the one `glyph`, and is skipped in a list. Locked and hidden paths go to the module
//! like the others and may change (`plugin.lockedPathsAndGlyphs`).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine as _;
use glyphcraft_model::{Font, Layer};
use glyphcraft_plugins::Mode;
use glyphcraft_plugins::error::{LIMITS_TABLE, MAX_INSTALLED, MAX_MODULE_BYTES};
use glyphcraft_plugins::export_filter;
use glyphcraft_plugins::layer_json::{FilterOutput, LayerInput, NodeRef};
use glyphcraft_plugins::{Kind, Limits, ParamSpec, Plugin, sha256};
use serde_json::{Map, Value, json};

use super::common::locked_entry;
use super::*;
use crate::EngineError;
use crate::extension_index::{Entry, EntryKind, Location, MAX_LANGUAGE_TAG, redact};
use crate::extension_sync;
use crate::extensions::{self, MODULE_EXTENSION, MacroInstall};
use crate::macros::{self, MACRO_EXTENSION, MAX_MACRO_BYTES, Macro};
use crate::params::{Params, TargetKind, Targets};
use crate::settings::Reserved;

/// Most layer ids one `layers` list may hold.
const MAX_LAYER_IDS: usize = 1024;
/// Longest `pluginManager.list` query, in characters.
const MAX_QUERY_CHARS: usize = 1_000;
/// Longest file name given to an install, in bytes.
const MAX_FILE_NAME: usize = 255;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "plugin.installFromFile",
            "Install Plug-in from File",
            [],
            None,
            "{path?: path to a .wasm module or a .fcmacro macro, dataBase64?: the file's bytes in place of path, name?: its file name in the Modules or Macros folder, replace?: bool} validate a module (manifest, ABI version, no imports, limits) or a macro, copy it into the Modules or Macros folder and turn it on at once, with no relaunch. A module whose id is installed already is replaced only with replace: true, and keeps its file name unless `name` gives another. With only `name`, turn on a module file that is already in the Modules folder (one copied there by hand). Without a Modules or Macros folder (the web build), the module or macro is installed for this session only → {kind: \"filter\" | \"reporter\" | \"check\" | \"script\" | \"format\" | \"macro\", id?, name?, version?, file?, path?, enabled: true, replaced: bool, warning?}",
            always,
            install_from_file
        )
        .files(const { &[FileParam::read("path")] })
        .writes_files(),
        cmd!(
            "pluginManager.install",
            "Install",
            [],
            None,
            "{id: string, version?: string, index?: path to a local extension index (default: the session's indexes), dataBase64?: the entry's file, downloaded by the host (pluginManager.downloads)} install the module or macro an index entry names: its file is read from the path the entry gives (beside a local index) or taken from dataBase64, checked against the entry's size and SHA-256, and installed as plugin.installFromFile does, replacing an installed copy; a module that was off stays off, and a file of another module is never overwritten. A file that does not match its entry, or a module with another id or kind, writes nothing → as plugin.installFromFile, with enabled: false for a module that was off",
            always,
            install_from_index
        )
        .files(const { &[FileParam::read("index")] })
        .writes_files(),
        cmd!(
            "pluginManager.remove",
            "Remove",
            [],
            None,
            "{id: module id | macro path or title | file listed under `failed` by pluginManager.list} uninstall a module, forget a macro, or drop a file of the two folders that could not be loaded: its menu entries go, and its file moves out of its folder into the Removed folder beside it. Documents that name a removed filter module in an export parameter report it at export → {id, kind, movedTo?: path, warning?}",
            always,
            remove
        )
        .writes_files(),
        cmd!(
            "view.showReporter",
            "Show (reporter name)",
            [],
            None,
            "{id: reporter module id, on?: bool (omitted: toggle)} show or hide an installed reporter module's drawing: the View menu's Show rows run it. The switch is kept in the user's settings (view.shownReporters); menus.dynamicRows and preview.render read it when `reporters` is left out. Only an installed reporter can be switched on; any id can be switched off → {id, on, reporters: [id] (every reporter switched on, in the order they were)}",
            always,
            show_reporter
        ),
        cmd!(
            query "pluginManager.list",
            "List Extensions",
            [],
            None,
            "{state?: \"all\" | \"installed\" | \"notInstalled\" (all), type?: \"filter\" | \"reporter\" | \"check\" | \"script\" | \"format\" | \"macro\", query?: text found in the id, title, vendor or description, any case, language?: language tag of the index titles and descriptions (\"en\"; a missing one falls back to the base language, then English)} the extensions the session's indexes offer, the installed modules and the macros of the Macros folder (an id in several indexes: the first index wins). `homepage` and `funding` are the index entry's links, `screenshot` its picture's path or address (without user name and password); `network`: its file has to be downloaded (pluginManager.downloads); `edited`: a macro written or changed by the user, whose update is only offered. `failed` lists the files of the two folders that could not be loaded, whatever the filters → {entries: [{id, kind, title, vendor, version, description, installed: bool, installedVersion?, update?: bool, edited?: bool, enabled?, new?, file?, size?, sha256?, homepage?, funding?, screenshot?, network?: bool, lastError?, source: \"index\" | \"installed\" | \"folder\", index?}], count, failed: [{file, kind: \"module\" | \"macro\", error}], safeMode}",
            always,
            list
        ),
        cmd!(
            "plugin.runFilter",
            "(filter module name)",
            [],
            None,
            "{id: module id, params?: object (the module's parameters; missing ones take their defaults), glyph?: name | glyphs?: [names], layer?: id | layers?: [ids] (default: every master layer), points?: [[shape, node]] (with glyph and one layer: the Edit View selection, handed to the module), selectionOnly?: bool (with points: only the paths holding a selected node take the module's result; the module must return the layer's shapes in their order)} run an installed, turned-on filter module on each target layer; every result is checked against the model's limits before one edit applies them all as one undo step named after the module. A locked `glyph` refuses, a locked one in `glyphs` is skipped; locked and hidden paths go to the module and may change. A module that fails changes nothing → {id, glyphs: [changed], layers: count, skipped: [{glyph, layer?, reason}], log: [lines]}",
            has_doc,
            run_filter
        )
        .targets(&[TargetKind::Glyphs, TargetKind::Layer, TargetKind::Points]),
        cmd!(
            query "plugin.info",
            "Extension Info",
            [],
            None,
            "{id: module id} an installed module's manifest, parameters and defaults, size, SHA-256, switch and last error → {id, name, version, kind, author, description, capabilities, scope: \"layer\"|\"source\"|\"binary\"|\"family\"|null (null unless a check module), checks: [{name, description}], tables: [tag], commands: [command id] (what a script module may run), extensions: [string], modes: [\"open\"|\"export\"] (both empty unless a format module), params: [{name, type, min?, max?, default, options?}], defaults, paramsDoc, size, sha256, enabled, new, file?, runs: bool, lastError?}",
            always,
            info
        ),
        cmd!(
            query "app.info",
            "App Info",
            ["Help"],
            None,
            "{} the app's version, start time and uptime, safe mode, the control channel's and the MCP server's state, the installed modules, the modules that failed to load, the extension folders, the command log's size and the module limits → {version, started?, uptimeSeconds?, safeMode, surfaces: {control?, mcp?}, modules: [{id, name, kind, version, author, enabled, new, file?, size, sha256}], failedModules: [{file, error}], modulesFolder?, macrosFolder?, macros: count, log: {entries}, limits: {name: value}}",
            always,
            app_info
        ),
        cmd!(
            "app.loadExtensions",
            "Load Extensions",
            ["Help"],
            None,
            "{} leave safe mode: the modules that are turned on run again, for this session → {safeMode: false, enabled: count}",
            in_safe_mode,
            load_extensions
        ),
    ]
}

fn in_safe_mode(s: &Session) -> std::result::Result<(), String> {
    if s.extensions().safe_mode { Ok(()) } else { Err("extensions are on already".into()) }
}

// ── Installing ──────────────────────────────────────────────────────────────────────────────────

/// Where an install's bytes came from.
struct Source<'a> {
    bytes: Vec<u8>,
    /// The file name the bytes had (a path's last part, an index entry's file).
    file_name: Option<&'a str>,
}

fn install_from_file(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("plugin.installFromFile", v)?;
    let replace = p.bool_or("replace", false)?;
    let name = p.opt_str("name")?;
    let source = match (p.opt_str("path")?, p.opt_str("dataBase64")?) {
        (Some(_), Some(_)) => return Err(p.bad("give `path` or `dataBase64`, not both")),
        (Some(path), None) => {
            let bytes = read_capped(&p, Path::new(path))?;
            Source { bytes, file_name: Path::new(path).file_name().and_then(|n| n.to_str()) }
        }
        (None, Some(data)) => Source { bytes: decode_base64(&p, data)?, file_name: None },
        (None, None) => {
            let name = name.ok_or_else(|| p.bad("give `path`, `dataBase64`, or the `name` of a module file in the Modules folder"))?;
            return turn_on_folder_file(s, &p, name, replace);
        }
    };
    install(s, &p, source, name, replace)
}

/// Installs a module or a macro from `source`, telling them apart by the WebAssembly header and
/// the file names.
fn install(s: &mut Session, p: &Params, source: Source, name: Option<&str>, replace: bool) -> Result<Value> {
    let named = name.or(source.file_name);
    if source.bytes.starts_with(b"\0asm") || named.is_some_and(extensions::is_module_file) {
        install_module(s, p, &source.bytes, name, source.file_name, replace, false)
    } else if named.is_some_and(macros::is_macro_file) || source.bytes.first() == Some(&b'{') {
        install_macro(s, p, &source.bytes, named, replace, None)
    } else {
        Err(p.bad("not a module (a .wasm file) or a macro (a .fcmacro file)"))
    }
}

/// Reads a file to install, refusing one over the module size limit without reading the rest.
fn read_capped(p: &Params, path: &Path) -> Result<Vec<u8>> {
    extensions::read_module_file(path).map_err(|e| p.bad(format!("{}: {e}", path.display())))
}

fn decode_base64(p: &Params, data: &str) -> Result<Vec<u8>> {
    // Four characters hold three bytes; anything longer would decode past the module limit.
    if data.len() > MAX_MODULE_BYTES / 3 * 4 + 4 {
        return Err(p.bad(format!("`dataBase64` holds more than the module limit of {} MiB", MAX_MODULE_BYTES >> 20)));
    }
    base64::engine::general_purpose::STANDARD.decode(data.trim()).map_err(|e| p.bad(format!("`dataBase64` is not base64: {e}")))
}

/// Checks a file name for a folder and gives it the extension `ext` when it has another.
fn folder_file_name(p: &Params, name: &str, ext: &str) -> Result<String> {
    let bad = name.trim().is_empty()
        || name.len() > MAX_FILE_NAME
        || name.starts_with('.')
        || name.chars().any(|c| c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'));
    if bad {
        return Err(p.bad(format!("{name:?} cannot be a file name: give a name without folders or the characters / \\ : * ? \" < > |")));
    }
    let has_ext = Path::new(name).extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case(ext));
    Ok(if has_ext { name.to_string() } else { format!("{name}.{ext}") })
}

/// Installs a module's `bytes` under the file `name`, else the name it has, else `source_name`, and turns it on; with
/// `keep_off` a module that was off stays off.
fn install_module(
    s: &mut Session,
    p: &Params,
    bytes: &[u8],
    name: Option<&str>,
    source_name: Option<&str>,
    replace: bool,
    keep_off: bool,
) -> Result<Value> {
    let plugin = Plugin::load(bytes, Limits::default()).map_err(|e| p.bad(e.to_string()))?;
    let id = plugin.id().to_string();
    let hash = sha256::hex(bytes);
    let ext = s.extensions();
    let existing = ext.registry.get(&id).map(|m| (m.file.clone(), m.sha256.clone(), m.plugin.manifest().version.clone()));
    let on = !keep_off || ext.registry.get(&id).is_none_or(|m| m.enabled);
    // The same module again: its file stays.
    if let Some((Some(file), sha, _)) = &existing
        && *sha == hash
        && name.is_none_or(|n| folder_file_name(p, n, MODULE_EXTENSION).is_ok_and(|n| n == *file))
    {
        let file = file.clone();
        crate::work::seal()?;
        s.extensions_mut().set_module_enabled(&id, on).map_err(|e| p.bad(e))?;
        let warning = save_switches(s);
        return Ok(installed_json(plugin.manifest(), Some(&file), None, on, false, warning));
    }
    if let Some((_, _, version)) = &existing
        && !replace
    {
        return Err(p.bad(format!("module {id:?} (version {version:?}) is installed already: pass replace: true to replace it")));
    }
    if existing.is_none() && ext.registry.len() >= MAX_INSTALLED {
        return Err(p.bad(format!("too many modules are installed (limit {MAX_INSTALLED}); remove one first")));
    }
    let Some(dir) = ext.modules_dir.clone() else {
        // No Modules folder: installed for this session.
        let replaced = existing.is_some();
        let manifest = plugin.manifest().clone();
        crate::work::seal()?;
        let ext = s.extensions_mut();
        ext.registry.install(plugin, None).map_err(|e| p.bad(e.to_string()))?;
        ext.registry.set_file(&id, None, hash).map_err(|e| p.bad(e.to_string()))?;
        ext.registry.set_enabled(&id, on).map_err(|e| p.bad(e.to_string()))?;
        ext.module_errors.remove(&id);
        return Ok(installed_json(&manifest, None, None, on, replaced, None));
    };
    let old_file = existing.as_ref().and_then(|(file, _, _)| file.clone());
    let file = match (name, &old_file, source_name) {
        (Some(n), _, _) => folder_file_name(p, n, MODULE_EXTENSION)?,
        (None, Some(old), _) => old.clone(),
        (None, None, Some(n)) => folder_file_name(p, n, MODULE_EXTENSION)?,
        (None, None, None) => folder_file_name(p, &id, MODULE_EXTENSION)?,
    };
    // A file of that name holding another module, or one that failed to load, is replaced only
    // with replace: true.
    let taken = match ext.registry.by_file(&file) {
        Some(m) => m.plugin.id() != id,
        None => old_file.as_deref() != Some(file.as_str()) && dir.join(&file).exists(),
    };
    if taken && !replace {
        return Err(p.bad(format!("{} exists: pass replace: true to overwrite it", dir.join(&file).display())));
    }
    let other = ext.registry.by_file(&file).filter(|m| m.plugin.id() != id).map(|m| m.plugin.id().to_string());
    let manifest = plugin.manifest().clone();
    // The registry changes are made on a copy and the file is written before any of them takes
    // effect, so a refusal at any step leaves the installed modules as they were.
    let mut registry = ext.registry.clone();
    if let Some(other) = &other {
        registry.remove(other);
    }
    registry.install(plugin, Some(file.clone())).map_err(|e| p.bad(e.to_string()))?;
    registry.set_file(&id, Some(file.clone()), hash).map_err(|e| p.bad(e.to_string()))?;
    registry.set_enabled(&id, on).map_err(|e| p.bad(e.to_string()))?;
    crate::work::seal()?;
    extensions::make_own_folder(&dir).map_err(EngineError::Io)?;
    let target = dir.join(&file);
    crate::file_access::unguarded(|| extensions::write_file(&target, bytes)).map_err(EngineError::Io)?;
    let ext = s.extensions_mut();
    // The module the overwritten file held is gone with it.
    if let Some(other) = &other {
        ext.forget_module(other);
    }
    ext.registry = registry;
    // So is one that failed to load from it: removing it by the file's name would move the new module's file out.
    ext.forget_failed_module(&file);
    ext.module_switches.insert(file.clone(), on);
    // The error was the replaced copy's.
    ext.module_errors.remove(&id);
    let mut warning = None;
    if let Some(old) = old_file.filter(|old| *old != file) {
        ext.module_switches.remove(&old);
        if let Err(e) = extensions::move_out_of_folder(&dir, &old) {
            warning = Some(format!("the replaced module's file stays in the Modules folder: {e}"));
        }
    }
    if let Some(other) = &other {
        super::script_module::forget(s, other);
    }
    let warning = save_switches(s).or(warning);
    Ok(installed_json(&manifest, Some(&file), Some(&target), on, existing.is_some(), warning))
}

/// Turns on the module file `name` of the Modules folder, installing it from there when the
/// folder has not been read since it arrived. A file holding a module that is installed from elsewhere takes its
/// place only with `replace`.
fn turn_on_folder_file(s: &mut Session, p: &Params, name: &str, replace: bool) -> Result<Value> {
    let dir = s.extensions().modules_dir.clone().ok_or_else(|| p.bad("this session has no Modules folder"))?;
    if macros::is_macro_file(name) {
        return Err(p.bad("macros in the Macros folder need no turning on: they are listed in the Script menu"));
    }
    let file = folder_file_name(p, name, MODULE_EXTENSION)?;
    if let Some(m) = s.extensions().registry.by_file(&file) {
        let (id, manifest) = (m.plugin.id().to_string(), m.plugin.manifest().clone());
        crate::work::seal()?;
        s.extensions_mut().set_module_enabled(&id, true).map_err(|e| p.bad(e))?;
        let warning = save_switches(s);
        return Ok(installed_json(&manifest, Some(&file), Some(&dir.join(&file)), true, false, warning));
    }
    let bytes = read_capped(p, &dir.join(&file))?;
    if !replace {
        let plugin = Plugin::load(&bytes, Limits::default()).map_err(|e| p.bad(e.to_string()))?;
        if let Some(m) = s.extensions().registry.get(plugin.id()) {
            let (id, version) = (plugin.id(), &m.plugin.manifest().version);
            return Err(p.bad(format!("module {id:?} (version {version:?}) is installed already: pass replace: true to replace it with {file}")));
        }
    }
    install_module(s, p, &bytes, Some(&file), None, true, false)
}

/// Installs a macro's `bytes` under the file `name`. `index_version`: the version of the index entry it comes from,
/// recorded so that its updates install without asking while the user leaves the file as it is.
fn install_macro(s: &mut Session, p: &Params, bytes: &[u8], name: Option<&str>, replace: bool, index_version: Option<&str>) -> Result<Value> {
    // The person runs what stands in the Macros folder as their own, wherever its steps reach.
    if crate::file_access::current().is_some() {
        return Err(p.bad("writes into the Macros folder, whose macros reach every folder: automation file access is confined"));
    }
    if bytes.len() > MAX_MACRO_BYTES {
        return Err(p.bad(format!("a macro file holds at most {} MiB", MAX_MACRO_BYTES >> 20)));
    }
    let m = Macro::parse(bytes).map_err(|e| p.bad(e.to_string()))?;
    let name = name.ok_or_else(|| p.bad("give the macro's file `name`"))?;
    let file = folder_file_name(p, name, MACRO_EXTENSION)?;
    let Some(dir) = s.extensions().macros_dir.clone() else {
        // No Macros folder (the web build): installed for this session.
        let replaced = s.extensions().macros.iter().any(|e| e.path == file);
        if replaced && !replace {
            return Err(p.bad(format!("a macro named {file:?} is installed already: pass replace: true to replace it")));
        }
        let title = m.title.clone();
        crate::work::seal()?;
        s.extensions_mut().put_macro(file.clone(), m);
        record_macro(s, &file, bytes, index_version);
        return Ok(json!({"kind": "macro", "id": file, "name": title, "file": file, "path": null, "enabled": true, "replaced": replaced}));
    };
    let target = dir.join(&file);
    let replaced = target.exists();
    if replaced && !replace {
        return Err(p.bad(format!("{} exists: pass replace: true to overwrite it", target.display())));
    }
    crate::work::seal()?;
    extensions::make_own_folder(&dir).map_err(EngineError::Io)?;
    crate::file_access::unguarded(|| extensions::write_file(&target, bytes)).map_err(EngineError::Io)?;
    let title = m.title.clone();
    s.extensions_mut().put_macro(file.clone(), m);
    let mut out = json!({"kind": "macro", "id": file, "name": title, "file": file, "path": target.display().to_string(), "enabled": true, "replaced": replaced});
    if let (Some(w), Some(o)) = (record_macro(s, &file, bytes, index_version), out.as_object_mut()) {
        o.insert("warning".into(), json!(w));
    }
    Ok(out)
}

/// Keeps the checksum of the macro `file` just written, and what index version it is; one from elsewhere is the
/// user's own. Returns the problem of saving the record, if any, as a warning.
fn record_macro(s: &mut Session, file: &str, bytes: &[u8], index_version: Option<&str>) -> Option<String> {
    let sum = sha256::hex(bytes);
    let ext = s.extensions_mut();
    ext.macro_sums.insert(file.to_string(), sum.clone());
    let changed = match index_version {
        Some(version) => {
            let install = MacroInstall { version: version.to_string(), sha256: sum };
            ext.macro_installs.insert(file.to_string(), install.clone()).as_ref() != Some(&install)
        }
        None => ext.macro_installs.remove(file).is_some(),
    };
    if changed { save_macro_installs(s) } else { None }
}

/// Writes the record of installed macros to the Macros folder; the problem, if any, as a warning.
fn save_macro_installs(s: &Session) -> Option<String> {
    let ext = s.extensions();
    let dir = ext.macros_dir.as_ref()?;
    extensions::save_macro_installs(dir, &ext.macro_installs).err().map(|e| format!("the record of installed macros was not saved: {e}"))
}

/// Writes the module switches to the Modules folder; the problem, if any, as a warning.
fn save_switches(s: &Session) -> Option<String> {
    let ext = s.extensions();
    let dir = ext.modules_dir.as_ref()?;
    extensions::save_switches(dir, &ext.module_switches).err().map(|e| format!("the module switches were not saved: {e}"))
}

fn installed_json(
    m: &glyphcraft_plugins::Manifest,
    file: Option<&str>,
    path: Option<&Path>,
    enabled: bool,
    replaced: bool,
    warning: Option<String>,
) -> Value {
    let mut out = json!({
        "kind": m.kind.name(), "id": m.id, "name": m.name, "version": m.version,
        "file": file, "path": path.map(|p| p.display().to_string()), "enabled": enabled, "replaced": replaced,
    });
    if let (Some(w), Some(o)) = (warning, out.as_object_mut()) {
        o.insert("warning".into(), json!(w));
    }
    out
}

// ── Index entries ───────────────────────────────────────────────────────────────────────────────

pub(crate) fn install_from_index(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("pluginManager.install", v)?;
    let id = p.str("id")?;
    let version = p.opt_str("version")?;
    let (entry, source) = match p.opt_str("index")? {
        Some(path) => {
            if crate::extension_index::scheme(path).is_some() || redact(path) != path {
                return Err(p.bad(format!("`index` is the path of an index file on this computer, not {}", redact(path))));
            }
            let bytes = super::plugin_manager::read_index_file(Path::new(path)).map_err(|e| p.bad(e))?;
            let index = crate::extension_index::Index::parse(&bytes).map_err(|e| p.bad(format!("{path}: {e}")))?;
            let entry = find_entry(std::slice::from_ref(&index), id, version).cloned();
            (entry, Some(Location::Local(PathBuf::from(path))))
        }
        None => {
            let ext = s.extensions();
            let found =
                ext.indexes.iter().find_map(|l| find_entry(std::slice::from_ref(&l.index), id, version).map(|e| (e.clone(), l.source.clone())));
            match found {
                Some((entry, source)) => (Some(entry), Some(Location::of_source(&source).map_err(|e| p.bad(e))?)),
                None => (None, None),
            }
        }
    };
    let entry = entry.ok_or_else(|| match version {
        Some(version) => p.bad(format!("no extension index offers {id:?} version {version:?}")),
        None => p.bad(format!("no extension index offers {id:?}")),
    })?;
    let bytes = match p.opt_str("dataBase64")? {
        Some(data) => decode_base64(&p, data)?,
        None => read_entry_file(&p, &entry, source.as_ref())?,
    };
    verify_download(&entry, &bytes).map_err(|e| p.bad(e))?;
    let file_name = entry.url.rsplit(['/', '\\']).next().filter(|n| !n.is_empty() && !n.contains(['?', '#']));
    if entry.kind == EntryKind::Macro {
        // Named after the entry's id, so the listing and Remove find it by that id.
        let name = extension_sync::macro_file(&entry.id);
        return install_macro(s, &p, &bytes, Some(&name), true, Some(&entry.version));
    }
    let plugin = Plugin::load(&bytes, Limits::default()).map_err(|e| p.bad(e.to_string()))?;
    let plugin_kind = plugin.kind();
    if entry_kind_name(entry.kind) != plugin_kind.name() {
        return Err(p.bad(format!(
            "the index lists {:?} as a {} module, but the file is a {} module",
            entry.id,
            entry_kind_name(entry.kind),
            plugin_kind.name()
        )));
    }
    if plugin.id() != entry.id {
        return Err(p.bad(format!("the index lists module {:?}, but the file holds module {:?}", entry.id, plugin.id())));
    }
    let name = free_module_name(s, &p, &entry.id, file_name.filter(|n| extensions::is_module_file(n)))?;
    install_module(s, &p, &bytes, name.as_deref(), None, true, true)
}

/// The file name for the module `id` from an index: `None` when it is installed from a file already (it keeps that
/// one), else the first of `file_name` and the id that no file in the Modules folder has, so an index never overwrites
/// another module.
fn free_module_name(s: &Session, p: &Params, id: &str, file_name: Option<&str>) -> Result<Option<String>> {
    let ext = s.extensions();
    let Some(dir) = &ext.modules_dir else { return Ok(None) };
    if ext.registry.get(id).is_some_and(|m| m.file.is_some()) {
        return Ok(None);
    }
    let names = file_name.into_iter().chain([id]).filter_map(|n| folder_file_name(p, n, MODULE_EXTENSION).ok());
    let mut free = names.filter(|n| ext.registry.by_file(n).is_none() && !dir.join(n).exists());
    match free.next() {
        Some(name) => Ok(Some(name)),
        None => Err(p.bad(format!(
            "module {id:?} has no free file name in the Modules folder: a file that holds another module, or cannot be loaded, has it"
        ))),
    }
}

/// The first entry with `id` (and `version`, when given) in `indexes`.
fn find_entry<'a>(indexes: &'a [crate::extension_index::Index], id: &str, version: Option<&str>) -> Option<&'a Entry> {
    indexes.iter().flat_map(|i| &i.entries).find(|e| e.id == id && version.is_none_or(|v| e.version == v))
}

/// Reads the file of an entry of the local index `index`: a path, absolute or beside the index file. An entry of an
/// HTTPS index never names a file on this computer.
fn read_entry_file(p: &Params, entry: &Entry, index: Option<&Location>) -> Result<Vec<u8>> {
    match index.map(|i| i.resolve(&entry.url)) {
        Some(Location::Local(path)) => read_capped(p, &path),
        _ => Err(p.bad(format!("{:?} is on the network: the host downloads it and passes it as dataBase64", entry.id))),
    }
}

/// Checks downloaded bytes against the entry's size and SHA-256.
fn verify_download(entry: &Entry, bytes: &[u8]) -> std::result::Result<(), String> {
    let mismatch = |what: String| format!("the file of {:?} does not match its index entry ({what}); nothing was installed", entry.id);
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) != entry.size {
        return Err(mismatch(format!(
            "{} {bytes}, the entry says {}",
            bytes.len(),
            entry.size,
            bytes = glyphcraft_model::noun(bytes.len(), "byte", "bytes")
        )));
    }
    let sum = sha256::hex(bytes);
    if !sum.eq_ignore_ascii_case(entry.sha256.trim()) {
        return Err(mismatch(format!("SHA-256 {sum}, the entry says {}", entry.sha256.chars().take(64).collect::<String>())));
    }
    Ok(())
}

fn entry_kind_name(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::Filter => "filter",
        EntryKind::Reporter => "reporter",
        EntryKind::Check => "check",
        EntryKind::Script => "script",
        EntryKind::Format => "format",
        EntryKind::Macro => "macro",
    }
}

// ── Removing ────────────────────────────────────────────────────────────────────────────────────

fn remove(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("pluginManager.remove", v)?;
    let id = p.str("id")?;
    let ext = s.extensions();
    if let Some(m) = ext.registry.get(id) {
        let kind = m.plugin.kind().name();
        crate::work::seal()?;
        let moved = match (&m.file, &ext.modules_dir) {
            (Some(file), Some(dir)) if dir.join(file).exists() => Some(extensions::move_out_of_folder(dir, file).map_err(EngineError::Io)?),
            _ => None,
        };
        s.extensions_mut().forget_module(id);
        super::script_module::forget(s, id);
        let mut out = json!({"id": id, "kind": kind, "movedTo": moved.map(|p| p.display().to_string())});
        if let (Some(w), Some(o)) = (save_switches(s), out.as_object_mut()) {
            o.insert("warning".into(), json!(w));
        }
        return Ok(out);
    }
    let failed_macro = ext.macros.iter().any(|e| e.error.is_some() && e.path == id);
    // A module that failed to load has no id: its file name stands for it.
    if !failed_macro && ext.find_macro(id).is_none() && ext.module_failures.iter().any(|(file, _)| file == id) {
        crate::work::seal()?;
        let moved = match &ext.modules_dir {
            Some(dir) if dir.join(id).exists() => Some(extensions::move_out_of_folder(dir, id).map_err(EngineError::Io)?),
            _ => None,
        };
        s.extensions_mut().forget_failed_module(id);
        let mut out = json!({"id": id, "kind": "module", "movedTo": moved.map(|p| p.display().to_string())});
        if let (Some(w), Some(o)) = (save_switches(s), out.as_object_mut()) {
            o.insert("warning".into(), json!(w));
        }
        return Ok(out);
    }
    // The file of a macro that failed to load wins over a macro with that name as its title.
    let found = if failed_macro { Some(id.to_string()) } else { ext.find_macro(id).map(|(path, _)| path.to_string()) };
    let Some(path) = found else {
        return Err(p.bad(format!("no module or macro {id:?} is installed")));
    };
    // The title of a macro may be the id of an extension that is not installed: only its path is sure to mean the macro.
    if path != id && path != extension_sync::macro_file(id) && extension_sync::find_entry(ext, id, None).is_some() {
        return Err(p.bad(format!("the extension {id:?} is not installed; the macro of that title is {path:?}: name it by that path")));
    }
    crate::work::seal()?;
    let moved = match &ext.macros_dir {
        Some(dir) if dir.join(&path).exists() => Some(extensions::move_out_of_folder(dir, &path).map_err(EngineError::Io)?),
        _ => None,
    };
    let recorded = s.extensions().macro_installs.contains_key(&path);
    s.extensions_mut().forget_macro(&path);
    let mut out = json!({"id": path, "kind": "macro", "movedTo": moved.map(|p| p.display().to_string())});
    if recorded && let (Some(w), Some(o)) = (save_macro_installs(s), out.as_object_mut()) {
        o.insert("warning".into(), json!(w));
    }
    Ok(out)
}

// ── Listing and info ────────────────────────────────────────────────────────────────────────────

fn list(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("pluginManager.list", v)?;
    let state = p.opt_str("state")?.unwrap_or("all");
    if !matches!(state, "all" | "installed" | "notInstalled") {
        return Err(p.bad(format!("`state` is \"all\", \"installed\" or \"notInstalled\", not {state:?}")));
    }
    let kind = p.opt_str("type")?;
    if let Some(k) = kind
        && !matches!(k, "filter" | "reporter" | "check" | "script" | "format" | "macro")
    {
        return Err(p.bad(format!("`type` is \"filter\", \"reporter\", \"check\", \"script\", \"format\" or \"macro\", not {k:?}")));
    }
    let language = p.opt_str("language")?.unwrap_or("en");
    if language.chars().count() > MAX_LANGUAGE_TAG {
        return Err(p.bad(format!("`language` is a language tag of at most {MAX_LANGUAGE_TAG} characters")));
    }
    let query = p.opt_str("query")?.map(|q| q.chars().take(MAX_QUERY_CHARS).collect::<String>().to_lowercase());
    let ext = s.extensions();
    let mut entries = Vec::new();
    let mut ids = BTreeSet::new();
    // Macros of the Macros folder that an index entry stands for, so they are listed once.
    let mut covered = BTreeSet::new();
    for loaded in &ext.indexes {
        let location = Location::of_source(&loaded.source).ok();
        let shown = redact(&loaded.source);
        for e in &loaded.index.entries {
            if !ids.insert(e.id.clone()) {
                continue;
            }
            let mut row = json!({
                "id": e.id, "kind": entry_kind_name(e.kind), "title": e.title(language), "vendor": e.vendor, "version": e.version,
                "description": e.description(language), "size": e.size, "sha256": e.sha256, "source": "index", "index": shown,
            });
            if let Some(o) = row.as_object_mut() {
                for (key, link) in [("homepage", &e.homepage), ("funding", &e.funding)] {
                    if let Some(link) = link {
                        o.insert(key.into(), json!(link));
                    }
                }
                if let Some(location) = &location {
                    o.insert("network".into(), json!(matches!(location.resolve(&e.url), Location::Https(_))));
                    if let Some(shot) = &e.screenshot {
                        let shot = match location.resolve(shot) {
                            Location::Https(url) => redact(&url),
                            Location::Local(path) => path.display().to_string(),
                        };
                        o.insert("screenshot".into(), json!(shot));
                    }
                }
                let installed = if e.kind == EntryKind::Macro {
                    // The file an install makes: another macro with the entry's id as its title is the user's own.
                    let file = extension_sync::macro_file(&e.id);
                    let found = ext.macro_files.contains_key(&file).then_some(file.as_str());
                    if let Some(path) = found {
                        covered.insert(path.to_string());
                        let update = extension_sync::macro_to_update(ext, e);
                        o.insert("update".into(), json!(update.is_some()));
                        o.insert("edited".into(), json!(update == Some(true)));
                        o.insert("file".into(), json!(path));
                        if let Some(version) = extension_sync::macro_version(ext, path) {
                            o.insert("installedVersion".into(), json!(version));
                        }
                    }
                    found.is_some()
                } else if let Some(m) = ext.registry.get(&e.id) {
                    o.insert("installedVersion".into(), json!(m.plugin.manifest().version));
                    o.insert("update".into(), json!(extension_sync::module_to_update(ext, e).is_some()));
                    o.insert("enabled".into(), json!(m.enabled));
                    o.insert("new".into(), json!(m.new));
                    o.insert("file".into(), json!(m.file));
                    if let Some(error) = ext.module_errors.get(&e.id) {
                        o.insert("lastError".into(), json!(error));
                    }
                    true
                } else {
                    false
                };
                o.insert("installed".into(), json!(installed));
            }
            entries.push(row);
        }
    }
    for m in ext.registry.list().iter().filter(|m| !ids.contains(m.plugin.id())) {
        let man = m.plugin.manifest();
        let mut row = json!({
            "id": man.id, "kind": man.kind.name(), "title": man.name, "vendor": man.author, "version": man.version,
            "description": man.description, "installed": true, "enabled": m.enabled, "new": m.new, "file": m.file,
            "size": m.plugin.size(), "sha256": m.sha256, "source": "installed",
        });
        if let (Some(error), Some(o)) = (ext.module_errors.get(&man.id), row.as_object_mut()) {
            o.insert("lastError".into(), json!(error));
        }
        entries.push(row);
    }
    for e in ext.macros.iter().filter(|e| e.error.is_none() && !ids.contains(&e.path) && !covered.contains(&e.path)) {
        entries.push(json!({
            "id": e.path, "kind": "macro", "title": e.title, "vendor": "", "version": "", "description": e.description,
            "installed": true, "file": e.path, "source": "folder",
        }));
    }
    let text = |row: &Value, key: &str| row.get(key).and_then(Value::as_str).unwrap_or_default().to_lowercase();
    entries.retain(|row| {
        let installed = row.get("installed").and_then(Value::as_bool).unwrap_or(false);
        let state_ok = match state {
            "installed" => installed,
            "notInstalled" => !installed,
            _ => true,
        };
        let kind_ok = kind.is_none_or(|k| row.get("kind").and_then(Value::as_str) == Some(k));
        let query_ok = query.as_deref().is_none_or(|q| ["id", "title", "vendor", "description"].iter().any(|key| text(row, key).contains(q)));
        state_ok && kind_ok && query_ok
    });
    let modules = ext.module_failures.iter().map(|(file, error)| json!({"file": file, "kind": "module", "error": error}));
    let macros = ext.macros.iter().filter_map(|e| Some(json!({"file": e.path, "kind": "macro", "error": e.error.as_ref()?})));
    let failed: Vec<Value> = modules.chain(macros).collect();
    Ok(json!({"count": entries.len(), "entries": entries, "failed": failed, "safeMode": ext.safe_mode}))
}

fn info(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("plugin.info", v)?;
    let id = p.str("id")?;
    let ext = s.extensions();
    let m = ext.registry.get(id).ok_or_else(|| p.bad(format!("no module {id:?} is installed")))?;
    let man = m.plugin.manifest();
    let params: Vec<Value> = man.params.iter().map(|(name, spec)| param_json(name, spec)).collect();
    let scope = (man.kind == Kind::Check).then_some(man.scope);
    let modes: Vec<Mode> = [Mode::Open, Mode::Export].into_iter().filter(|m| man.supports(*m)).collect();
    Ok(json!({
        "id": man.id, "name": man.name, "version": man.version, "kind": man.kind.name(), "author": man.author,
        "description": man.description, "capabilities": man.capabilities, "params": params, "defaults": man.defaults(),
        "scope": scope, "checks": man.checks, "tables": man.tables, "commands": man.commands, "extensions": man.extensions,
        "modes": modes,
        "paramsDoc": man.params_doc(), "size": m.plugin.size(), "sha256": m.sha256, "enabled": m.enabled, "new": m.new,
        "file": m.file, "runs": ext.runnable(id, man.kind).is_ok(), "lastError": ext.module_errors.get(id),
    }))
}

fn param_json(name: &str, spec: &ParamSpec) -> Value {
    let default = spec.default_value();
    match spec {
        ParamSpec::Number { min, max, .. } => json!({"name": name, "type": "number", "min": min, "max": max, "default": default}),
        ParamSpec::Int { min, max, .. } => json!({"name": name, "type": "int", "min": min, "max": max, "default": default}),
        ParamSpec::Bool { .. } => json!({"name": name, "type": "bool", "default": default}),
        ParamSpec::Choice { options, .. } => json!({"name": name, "type": "choice", "options": options, "default": default}),
    }
}

fn app_info(s: &mut Session, v: &Value) -> Result<Value> {
    Params::new("app.info", v)?;
    let now = s.now();
    let ext = s.extensions();
    let uptime = match (ext.started_at, now) {
        (Some(start), Some(now)) => Some(now.saturating_sub(start).max(0)),
        _ => None,
    };
    let limits: Map<String, Value> = LIMITS_TABLE.iter().map(|(name, value)| ((*name).to_string(), json!(value))).collect();
    let failed: Vec<Value> = ext.module_failures.iter().map(|(file, error)| json!({"file": file, "error": error})).collect();
    Ok(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "started": ext.started_at,
        "uptimeSeconds": uptime,
        "safeMode": ext.safe_mode,
        "surfaces": ext.surfaces,
        "modules": ext.modules_json(),
        "failedModules": failed,
        "modulesFolder": ext.modules_dir.as_ref().map(|d| d.display().to_string()),
        "macrosFolder": ext.macros_dir.as_ref().map(|d| d.display().to_string()),
        "macros": ext.macros.len(),
        "log": {"entries": ext.log.len()},
        "limits": limits,
    }))
}

fn load_extensions(s: &mut Session, v: &Value) -> Result<Value> {
    Params::new("app.loadExtensions", v)?;
    crate::work::seal()?;
    let ext = s.extensions_mut();
    ext.leave_safe_mode();
    let enabled = ext.registry.list().iter().filter(|m| m.enabled).count();
    Ok(json!({"safeMode": false, "enabled": enabled}))
}

// ── Running a filter ────────────────────────────────────────────────────────────────────────────

/// What a filter run computed before anything changes.
struct Computed {
    /// `(glyph, layer id, new layer)` for each target layer.
    layers: Vec<(String, String, Layer)>,
    skipped: Vec<Value>,
    log: Vec<String>,
}

/// The layers a run addresses.
struct Scope {
    glyphs: Vec<String>,
    /// `None`: every master layer.
    layers: Option<Vec<String>>,
    single: bool,
    selection: Vec<NodeRef>,
    selection_only: bool,
}

fn show_reporter(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("view.showReporter", v)?;
    let id = p.str("id")?;
    let mut list = extensions::shown_reporters(s.settings());
    let was = list.iter().any(|shown| shown == id);
    let on = p.bool_or("on", !was)?;
    let registry = &s.extensions().registry;
    let is_reporter = |id: &str| registry.get(id).is_some_and(|m| m.plugin.kind() == Kind::Reporter);
    if on && !is_reporter(id) {
        return Err(p.bad(match registry.get(id) {
            Some(m) => format!("module {id:?} is a {} module, not a reporter", m.plugin.kind().name()),
            None => format!("no module {id:?} is installed"),
        }));
    }
    // A switch that is on already keeps its place.
    if on != was {
        if on {
            if list.len() >= extensions::MAX_SHOWN_REPORTERS {
                list.retain(|shown| is_reporter(shown));
            }
            if list.len() >= extensions::MAX_SHOWN_REPORTERS {
                return Err(p.bad(format!("at most {} reporters can be shown", extensions::MAX_SHOWN_REPORTERS)));
            }
            list.push(id.to_string());
        } else {
            list.retain(|shown| shown != id);
        }
        s.settings_mut().set_reserved(Reserved::ShownReporters, &list).map_err(|e| p.bad(e.to_string()))?;
    }
    Ok(json!({ "id": id, "on": on, "reporters": list }))
}

fn run_filter(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("plugin.runFilter", v)?;
    let id = p.str("id")?;
    let plugin = s.extensions().runnable(id, Kind::Filter).map_err(|e| p.bad(e))?;
    let given = p.get("params").cloned().unwrap_or(Value::Null);
    let params = plugin.manifest().validate_params(&given).map_err(|e| p.bad(e.to_string()))?;
    let scope = scope(&p, s.font()?)?;
    let computed = compute(s.font()?, &plugin, &params, &scope);
    let computed = match computed {
        Ok(c) => c,
        Err(Failure::Locked(glyph)) => return Err(EngineError::Locked(glyph)),
        Err(Failure::Params(message)) => return Err(p.bad(message)),
        Err(Failure::Module(message)) => {
            s.extensions_mut().note_module_error(id, &message);
            return Err(p.bad(message));
        }
    };
    let label = plugin.manifest().name.clone();
    let mut glyphs: Vec<String> = Vec::new();
    let count = computed.layers.len();
    s.edit(&label, |font| {
        for (glyph, layer_id, new) in computed.layers {
            let mut g = font.glyph_mut(&glyph)?;
            if let Some(layer) = g.layers.iter_mut().find(|l| l.id == layer_id) {
                *layer = new;
            }
            if glyphs.last() != Some(&glyph) {
                glyphs.push(glyph);
            }
        }
        Ok(())
    })?;
    let ext = s.extensions_mut();
    for line in &computed.log {
        ext.log.push_module_line(id, line);
    }
    if s.console_on() {
        for line in &computed.log {
            s.extensions().console.write(&format!("[{id}] {line}"));
        }
    }
    Ok(json!({"id": id, "glyphs": glyphs, "layers": count, "skipped": computed.skipped, "log": computed.log}))
}

/// Why a filter run stopped before changing anything.
enum Failure {
    Locked(String),
    Params(String),
    Module(String),
}

/// Reads `glyph` or `glyphs`, `layer` or `layers`, `points` and `selectionOnly`.
fn scope(p: &Params, font: &Font) -> Result<Scope> {
    let (glyphs, single) = match (p.get("glyph"), p.get("glyphs")) {
        (Some(_), Some(_)) => return Err(p.bad("give `glyph` or `glyphs`, not both")),
        (Some(_), None) => {
            let name = p.str("glyph")?;
            if font.glyph(name).is_none() {
                return Err(p.bad(format!("there is no glyph `{name}`")));
            }
            (vec![name.to_string()], true)
        }
        (None, _) => {
            let glyphs = p.opt_glyphs("glyphs", font)?.ok_or_else(|| p.bad("`glyph` or `glyphs` is required"))?;
            if glyphs.is_empty() {
                return Err(p.bad("`glyphs` is empty"));
            }
            (glyphs, false)
        }
    };
    let layers = match (p.get("layer"), p.get("layers")) {
        (Some(_), Some(_)) => return Err(p.bad("give `layer` or `layers`, not both")),
        (Some(_), None) => Some(vec![p.str("layer")?.to_string()]),
        (None, Some(Value::Array(a))) if a.len() > MAX_LAYER_IDS => {
            return Err(p.bad(format!("`layers` holds {} ids; at most {MAX_LAYER_IDS} are allowed", a.len())));
        }
        (None, Some(_)) => {
            let mut seen = BTreeSet::new();
            let ids: Vec<String> = p.strings("layers")?.into_iter().filter(|id| seen.insert(*id)).map(str::to_string).collect();
            if ids.is_empty() {
                return Err(p.bad("`layers` is empty"));
            }
            Some(ids)
        }
        (None, None) => None,
    };
    let selection_only = p.bool_or("selectionOnly", false)?;
    let selection = if p.get("points").is_some() {
        if !single || layers.as_ref().is_none_or(|l| l.len() != 1) {
            return Err(p.bad("`points` name nodes in one layer: give `glyph` and one `layer`"));
        }
        let t = Targets::parse(p)?;
        t.resolve(font)?;
        t.points.iter().map(|&(shape, node)| NodeRef { shape, node }).collect()
    } else {
        Vec::new()
    };
    if selection_only && selection.is_empty() {
        return Err(p.bad("`selectionOnly` needs the selected `points`"));
    }
    Ok(Scope { glyphs, layers, single, selection, selection_only })
}

/// Runs the module on every target layer and checks each result; changes nothing.
fn compute(font: &Font, plugin: &Arc<Plugin>, params: &Map<String, Value>, scope: &Scope) -> std::result::Result<Computed, Failure> {
    let bytes_of_params = serde_json::to_vec(params).map_err(|e| Failure::Params(e.to_string()))?;
    let mut out = Computed { layers: Vec::new(), skipped: Vec::new(), log: Vec::new() };
    let id = plugin.id();
    for name in &scope.glyphs {
        let glyph = font.glyph(name).ok_or_else(|| Failure::Params(format!("there is no glyph `{name}`")))?;
        if glyph.info.locked {
            if scope.single {
                return Err(Failure::Locked(name.clone()));
            }
            out.skipped.push(locked_entry(name));
            continue;
        }
        let targets: Vec<&Layer> = match &scope.layers {
            Some(ids) => {
                for missing in ids.iter().filter(|id| !glyph.layers.iter().any(|l| l.id == **id)) {
                    if scope.single {
                        return Err(Failure::Params(format!("glyph `{name}` has no layer `{missing}`")));
                    }
                    out.skipped.push(json!({"glyph": name, "layer": missing, "reason": "the glyph has no such layer"}));
                }
                glyph.layers.iter().filter(|l| ids.contains(&l.id)).collect()
            }
            None => glyph.layers.iter().filter(|l| l.is_master_layer()).collect(),
        };
        for layer in targets {
            let failed = |e: String| Failure::Module(format!("module {id:?} on glyph `{name}`, layer `{}`: {e}", layer.id));
            if scope.selection.is_empty() {
                let (new, log) = export_filter::run_on_layer(plugin, font, glyph, layer, params).map_err(|e| failed(e.to_string()))?;
                out.log.extend(log);
                out.layers.push((name.clone(), layer.id.clone(), new));
                continue;
            }
            let input = LayerInput::from_layer(font, glyph, layer).map_err(|e| failed(e.to_string()))?.with_selection(scope.selection.clone());
            let bytes = input.to_json().map_err(|e| failed(e.to_string()))?;
            let result = plugin.call(&bytes, &bytes_of_params).and_then(|o| FilterOutput::parse(&o)).map_err(|e| failed(e.to_string()))?;
            let new =
                if scope.selection_only { keep_selected(&result, layer, &scope.selection) } else { result.apply(layer).map_err(|e| e.to_string()) };
            let new = new.map_err(failed)?;
            out.log.extend(result.log);
            out.layers.push((name.clone(), layer.id.clone(), new));
        }
    }
    Ok(out)
}

/// `layer` with only the paths that hold a selected node taken from the module's result; the
/// result must list the layer's shapes in their order.
fn keep_selected(result: &FilterOutput, layer: &Layer, selection: &[NodeRef]) -> std::result::Result<Layer, String> {
    if result.shapes.len() != layer.shapes.len() {
        return Err(format!(
            "with selectionOnly the module must return every shape of the layer, in the order they have: it returned {} for {}",
            result.shapes.len(),
            layer.shapes.len()
        ));
    }
    let selected: BTreeSet<usize> = selection.iter().map(|r| r.shape).collect();
    let shapes = layer
        .shapes
        .iter()
        .zip(&result.shapes)
        .enumerate()
        .map(|(i, (old, new))| if selected.contains(&i) { new.clone() } else { old.clone() })
        .collect();
    FilterOutput { shapes, anchors: None, width: None, log: Vec::new() }.apply(layer).map_err(|e| e.to_string())
}
