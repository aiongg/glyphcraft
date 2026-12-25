//! The Extension Manager's engine commands: reading the user's extension indexes with their
//! updates, listing the files a host has to download, and turning a module on or off. Rows:
//! `pluginManager.reloadIndexes`, `pluginManager.downloads`, `plugin.setEnabled`,
//! `pluginManager.repositories`, `pluginManager.automaticUpdates`, `addons.alternatePluginRepos`,
//! `addons.repo.*`. The index format is in `crate::extension_index`; installing and listing are in
//! `super::plugin`.
//!
//! The engine reads local indexes itself and takes HTTPS ones as bytes the host fetched
//! (`fetched`, by position in the list), so no URL with credentials appears in the parameters.
//! An index that cannot be read is reported and left out; the others still load. After loading,
//! every installed module that an index lists in another version, and every macro whose file
//! differs from the index's, is offered as an update; from an index whose updates are automatic,
//! an update whose file is local is installed at once (outside safe mode), and one on the network
//! is marked for the host to download and install with `pluginManager.install`. A macro the user
//! wrote or edited is never replaced without asking. An update keeps the module's switch.
//! `crate::extension_sync` does the whole run for a host that has a fetch.

use std::io::Read as _;
use std::path::Path;

use base64::Engine as _;
use serde_json::{Value, json};

use super::*;
use crate::extension_index::{EntryKind, Index, Location, MAX_INDEX_BYTES, MAX_INDEXES, parse_sources, redact};
use crate::extension_sync;
use crate::extensions::{self, LoadedIndex};
use crate::params::Params;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "pluginManager.reloadIndexes",
            "Reload Extension Indexes",
            [],
            None,
            "{indexes?: [line] (default: the lines of the addons.alternatePluginRepos setting; each a full path or an https:// URL, starting with \"manual \" when its updates are only offered), fetched?: [base64 | null] (the HTTPS indexes the host downloaded, by position in the list), automaticUpdates?: bool (true: install the updates of indexes whose line is not manual)} read every index in order, replacing the ones the session knows; an index that cannot be read is reported and left out. Then offer each installed module that an index lists in another version, and each macro whose file differs from the one an index lists (the first index listing an id wins), and install the automatic updates whose files are local, keeping each module's switch; a macro written or edited by the user (`edited`) is only offered, and in safe mode nothing is installed → {indexes: [{source, entries?, automaticUpdates, error?}], updates: [{id, kind, version, installedVersion?, index, automatic, edited, network, installed}], failed: [{id, error}]}",
            always,
            reload_indexes
        )
        .files(const { &[FileParam::read("indexes")] })
        .writes_files(),
        cmd!(
            query "pluginManager.downloads",
            "List Extension Downloads",
            [],
            None,
            "{phase: \"indexes\" | \"updates\" | \"install\" | \"screenshot\", id?: entry id (install and screenshot need it), version?: string (install; default: the first listed)} the files the host has to download: the HTTPS indexes of the addons.alternatePluginRepos setting, the automatic updates on the network (none in safe mode), an entry's file, or its screenshot; a file the engine reads from disk is not listed. `index` is an index's position in the list, for the `fetched` of pluginManager.reloadIndexes; `source` is the address without its user name and password; refuse a body over `maxBytes`. At most 256 are listed; `left` counts the others; `failed` names the updates whose address is refused → {downloads: [{purpose: \"index\" | \"update\" | \"install\" | \"screenshot\", id?, version?, index?, source, maxBytes}], failed: [{id, error}], left}",
            always,
            downloads
        ),
        cmd!(
            "plugin.setEnabled",
            "Turn Module On or Off",
            [],
            None,
            "{id: module id, enabled: bool} turn an installed module on or off; the switch is kept for its file in the Modules folder. A module copied in by hand stays off until turned on; in safe mode a module turned on runs only after Help › Load Extensions → {id, enabled, runs: bool, warning?}",
            always,
            set_enabled
        )
        .writes_files(),
    ]
}

/// Largest base64 text of one fetched index.
const MAX_FETCHED_CHARS: usize = MAX_INDEX_BYTES / 3 * 4 + 4;

