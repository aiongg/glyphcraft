//! Test Install: copies of the exported fonts in the user's font folder, so that other
//! applications can set text in them. Rows: `export.testInstall`, `file.removeTestInstalls`.
//!
//! Every file is named `GlyphCraftTest-<document>-<export name>` and listed, with a hash of what
//! was written, in [`RECORD`] in the same folder. A file is replaced or removed only while it
//! holds what the record says GlyphCraft wrote; any other file is left alone.

use std::collections::BTreeMap;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use super::compile::{Container, Dest};
use super::*;
use crate::EngineError;
use crate::params::Params;

/// The setting that lets a caller confined to automation folders use Test Install.
pub const AUTOMATION_SETTING: &str = "export.testInstallFromAutomation";
/// The list of the files Test Install wrote, in the font folder.
pub const RECORD: &str = ".glyphcraft-test-fonts.json";
const PREFIX: &str = "GlyphCraftTest-";
/// Largest record read, in bytes.
const MAX_RECORD_BYTES: u64 = 1 << 20;
/// Most files the record lists.
const MAX_FILES: usize = 4096;
/// Largest installed font compared with its record.
const MAX_FONT_BYTES: u64 = 1 << 29;
/// Longest installed file name, in bytes.
const MAX_NAME_BYTES: usize = 200;

/// The folder Test Install writes to, in place of the system's user font folder. Hosts and tests
/// set it through [`Session::slot_mut`](crate::Session::slot_mut).
#[derive(Clone, Debug, Default)]
pub struct UserFontFolder(pub Option<PathBuf>);

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "file.removeTestInstalls",
            "Remove Test Installs",
            [],
            None,
            "{} delete the fonts Test Install put in the user's font folder, for every document. A file that changed since, or that cannot be read or deleted, is kept and named in `kept`. Refused for a caller confined to automation folders unless the setting export.testInstallFromAutomation is on → {removed: [path], kept: [path]}",
            has_doc_or_not,
            remove
        )
        .writes_files(),
    ]
}

fn has_doc_or_not(_: &Session) -> std::result::Result<(), String> {
    Ok(())
}

/// Where one export installs.
pub(super) struct TestInstall {
    folder: PathBuf,
    document: String,
}

/// One built font to install: its export file name, and its bytes or the file holding them.
pub(super) struct Built {
    pub name: String,
    pub path: Option<PathBuf>,
    pub data: Option<Vec<u8>>,
}

/// The system's folder for one user's fonts.
fn system_folder() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from).filter(|p| p.is_absolute());
    if cfg!(target_os = "macos") {
        var("HOME").map(|h| h.join("Library/Fonts"))
    } else if cfg!(target_os = "windows") {
        var("LOCALAPPDATA").map(|l| l.join("Microsoft/Windows/Fonts"))
    } else {
        var("XDG_DATA_HOME").or_else(|| var("HOME").map(|h| h.join(".local/share"))).map(|d| d.join("fonts"))
    }
}

/// The user's font folder, when this caller may write to it.
fn folder(s: &Session, p: &Params) -> Result<PathBuf> {
    if cfg!(target_arch = "wasm32") {
        return Err(EngineError::Unsupported("Test Install in the browser: it has no font folder".into()));
    }
    if crate::file_access::current().is_some() && s.settings().get_bool(AUTOMATION_SETTING) != Some(true) {
        return Err(p.bad(format!(
            "Test Install writes to the user's font folder, which a caller confined to automation folders may not do unless the setting {AUTOMATION_SETTING} is on"
        )));
    }
    s.slot::<UserFontFolder>()
        .and_then(|f| f.0.clone())
        .or_else(system_folder)
        .ok_or_else(|| EngineError::Unsupported("Test Install: the user's font folder is not known".into()))
}

