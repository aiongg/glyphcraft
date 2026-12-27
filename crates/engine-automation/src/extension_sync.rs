//! Reading extension indexes and installing from them for a host that can download: which files to
//! fetch ([`index_downloads`], [`update_downloads`], [`install_download`], [`screenshot_download`];
//! the query `pluginManager.downloads` lists them), and the whole run over the host's fetch
//! ([`sync`], [`install`]). Rows: `pluginManager.downloads`, `pluginManager.automaticUpdates`.
//! The index format is in [`crate::extension_index`].
//!
//! The engine opens no connection. A [`Download`] carries the URL for the host, with the user
//! name and password of its index; [`Download::source`], its `Debug` form, command replies and
//! the errors made here show it without them. The host hands the bytes back through the commands
//! `pluginManager.reloadIndexes` (`fetched`) and `pluginManager.install` (`dataBase64`), which
//! check an entry's file against the size and SHA-256 its index gives before writing anything.
//!
//! One [`sync`] downloads at most [`MAX_SYNC_DOWNLOADS`] entry files and [`MAX_SYNC_BYTES`] in
//! all. The updates beyond that are counted in the report's `left` and offered again next time.

use std::collections::{BTreeMap, BTreeSet};

use base64::Engine as _;
use glyphcraft_plugins::Installed;
use serde_json::{Map, Value, json};

use crate::extension_index::{
    Entry, EntryKind, IndexSource, Location, MAX_INDEX_BYTES, MAX_INDEXES, MAX_SCREENSHOT_BYTES, SOURCES_SETTING, parse_sources, redact, user_info,
};
use crate::extensions::{ExtensionState, LoadedIndex};
use crate::macros::MACRO_EXTENSION;
use crate::{EngineError, Result, Session, work};

/// Most entry files one [`sync`] downloads, and `pluginManager.downloads` lists.
pub const MAX_SYNC_DOWNLOADS: usize = 256;
/// Most bytes one [`sync`] downloads, indexes included.
pub const MAX_SYNC_BYTES: usize = 512 << 20;
/// Longest text kept of a fetch's error, in characters.
const MAX_FETCH_ERROR_CHARS: usize = 500;

/// The host's blocking download: the URL (which may carry a user name and password) and the
/// largest body accepted, in bytes.
pub type Fetch<'a> = dyn Fn(&str, usize) -> std::result::Result<Vec<u8>, String> + 'a;

/// What a downloaded file is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// An extension index of the user's list.
    Index,
    /// The new version of an installed module or macro.
    Update,
    /// An entry's module or macro file.
    Install,
    /// An entry's screenshot.
    Screenshot,
}

impl Purpose {
    pub fn name(self) -> &'static str {
        match self {
            Purpose::Index => "index",
            Purpose::Update => "update",
            Purpose::Install => "install",
            Purpose::Screenshot => "screenshot",
        }
    }
}

/// One file the host has to fetch.
#[derive(Clone, PartialEq, Eq)]
pub struct Download {
    pub purpose: Purpose,
    /// The entry's id and version; `None` for an index.
    pub entry: Option<(String, String)>,
    /// An index's position in the list, which is its position in `fetched`; `None` for an entry's file.
    pub position: Option<usize>,
    /// The largest body to accept.
    pub max_bytes: usize,
    url: String,
}

impl Download {
    /// The URL to fetch, with the user name and password when its index has them: for the
    /// request only, never for a message.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// The URL without user name and password.
    pub fn source(&self) -> String {
        redact(&self.url)
    }

    /// The download as `pluginManager.downloads` lists it.
    pub fn to_json(&self) -> Value {
        let mut out = json!({"purpose": self.purpose.name(), "source": self.source(), "maxBytes": self.max_bytes});
        if let Some(o) = out.as_object_mut() {
            if let Some((id, version)) = &self.entry {
                o.insert("id".into(), json!(id));
                o.insert("version".into(), json!(version));
            }
            if let Some(position) = self.position {
                o.insert("index".into(), json!(position));
            }
        }
        out
    }
}

