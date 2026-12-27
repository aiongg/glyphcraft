//! Part of `cmd::test_install`: what no area uses of it.

pub use glyphcraft_engine_export::cmd::test_install::*;

use std::io::{Read as _, Write as _};

use serde_json::{Value, json};
use sha2::Digest as _;

use super::*;
use crate::params::Params;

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