/// The install `testInstall` asks for, checked before anything is built.
pub(super) fn request(s: &Session, p: &Params, containers: &[Container]) -> Result<Option<TestInstall>> {
    if !p.bool_or("testInstall", false)? {
        return Ok(None);
    }
    if !containers.contains(&Container::Plain) {
        return Err(p.bad("Test Install needs the plain (.ttf or .otf) files: add \"plain\" to `containers`"));
    }
    let folder = folder(s, p)?;
    let doc = s.doc()?;
    // The same document replaces its own copy: a saved one by its path, another by its family.
    let source = match &doc.path {
        Some(path) => format!("path:{}", path.to_string_lossy()),
        None => format!("family:{}", doc.font.family_name),
    };
    let document = hex(&Sha256::digest(source.as_bytes())).chars().take(8).collect();
    Ok(Some(TestInstall { folder, document }))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Entry {
    name: String,
    document: String,
    sha256: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Record {
    files: Vec<Entry>,
}

/// A name the record may hold: a file of this folder that Test Install names.
fn is_ours(name: &str) -> bool {
    name.starts_with(PREFIX) && name.len() <= MAX_NAME_BYTES && !name.contains(['/', '\\', '\0'])
}

/// At most `limit` bytes of the regular file at `path`; `None` when there is no file there. A
/// link, a folder or a longer file is an error.
fn read_file(path: &Path, limit: u64) -> std::result::Result<Option<Vec<u8>>, String> {
    let fail = |e: std::io::Error| format!("`{}`: {e}", path.display());
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(fail(e)),
    };
    if !meta.is_file() {
        return Err(format!("`{}` is not a plain file", path.display()));
    }
    let mut data = Vec::new();
    std::fs::File::open(path).map_err(fail)?.take(limit.saturating_add(1)).read_to_end(&mut data).map_err(fail)?;
    if data.len() as u64 > limit {
        return Err(format!("`{}` is larger than {limit} bytes", path.display()));
    }
    Ok(Some(data))
}

fn read_record(folder: &Path) -> std::result::Result<Record, String> {
    let path = folder.join(RECORD);
    let Some(bytes) = read_file(&path, MAX_RECORD_BYTES)? else { return Ok(Record::default()) };
    let record: Record = serde_json::from_slice(&bytes)
        .map_err(|e| format!("`{}` cannot be read, so it is not known which fonts Test Install wrote: {e}", path.display()))?;
    if record.files.len() > MAX_FILES || record.files.iter().any(|f| !is_ours(&f.name)) {
        return Err(format!("`{}` lists what Test Install does not write", path.display()));
    }
    Ok(record)
}

/// Writes `data` to `path` through a new file beside it, which takes its place at once.
fn write_whole(path: &Path, data: &[u8]) -> std::result::Result<(), String> {
    let temp = stage(path, data)?;
    std::fs::rename(&temp, path).map_err(|e| {
        let _ = std::fs::remove_file(&temp);
        format!("`{}`: {e}", path.display())
    })
}

/// A new file beside `path` holding `data`.
fn stage(path: &Path, data: &[u8]) -> std::result::Result<PathBuf, String> {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.tmp", std::process::id()));
    let temp = path.with_file_name(name);
    let fail = |e: std::io::Error| format!("`{}`: {e}", temp.display());
    // Left by an install that was stopped.
    let _ = std::fs::remove_file(&temp);
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&temp).map_err(fail)?;
    if let Err(e) = file.write_all(data).and_then(|()| file.sync_all()) {
        let _ = std::fs::remove_file(&temp);
        return Err(fail(e));
    }
    Ok(temp)
}

fn write_record(folder: &Path, files: Vec<Entry>) -> std::result::Result<(), String> {
    let bytes = serde_json::to_vec_pretty(&Record { files }).map_err(|e| e.to_string())?;
    write_whole(&folder.join(RECORD), &bytes)
}

/// Whether the file at `path` holds what the record says was written there; `None`: no file.
fn unchanged(path: &Path, name: &str, record: &Record) -> std::result::Result<Option<bool>, String> {
    let Some(data) = read_file(path, MAX_FONT_BYTES)? else { return Ok(None) };
    let hash = hex(&Sha256::digest(&data));
    Ok(Some(record.files.iter().any(|f| f.name == name && f.sha256 == hash)))
}

/// The installed name of the export file `name`, at most [`MAX_NAME_BYTES`] long.
fn installed_name(document: &str, name: &str) -> String {
    let leaf = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let (stem, extension) = leaf.rsplit_once('.').unwrap_or((leaf, "ttf"));
    let head = format!("{PREFIX}{document}-");
    let room = MAX_NAME_BYTES.saturating_sub(head.len() + extension.len() + 1);
    let mut kept = String::new();
    for c in stem.chars() {
        if kept.len() + c.len_utf8() > room {
            break;
        }
        kept.push(if c == '\0' { '_' } else { c });
    }
    format!("{head}{kept}.{extension}")
}

impl TestInstall {
    /// [`TestInstall::install`] after the export wrote its files: with a destination, a failed
    /// install is a warning, because the export is already there; without one it is the error.
    pub(super) fn finish(&self, fonts: Vec<Built>, dest: &Dest, warnings: &mut Vec<String>) -> Result<Vec<String>> {
        match self.install(fonts) {
            Ok(paths) => {
                if cfg!(target_os = "windows") {
                    warnings.push("Windows lists a user's font only once it is registered: open the installed file and choose Install".into());
                }
                Ok(paths.iter().map(|p| p.to_string_lossy().into_owned()).collect())
            }
            Err(e) if matches!(dest, Dest::Memory) => Err(EngineError::Unsupported(format!("Test Install: {e}"))),
            Err(e) => {
                warnings.push(format!("Test Install did not happen: {e}"));
                Ok(Vec::new())
            }
        }
    }