impl std::fmt::Debug for Download {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Download")
            .field("purpose", &self.purpose)
            .field("entry", &self.entry)
            .field("position", &self.position)
            .field("max_bytes", &self.max_bytes)
            .field("url", &self.source())
            .finish()
    }
}

/// The sources of the user's index list.
pub fn user_sources(s: &Session) -> Vec<IndexSource> {
    let text = s.settings().get(SOURCES_SETTING).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
    parse_sources(&text)
}

/// The HTTPS indexes of `sources`; local ones are read by the engine.
pub fn index_downloads(sources: &[IndexSource]) -> Vec<Download> {
    sources
        .iter()
        .take(MAX_INDEXES)
        .enumerate()
        .filter_map(|(i, source)| match Location::of_source(&source.location) {
            Ok(Location::Https(url)) => Some(Download { purpose: Purpose::Index, entry: None, position: Some(i), max_bytes: MAX_INDEX_BYTES, url }),
            _ => None,
        })
        .collect()
}

/// The automatic updates that are on the network.
#[derive(Debug, Default)]
pub struct UpdateDownloads {
    /// Their files, at most [`MAX_SYNC_DOWNLOADS`] with the refused ones.
    pub files: Vec<Download>,
    /// The updates whose address is refused: the entry's id, and why.
    pub refused: Vec<(String, String)>,
    /// How many more there are.
    pub left: usize,
}

/// The files of the automatic updates that are on the network. None in safe mode, where nothing is installed.
pub fn update_downloads(s: &Session) -> UpdateDownloads {
    if s.extensions().safe_mode {
        return UpdateDownloads::default();
    }
    let wanted: Vec<Update> = updates(s.extensions()).into_iter().filter(|u| u.automatic && u.network).collect();
    let mut out = UpdateDownloads { left: wanted.len().saturating_sub(MAX_SYNC_DOWNLOADS), ..UpdateDownloads::default() };
    for u in wanted.iter().take(MAX_SYNC_DOWNLOADS) {
        match install_download(s, &u.id, Some(&u.version)) {
            Ok(file) => out.files.extend(file.map(|d| Download { purpose: Purpose::Update, ..d })),
            Err(e) => out.refused.push((u.id.clone(), e)),
        }
    }
    out
}

/// The first entry with `id` (and `version`, when given) in the session's indexes, and its index.
pub fn find_entry<'a>(ext: &'a ExtensionState, id: &str, version: Option<&str>) -> Option<(&'a Entry, &'a LoadedIndex)> {
    ext.indexes.iter().find_map(|l| l.index.find(id, version).map(|e| (e, l)))
}

/// The file of the entry `id` (in `version`, else the first listed); `None` when it is local, so
/// that the engine reads it.
pub fn install_download(s: &Session, id: &str, version: Option<&str>) -> std::result::Result<Option<Download>, String> {
    let (entry, index) = find_entry(s.extensions(), id, version).ok_or_else(|| match version {
        Some(version) => format!("no extension index offers {id:?} version {version:?}"),
        None => format!("no extension index offers {id:?}"),
    })?;
    let max = usize::try_from(entry.size.min(entry.kind.max_size())).map_err(|e| e.to_string())?;
    entry_file(entry, index, &entry.url, Purpose::Install, max)
}

/// The screenshot of the first entry `id`; `None` when it is local (`pluginManager.list` gives its path).
pub fn screenshot_download(s: &Session, id: &str) -> std::result::Result<Option<Download>, String> {
    let (entry, index) = find_entry(s.extensions(), id, None).ok_or_else(|| format!("no extension index offers {id:?}"))?;
    let shot = entry.screenshot.as_deref().ok_or_else(|| format!("{id:?} has no screenshot"))?;
    entry_file(entry, index, shot, Purpose::Screenshot, MAX_SCREENSHOT_BYTES)
}

