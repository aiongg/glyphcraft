//! Builds kept between runs (`--rebuild`, `--cache`) and the hash of GlyphCraft's font
//! (`--expect-hash`).
//!
//! A kept work folder holds, beside the builds themselves:
//!
//! - `reference.json`: the reference build (or its failure) and the key of what it was built
//!   from: the compiler and its executable, the options, and the sizes and times of the source's
//!   files. A failed build is reported again from it without building.
//! - `glyphcraft.<ext>`, `glyphcraft.json` (the names GlyphCraft read and its warnings) and
//!   `glyphcraft.sha256`.
//!
//! The records are read back as untrusted input: size-capped, and a record that does not parse
//! counts as absent.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::tools::Built;
use crate::{Hint, Ours, Settings};

/// The reference build's record in a kept work folder.
pub const REFERENCE_RECORD: &str = "reference.json";
/// The record of GlyphCraft's font beside it.
pub const OURS_RECORD: &str = "glyphcraft.json";
/// The SHA-256 of GlyphCraft's font, in hex.
pub const OURS_HASH: &str = "glyphcraft.sha256";
/// Largest record read back.
const MAX_RECORD: u64 = 4 << 20;
/// Largest font read back from a kept folder.
const MAX_FONT: u64 = 1 << 30;
/// Most folder entries looked at for a source's key; a larger source is keyed by these.
const MAX_ENTRIES: usize = 100_000;
/// Deepest folder level looked at for a source's key.
const MAX_DEPTH: usize = 16;