fn reload_indexes(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("pluginManager.reloadIndexes", v)?;
    let given = p.opt_strings("indexes")?;
    // The person may install from the list later: what a request put in it, by the address of an index or by its content, names
    // no file that the request may not read, and no macro, which it may not install itself.
    let confined = crate::file_access::current().is_some();
    let named = given.is_some();
    let sources = match given {
        Some(lines) if lines.len() > MAX_INDEXES => return Err(p.bad(format!("at most {MAX_INDEXES} indexes"))),
        Some(lines) => parse_sources(&lines.join("\n")),
        None => extension_sync::user_sources(s),
    };
    let fetched = p.opt_array("fetched")?.map(Vec::as_slice).unwrap_or_default();
    if fetched.len() > MAX_INDEXES {
        return Err(p.bad(format!("`fetched` holds at most {MAX_INDEXES} indexes")));
    }
    let automatic = p.bool_or("automaticUpdates", true)?;

    let mut report = Vec::new();
    let mut loaded = Vec::new();
    for (i, source) in sources.into_iter().enumerate() {
        let shown = redact(&source.location);
        match read_index(&source.location, fetched.get(i)) {
            Ok(mut index) => {
                if confined
                    && let Ok(base) = Location::of_source(&source.location)
                    && (named || matches!(base, Location::Https(_)))
                {
                    let inside = |reference: &str| match base.resolve(reference) {
                        Location::Local(path) => crate::file_access::check_read(&path).is_ok(),
                        Location::Https(_) => true,
                    };
                    index
                        .entries
                        .retain(|entry| entry.kind != EntryKind::Macro && inside(&entry.url) && entry.screenshot.as_deref().is_none_or(inside));
                }
                report.push(json!({"source": shown, "entries": index.entries.len(), "automaticUpdates": source.automatic_updates}));
                // A file:// line is kept as its path, which entry files are found beside.
                let location = match Location::of_source(&source.location) {
                    Ok(Location::Local(path)) => path.display().to_string(),
                    _ => source.location.clone(),
                };
                loaded.push(LoadedIndex { source: location, index, manual_updates: !source.automatic_updates });
            }
            Err(error) => report.push(json!({"source": shown, "automaticUpdates": source.automatic_updates, "error": error})),
        }
    }
    crate::work::seal()?;
    s.extensions_mut().indexes = loaded;

    let install = automatic && !s.extensions().safe_mode;
    let mut updates = Vec::new();
    let mut failed = Vec::new();
    for u in extension_sync::updates(s.extensions()) {
        let mut installed = false;
        if install && u.automatic && !u.network {
            match super::plugin::install_from_index(s, &json!({"id": u.id, "version": u.version})) {
                Ok(_) => installed = true,
                Err(e) => failed.push(json!({"id": u.id, "error": e.to_string()})),
            }
        }
        let mut row = json!({
            "id": u.id, "kind": u.kind.name(), "version": u.version, "index": redact(&u.index), "automatic": u.automatic && automatic,
            "edited": u.edited, "network": u.network, "installed": installed,
        });
        if let (Some(version), Some(o)) = (u.installed_version, row.as_object_mut()) {
            o.insert("installedVersion".into(), json!(version));
        }
        updates.push(row);
    }
    Ok(json!({"indexes": report, "updates": updates, "failed": failed}))
}

fn downloads(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("pluginManager.downloads", v)?;
    let phase = p.str("phase")?;
    let mut failed = Vec::new();
    let (found, left) = match phase {
        "indexes" => (extension_sync::index_downloads(&extension_sync::user_sources(s)), 0),
        "updates" => {
            let updates = extension_sync::update_downloads(s);
            failed.extend(updates.refused.into_iter().map(|(id, error)| json!({"id": id, "error": error})));
            (updates.files, updates.left)
        }
        "install" => (extension_sync::install_download(s, p.str("id")?, p.opt_str("version")?).map_err(|e| p.bad(e))?.into_iter().collect(), 0),
        "screenshot" => (extension_sync::screenshot_download(s, p.str("id")?).map_err(|e| p.bad(e))?.into_iter().collect(), 0),
        other => return Err(p.bad(format!("`phase` is \"indexes\", \"updates\", \"install\" or \"screenshot\", not {other:?}"))),
    };
    let found: Vec<Value> = found.iter().map(extension_sync::Download::to_json).collect();
    Ok(json!({"downloads": found, "failed": failed, "left": left}))
}

/// Reads one index: a local file, or the base64 the host fetched for an HTTPS one.
fn read_index(location: &str, fetched: Option<&Value>) -> std::result::Result<Index, String> {
    let bytes = match Location::of_source(location)? {
        Location::Local(path) => read_index_file(&path)?,
        Location::Https(_) => match fetched {
            Some(Value::String(data)) if data.len() > MAX_FETCHED_CHARS => {
                return Err(format!("the index is larger than {} MiB", MAX_INDEX_BYTES >> 20));
            }
            Some(Value::String(data)) => {
                base64::engine::general_purpose::STANDARD.decode(data.trim()).map_err(|e| format!("the fetched index is not base64: {e}"))?
            }
            _ => return Err("not fetched yet: the host downloads HTTPS indexes".into()),
        },
    };
    Index::parse(&bytes).map_err(|e| e.to_string())
}

/// Reads an index file, refusing one over [`MAX_INDEX_BYTES`] without reading the rest.
pub(super) fn read_index_file(path: &Path) -> std::result::Result<Vec<u8>, String> {
    let file = crate::file_access::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut bytes = Vec::new();
    let limit = u64::try_from(MAX_INDEX_BYTES).unwrap_or(u64::MAX).saturating_add(1);
    file.take(limit).read_to_end(&mut bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    if bytes.len() > MAX_INDEX_BYTES {
        return Err(format!("{}: the index is larger than {} MiB", path.display(), MAX_INDEX_BYTES >> 20));
    }
    Ok(bytes)
}

/// Writes the module switches to the Modules folder; the problem, if any.
fn save_switches(s: &Session) -> Option<String> {
    let ext = s.extensions();
    let dir = ext.modules_dir.as_ref()?;
    extensions::save_switches(dir, &ext.module_switches).err().map(|e| format!("the module switches were not saved: {e}"))
}

fn set_enabled(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("plugin.setEnabled", v)?;
    let id = p.str("id")?;
    let enabled = p.get("enabled").and_then(Value::as_bool).ok_or_else(|| p.bad("`enabled` must be true or false"))?;
    crate::work::seal()?;
    s.extensions_mut().set_module_enabled(id, enabled).map_err(|e| p.bad(e))?;
    let mut out = json!({"id": id, "enabled": enabled, "runs": enabled && s.extensions().modules_run()});
    if let (Some(w), Some(o)) = (save_switches(s), out.as_object_mut()) {
        o.insert("warning".into(), json!(w));
    }
    Ok(out)
}