    /// Puts `fonts` in the folder in place of the document's earlier test copy. Nothing changes
    /// when a name is taken by a file Test Install did not write.
    fn install(&self, fonts: Vec<Built>) -> std::result::Result<Vec<PathBuf>, String> {
        let mut wanted: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        for font in fonts {
            let name = installed_name(&self.document, &font.name);
            let data = match (font.data, &font.path) {
                (Some(data), _) => data,
                (None, Some(path)) => read_file(path, MAX_FONT_BYTES)?.ok_or_else(|| format!("`{}` is gone", path.display()))?,
                (None, None) => return Err(format!("`{}` was not built", font.name)),
            };
            if wanted.insert(name, data).is_some() {
                return Err(format!("two fonts of the export are named `{}`: they cannot both be installed", font.name));
            }
        }
        if wanted.is_empty() {
            return Err("the export built no plain font to install".into());
        }
        std::fs::create_dir_all(&self.folder).map_err(|e| format!("`{}`: {e}", self.folder.display()))?;
        let record = read_record(&self.folder)?;
        for name in wanted.keys() {
            let path = self.folder.join(name);
            if unchanged(&path, name, &record)? == Some(false) {
                return Err(format!("`{}` is not a file Test Install wrote, or changed since: it is not replaced", path.display()));
            }
        }
        let new: Vec<Entry> = wanted
            .iter()
            .map(|(name, data)| Entry { name: name.clone(), document: self.document.clone(), sha256: hex(&Sha256::digest(data)) })
            .collect();
        // Both the old and the new contents are on record while the files change, so a stopped
        // install leaves every file known.
        let mut both = record.files.clone();
        both.extend(new.iter().filter(|e| !record.files.contains(e)).cloned());
        if both.len() > MAX_FILES {
            return Err(format!("Test Install already holds {MAX_FILES} files: remove the test installs first"));
        }
        let mut staged = Vec::with_capacity(wanted.len());
        let installed = self.replace(&wanted, both, &mut staged);
        if installed.is_err() {
            // One that took its place is no longer under this name.
            for (temp, _) in &staged {
                let _ = std::fs::remove_file(temp);
            }
        }
        let installed = installed?;
        // The rest of the document's earlier copy goes.
        let mut left: Vec<Entry> = new;
        for entry in &record.files {
            if wanted.contains_key(&entry.name) {
                continue;
            }
            if entry.document != self.document {
                left.push(entry.clone());
                continue;
            }
            let path = self.folder.join(&entry.name);
            let gone = match unchanged(&path, &entry.name, &record) {
                Ok(Some(true)) => std::fs::remove_file(&path).is_ok(),
                Ok(_) => true,
                // It cannot be read now, which does not make it another program's.
                Err(_) => false,
            };
            if !gone {
                left.push(entry.clone());
            }
        }
        write_record(&self.folder, left)?;
        Ok(installed)
    }

    /// Writes `wanted` beside their places, then the record `both`, then moves each file to its
    /// place. `staged` lists the files written, for the caller to remove after a failure.
    fn replace(
        &self,
        wanted: &BTreeMap<String, Vec<u8>>,
        both: Vec<Entry>,
        staged: &mut Vec<(PathBuf, PathBuf)>,
    ) -> std::result::Result<Vec<PathBuf>, String> {
        for (name, data) in wanted {
            let path = self.folder.join(name);
            staged.push((stage(&path, data)?, path));
        }
        write_record(&self.folder, both)?;
        let mut installed = Vec::with_capacity(staged.len());
        for (temp, path) in staged.iter() {
            std::fs::rename(temp, path).map_err(|e| format!("`{}`: {e}", path.display()))?;
            installed.push(path.clone());
        }
        Ok(installed)
    }
}

fn remove(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("file.removeTestInstalls", raw)?;
    let folder = folder(s, &p)?;
    let record = read_record(&folder).map_err(|e| p.bad(e))?;
    let mut removed = Vec::new();
    let mut kept = Vec::new();
    let mut left = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for entry in &record.files {
        if !seen.insert(entry.name.as_str()) {
            continue;
        }
        let path = folder.join(&entry.name);
        let shown = path.to_string_lossy().into_owned();
        let known = match unchanged(&path, &entry.name, &record) {
            Ok(None) => continue,
            Ok(Some(true)) if std::fs::remove_file(&path).is_ok() => {
                removed.push(shown);
                continue;
            }
            // Someone else's file now: it leaves the record and stays.
            Ok(Some(false)) => false,
            // It cannot be removed or read now: a later call may.
            Ok(Some(true)) | Err(_) => true,
        };
        kept.push(shown);
        if known {
            // Every content on record for the name, as a stopped install leaves two.
            left.extend(record.files.iter().filter(|f| f.name == entry.name).cloned());
        }
    }
    if !record.files.is_empty() {
        write_record(&folder, left).map_err(|e| p.bad(e))?;
    }
    Ok(json!({ "removed": removed, "kept": kept }))
}