/// What a kept folder says about the reference build.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReferenceRecord {
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub built: Option<Built>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl ReferenceRecord {
    /// The build as the run would have made it; a build whose font is gone is a failure.
    pub fn result(self) -> Result<Built, String> {
        match (self.built, self.error) {
            (Some(b), _) if b.path.is_file() => Ok(b),
            (Some(b), _) => Err(format!("the reused reference build's font {} is gone; --rebuild reference builds it again", b.path.display())),
            (None, Some(e)) => Err(format!("{e} (reported again from an earlier run; --rebuild reference builds it again)")),
            (None, None) => Err("the earlier run's reference record is empty; --rebuild reference builds it again".into()),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct OursRecord {
    #[serde(default)]
    family: String,
    #[serde(default)]
    style: String,
    #[serde(default)]
    warnings: Vec<String>,
}

/// The SHA-256 of `bytes` in lower-case hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// Is `name` one of the files GlyphCraft's side keeps in a work folder?
pub(crate) fn is_ours_file(name: &str, ext: &str) -> bool {
    name == OURS_RECORD || name == OURS_HASH || name == format!("glyphcraft.{ext}")
}

fn read_capped(path: &Path, max: u64) -> Option<Vec<u8>> {
    use std::io::Read;
    let file = std::fs::File::open(path).ok()?;
    if file.metadata().ok()?.len() > max {
        return None;
    }
    let mut buf = Vec::new();
    file.take(max).read_to_end(&mut buf).ok()?;
    Some(buf)
}

pub(crate) fn load_reference(dir: &Path) -> Option<ReferenceRecord> {
    serde_json::from_slice(&read_capped(&dir.join(REFERENCE_RECORD), MAX_RECORD)?).ok()
}

pub(crate) fn save_reference(dir: &Path, key: &str, built: &Result<Built, String>) -> Result<(), String> {
    let record = match built {
        Ok(b) => ReferenceRecord { key: key.to_string(), built: Some(b.clone()), error: None },
        Err(e) => ReferenceRecord { key: key.to_string(), built: None, error: Some(e.clone()) },
    };
    let path = dir.join(REFERENCE_RECORD);
    let text = serde_json::to_string_pretty(&record).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| format!("cannot keep the reference record at {}: {e}", path.display()))
}

/// GlyphCraft's font and what it read, from a kept folder.
pub(crate) fn load_ours(dir: &Path, ext: &str) -> Option<Ours> {
    let bytes = read_capped(&dir.join(format!("glyphcraft.{ext}")), MAX_FONT)?;
    let record: OursRecord = read_capped(&dir.join(OURS_RECORD), MAX_RECORD).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    Some(Ours { bytes, warnings: record.warnings, hint: Hint { family: record.family, style: record.style } })
}

/// Keeps GlyphCraft's font, its record and its hash in `dir`.
pub(crate) fn save_ours(dir: &Path, ext: &str, ours: &Ours, hash: &str) -> Result<(), String> {
    let font = dir.join(format!("glyphcraft.{ext}"));
    std::fs::write(&font, &ours.bytes).map_err(|e| format!("cannot keep GlyphCraft's font at {}: {e}", font.display()))?;
    let record = OursRecord { family: ours.hint.family.clone(), style: ours.hint.style.clone(), warnings: ours.warnings.clone() };
    let text = serde_json::to_string_pretty(&record).map_err(|e| e.to_string())?;
    let path = dir.join(OURS_RECORD);
    std::fs::write(&path, text).map_err(|e| format!("cannot keep {}: {e}", path.display()))?;
    let path = dir.join(OURS_HASH);
    std::fs::write(&path, format!("{hash}\n")).map_err(|e| format!("cannot keep {}: {e}", path.display()))
}

/// The key of a reference build of `source` with `settings`: a hash of everything that changes
/// the reference's font.
pub fn key(settings: &Settings, source: &Path) -> String {
    let o = &settings.options;
    let mut h = Sha256::new();
    let mut put = |s: &str| {
        h.update(s.as_bytes());
        h.update([0u8]);
    };
    put(settings.oracle.name());
    put(settings.flavour.extension());
    put(&format!("{:?}", o.mode));
    put(&settings.timestamp.to_string());
    put(&format!("{:?}", settings.tool_flags()));
    for tool in [Some(&settings.tool), o.gftools.as_ref(), o.config.as_ref()].into_iter().flatten() {
        put(&file_stamp(tool));
    }
    // A file source may read files beside it (a designspace's UFOs, included feature files).
    let root = if source.is_dir() { source.to_path_buf() } else { source.parent().map(Path::to_path_buf).unwrap_or_default() };
    put(&source.to_string_lossy());
    let mut entries: Vec<(PathBuf, String)> = Vec::new();
    let skip = settings.keep.as_ref().and_then(|k| std::fs::canonicalize(k).ok());
    collect(&root, 0, skip.as_deref(), &mut entries);
    entries.sort();
    for (path, stamp) in &entries {
        put(&path.to_string_lossy());
        put(stamp);
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// A file's path, size and modification time as text.
fn file_stamp(path: &Path) -> String {
    let meta = std::fs::metadata(path).ok();
    let len = meta.as_ref().map(std::fs::Metadata::len).unwrap_or(0);
    let modified = meta.and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_nanos()).unwrap_or(0);
    format!("{} {len} {modified}", path.display())
}

/// The stamps of the files under `dir`, leaving out `skip` (the kept folder, when it lies inside
/// the source's folder).
fn collect(dir: &Path, depth: usize, skip: Option<&Path>, out: &mut Vec<(PathBuf, String)>) {
    if depth > MAX_DEPTH {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        if out.len() >= MAX_ENTRIES {
            return;
        }
        let path = entry.path();
        let Ok(kind) = entry.file_type() else { continue };
        // Version control and the harness's own files say nothing about the source.
        let name = entry.file_name();
        if name == ".git" || name.to_string_lossy().starts_with(".glyphcraft-oracle") {
            continue;
        }
        if kind.is_dir() {
            if skip.is_some_and(|s| std::fs::canonicalize(&path).is_ok_and(|p| p == s)) {
                continue;
            }
            collect(&path, depth + 1, skip, out);
        } else {
            let stamp = file_stamp(&path);
            out.push((path, stamp));
        }
    }
}