fn entry_file(
    entry: &Entry,
    index: &LoadedIndex,
    reference: &str,
    purpose: Purpose,
    max_bytes: usize,
) -> std::result::Result<Option<Download>, String> {
    Ok(match Location::of_source(&index.source)?.resolve(reference) {
        // An index on the network that names a `file://` address: no host may open it.
        Location::Https(url) if !url.to_ascii_lowercase().starts_with("https://") => {
            return Err(format!("{}: only https:// is fetched", redact(&url)));
        }
        Location::Https(url) => Some(Download { purpose, entry: Some((entry.id.clone(), entry.version.clone())), position: None, max_bytes, url }),
        Location::Local(_) => None,
    })
}

/// The file in the Macros folder that an index entry `id` installs.
pub(crate) fn macro_file(id: &str) -> String {
    format!("{id}.{MACRO_EXTENSION}")
}

/// The installed module that `entry` updates: one of another version whose file is another one.
pub(crate) fn module_to_update<'a>(ext: &'a ExtensionState, entry: &Entry) -> Option<&'a Installed> {
    if entry.kind == EntryKind::Macro {
        return None;
    }
    ext.registry.get(&entry.id).filter(|m| m.plugin.manifest().version != entry.version && !m.sha256.eq_ignore_ascii_case(&entry.sha256))
}

/// Whether the installed macro file of `entry` is another one than the entry's (`None`: it is the
/// same, or none is installed), and if so whether the user wrote or edited it: an index did not
/// install it as it is now.
pub(crate) fn macro_to_update(ext: &ExtensionState, entry: &Entry) -> Option<bool> {
    if entry.kind != EntryKind::Macro {
        return None;
    }
    let file = macro_file(&entry.id);
    let sum = ext.macro_sums.get(&file)?;
    if sum.eq_ignore_ascii_case(&entry.sha256) {
        return None;
    }
    Some(ext.macro_installs.get(&file).is_none_or(|i| i.sha256 != *sum))
}

/// The version an index installed the macro `file` in, while the file is as it was installed.
pub(crate) fn macro_version<'a>(ext: &'a ExtensionState, file: &str) -> Option<&'a str> {
    let install = ext.macro_installs.get(file)?;
    (ext.macro_sums.get(file) == Some(&install.sha256)).then_some(install.version.as_str())
}

/// An installed module or macro that an index offers another version of.
#[derive(Clone, Debug)]
pub(crate) struct Update {
    pub id: String,
    pub kind: EntryKind,
    pub version: String,
    /// `None` for a macro the user wrote or edited.
    pub installed_version: Option<String>,
    /// The index's location (with credentials; redacted in results).
    pub index: String,
    /// It installs without asking: the index's updates are automatic and the macro is not `edited`.
    pub automatic: bool,
    /// A macro the user wrote or edited.
    pub edited: bool,
    /// Its file is on the network.
    pub network: bool,
}

/// The updates the session's indexes offer; the first index listing an id wins, as in the listing.
pub(crate) fn updates(ext: &ExtensionState) -> Vec<Update> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for l in &ext.indexes {
        let Ok(location) = Location::of_source(&l.source) else { continue };
        for e in &l.index.entries {
            if !seen.insert(e.id.as_str()) {
                continue;
            }
            let (installed_version, edited) = if let Some(m) = module_to_update(ext, e) {
                (Some(m.plugin.manifest().version.clone()), false)
            } else if let Some(edited) = macro_to_update(ext, e) {
                (macro_version(ext, &macro_file(&e.id)).map(str::to_string), edited)
            } else {
                continue;
            };
            out.push(Update {
                id: e.id.clone(),
                kind: e.kind,
                version: e.version.clone(),
                installed_version,
                index: l.source.clone(),
                automatic: !l.manual_updates && !edited,
                edited,
                network: matches!(location.resolve(&e.url), Location::Https(_)),
            });
        }
    }
    out
}

/// What a [`sync`] does.
#[derive(Clone, Copy, Debug, Default)]
pub struct SyncOptions<'a> {
    /// The index list, one line each as in the setting; `None` reads the user's.
    pub indexes: Option<&'a [String]>,
    /// Only offer the updates: install none.
    pub offer_only: bool,
}

/// What is left of [`MAX_SYNC_BYTES`].
struct Budget(usize);

