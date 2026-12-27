//! Fonts of a family that somebody installed in another way than by Test Install, which leaves them as they are:
//! `file.exportCheck` names them before a test copy goes beside them.

use std::collections::HashSet;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};

use skrifa::raw::tables::name::Name;
use skrifa::raw::{FontData, FontRead as _};

use super::test_install::{PREFIX, UserFontFolder};
use super::*;

/// Most files and folders one search looks at.
const MAX_ENTRIES: usize = 50_000;
/// How deep it goes into the folders in a font folder.
const MAX_DEPTH: usize = 8;
/// Most fonts of a collection it reads.
const MAX_FACES: usize = 64;
/// Largest name table it reads, in bytes.
const MAX_NAME_TABLE: usize = 1 << 20;
/// Most files it names.
const MAX_FOUND: usize = 20;

/// The folders whose fonts every application of this user sees; `user` is the folder of Test Install.
fn folders(s: &Session, user: PathBuf) -> Vec<PathBuf> {
    let mut out = vec![user];
    // A host that sets the folder has only that one.
    if s.slot::<UserFontFolder>().is_some_and(|f| f.0.is_some()) {
        return out;
    }
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
    if cfg!(target_os = "macos") {
        out.extend(["/Library/Fonts", "/System/Library/Fonts", "/Network/Library/Fonts"].map(PathBuf::from));
    } else if cfg!(target_os = "windows") {
        out.extend(var("WINDIR").map(|w| w.join("Fonts")));
    } else {
        out.extend(var("HOME").map(|h| h.join(".fonts")));
        out.extend(["/usr/local/share/fonts", "/usr/share/fonts"].map(PathBuf::from));
    }
    out
}

/// The installed font files, Test Install's own left out, whose family is one of `families`.
pub(super) fn find(s: &Session, user: PathBuf, families: &HashSet<String>) -> Result<Vec<PathBuf>> {
    let (mut found, mut seen) = (Vec::new(), 0usize);
    let mut open: Vec<(PathBuf, usize)> = folders(s, user).into_iter().rev().map(|dir| (dir, 0)).collect();
    while let Some((dir, depth)) = open.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            crate::work::check()?;
            seen = seen.saturating_add(1);
            if seen > MAX_ENTRIES || found.len() >= MAX_FOUND {
                return Ok(found);
            }
            let path = entry.path();
            let Ok(meta) = std::fs::metadata(&path) else { continue };
            if meta.is_dir() {
                if depth < MAX_DEPTH {
                    open.push((path, depth.saturating_add(1)));
                }
                continue;
            }
            let extension = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            let font = matches!(extension.as_str(), "ttf" | "otf" | "ttc" | "otc");
            let own = entry.file_name().to_string_lossy().starts_with(PREFIX);
            if meta.is_file() && font && !own && families_of(&path).is_some_and(|of| of.iter().any(|f| families.contains(f))) {
                found.push(path);
            }
        }
    }
    Ok(found)
}

/// `name` as [`find`] compares it.
pub(super) fn folded(name: &str) -> String {
    name.trim().to_lowercase()
}

/// The family names of the font file at `path`, folded; only its name tables are read.
fn families_of(path: &Path) -> Option<HashSet<String>> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut read = |at: u64, len: usize| -> Option<Vec<u8>> {
        file.seek(SeekFrom::Start(at)).ok()?;
        let mut bytes = vec![0; len];
        file.read_exact(&mut bytes).ok()?;
        Some(bytes)
    };
    let long = |b: &[u8], at: usize| b.get(at..at.checked_add(4)?)?.try_into().ok().map(u32::from_be_bytes);
    let short = |b: &[u8], at: usize| b.get(at..at.checked_add(2)?)?.try_into().ok().map(u16::from_be_bytes);
    let head = read(0, 12)?;
    let faces = if head.starts_with(b"ttcf") {
        let count = (long(&head, 8)? as usize).min(MAX_FACES);
        let offsets = read(12, count.saturating_mul(4))?;
        (0..count).filter_map(|i| long(&offsets, i.saturating_mul(4))).collect()
    } else {
        vec![0]
    };
    let mut out = HashSet::new();
    for face in faces {
        let face = u64::from(face);
        let tables = usize::from(short(&read(face, 6)?, 4)?);
        let directory = read(face.saturating_add(12), tables.saturating_mul(16))?;
        let Some(record) = directory.chunks_exact(16).find(|r| r.starts_with(b"name")) else { continue };
        let (at, len) = (long(record, 8)?, long(record, 12)? as usize);
        if len > MAX_NAME_TABLE {
            continue;
        }
        let bytes = read(u64::from(at), len)?;
        let Ok(table) = Name::read(FontData::new(&bytes)) else { continue };
        let names = table.name_record().iter().filter(|r| matches!(r.name_id().to_u16(), 1 | 16));
        out.extend(names.filter_map(|r| r.string(table.string_data()).ok()).map(|n| folded(&n.chars().collect::<String>())));
    }
    Some(out)
}