impl Budget {
    fn allows(&self, download: &Download) -> bool {
        download.max_bytes <= self.0
    }

    /// Fetches `download`, refusing a body over its limit whatever the fetch let through.
    fn get(&mut self, download: &Download, fetch: &Fetch) -> std::result::Result<Vec<u8>, String> {
        let bytes = fetch(download.url(), download.max_bytes).map_err(|e| without_credentials(&e, download.url()))?;
        self.0 = self.0.saturating_sub(bytes.len());
        if bytes.len() > download.max_bytes {
            return Err(format!("{}: larger than {} bytes", download.source(), download.max_bytes));
        }
        Ok(bytes)
    }
}

/// A fetch's error without the user name and password of `url`, cut to a readable length.
fn without_credentials(error: &str, url: &str) -> String {
    let mut text = error.replace(url, &redact(url));
    if let Some(user) = user_info(url).and_then(|range| url.get(range)).filter(|u| !u.is_empty()) {
        text = text.replace(user, "…");
        if let Some((_, password)) = user.split_once(':').filter(|(_, p)| !p.is_empty()) {
            text = text.replace(password, "…");
        }
    }
    text.chars().take(MAX_FETCH_ERROR_CHARS).collect()
}

/// Reads the indexes, downloading the HTTPS ones with `fetch`, then installs the automatic
/// updates: the local ones as `pluginManager.reloadIndexes` does, then those on the network after
/// downloading them. An index or update that fails is reported and leaves the others, and the
/// installed version, as they were. Returns the reply of `pluginManager.reloadIndexes` with the
/// downloaded updates marked `installed` or listed in `failed`, and `left`, the count of automatic
/// updates not downloaded because of the limits or a cancellation.
pub fn sync(s: &mut Session, options: SyncOptions, fetch: &Fetch) -> Result<Value> {
    let sources = match options.indexes {
        // Too many lines: the command below refuses them, so nothing is fetched.
        Some(lines) if lines.len() > MAX_INDEXES => Vec::new(),
        Some(lines) => parse_sources(&lines.join("\n")),
        None => user_sources(s),
    };
    let mut budget = Budget(MAX_SYNC_BYTES);
    let mut fetched = vec![Value::Null; sources.len()];
    let mut errors: BTreeMap<usize, String> = BTreeMap::new();
    for download in index_downloads(&sources) {
        work::check()?;
        let Some(position) = download.position else { continue };
        let got = if budget.allows(&download) {
            budget.get(&download, fetch)
        } else {
            Err(format!("not downloaded: one reading of the indexes downloads at most {} MiB", MAX_SYNC_BYTES >> 20))
        };
        match got {
            Ok(bytes) => {
                if let Some(slot) = fetched.get_mut(position) {
                    *slot = json!(base64::engine::general_purpose::STANDARD.encode(bytes));
                }
            }
            Err(e) => {
                errors.insert(position, e);
            }
        }
    }
    // Built by hand: `json!` would copy the downloaded indexes.
    let mut params = Map::new();
    params.insert("fetched".into(), Value::Array(fetched));
    params.insert("automaticUpdates".into(), json!(!options.offer_only));
    if let Some(lines) = options.indexes {
        params.insert("indexes".into(), json!(lines));
    }
    let mut report = s.execute("pluginManager.reloadIndexes", &Value::Object(params))?;
    // The command only knows that an index was not handed over; the fetch knows why.
    if let Some(indexes) = report.get_mut("indexes").and_then(Value::as_array_mut) {
        for (position, error) in errors {
            if let Some(index) = indexes.get_mut(position).and_then(Value::as_object_mut) {
                index.insert("error".into(), json!(error));
            }
        }
    }

    let mut left = 0usize;
    if !options.offer_only {
        let updates = update_downloads(s);
        left = updates.left;
        for (id, error) in updates.refused {
            note_update(&mut report, &id, Some(error));
        }
        for download in updates.files {
            let Some((id, version)) = download.entry.clone() else { continue };
            if work::check().is_err() || !budget.allows(&download) {
                left = left.saturating_add(1);
                continue;
            }
            let outcome = budget.get(&download, fetch).and_then(|bytes| install_bytes(s, &id, &version, &bytes).map_err(|e| e.to_string()));
            note_update(&mut report, &id, outcome.err());
        }
    }
    if let Some(o) = report.as_object_mut() {
        o.insert("left".into(), json!(left));
    }
    Ok(report)
}

/// Marks the update `id` of a report as installed, or adds it to the failed ones.
fn note_update(report: &mut Value, id: &str, error: Option<String>) {
    let Some(error) = error else {
        let updates = report.get_mut("updates").and_then(Value::as_array_mut);
        if let Some(u) = updates.and_then(|u| u.iter_mut().find(|u| u.get("id").and_then(Value::as_str) == Some(id)))
            && let Some(o) = u.as_object_mut()
        {
            o.insert("installed".into(), json!(true));
        }
        return;
    };
    if let Some(failed) = report.get_mut("failed").and_then(Value::as_array_mut) {
        failed.push(json!({"id": id, "error": error}));
    }
}

/// Installs the entry `id` (in `version`, else the first listed) as `pluginManager.install` does,
/// downloading its file with `fetch` when it is on the network. Returns that command's reply.
pub fn install(s: &mut Session, id: &str, version: Option<&str>, fetch: &Fetch) -> Result<Value> {
    let download = install_download(s, id, version).map_err(EngineError::Io)?;
    let Some(download) = download else {
        return s.execute("pluginManager.install", &json!({"id": id, "version": version}));
    };
    let bytes = Budget(MAX_SYNC_BYTES).get(&download, fetch).map_err(EngineError::Io)?;
    // The version the file was fetched for, not whichever is listed first by now.
    let version = download.entry.as_ref().map_or("", |(_, version)| version.as_str());
    install_bytes(s, id, version, &bytes)
}

fn install_bytes(s: &mut Session, id: &str, version: &str, bytes: &[u8]) -> Result<Value> {
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
    s.execute("pluginManager.install", &json!({"id": id, "version": version, "dataBase64": data}))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

    use super::*;

    #[test]
    fn a_fetch_error_loses_the_credentials_in_every_form() {
        let url = "https://user:secret@example.com/i.json";
        for error in ["https://user:secret@example.com/i.json: 404", "GET user:secret@example.com", "password secret refused"] {
            let shown = without_credentials(error, url);
            assert!(!shown.contains("secret"), "{shown}");
        }
        assert_eq!(without_credentials("timed out", url), "timed out");
        assert_eq!(without_credentials("no such host", "https://example.com/i.json"), "no such host");
        assert_eq!(without_credentials(&"x".repeat(10_000), url).len(), MAX_FETCH_ERROR_CHARS);
    }

    #[test]
    fn a_download_is_shown_without_its_credentials() {
        let sources = parse_sources("/srv/i.json\nmanual https://user:secret@example.com/i.json\nhttp://plain.example/i.json");
        let downloads = index_downloads(&sources);
        assert_eq!(downloads.len(), 1, "local and refused lines are not fetched");
        assert_eq!((downloads[0].position, downloads[0].max_bytes), (Some(1), MAX_INDEX_BYTES));
        assert_eq!(downloads[0].url(), "https://user:secret@example.com/i.json");
        assert!(!format!("{:?} {}", downloads[0], downloads[0].to_json()).contains("secret"));
    }

    #[test]
    fn a_body_over_its_limit_is_refused_even_when_the_fetch_let_it_through() {
        let download =
            Download { purpose: Purpose::Install, entry: None, position: None, max_bytes: 4, url: "https://u:secret@example.com/a".into() };
        let mut budget = Budget(6);
        assert!(budget.allows(&download));
        let error = budget.get(&download, &|_, _| Ok(vec![0; 5])).unwrap_err();
        assert!(error.contains("larger than 4 bytes") && !error.contains("secret"), "{error}");
        assert!(!budget.allows(&download), "what was read counts against the total");
    }
}
