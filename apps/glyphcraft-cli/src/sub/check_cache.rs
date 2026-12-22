//! The glyph hash map of `check outlines`: the file `data/com.adobe.type.processedHashMap` of a UFO
//! holds each glyph's outline hash and the programs that examined it, so that a later run leaves
//! unchanged glyphs alone (`--all` examines them again, `--clear-cache` deletes the file).
//!
//! The file format is that of `writeHashMap` and `readHashMap` in AFDKO 5.0.1's `ufotools.py`
//! (Apache License 2.0, Copyright 2015 Adobe): a Python dictionary with one `'glyph': ['hash',
//! ['program', ...]],` line per glyph and a `'hashMapVersion': (1, 0),` line. Entries of other
//! programs are kept as they are.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::io::Failure;

/// The file's name, in the UFO's `data` folder.
pub const FILE: &str = "com.adobe.type.processedHashMap"; // brand-ok: the file name the format sets

/// The name this program leaves in an entry's history.
const PROGRAM: &str = "glyphcraft check outlines";

const VERSION_KEY: &str = "hashMapVersion";
const VERSION: (u32, u32) = (1, 0);

/// Most entries read from one file.
const MAX_ENTRIES: usize = 200_000;

/// Largest map file read, in bytes.
const MAX_BYTES: u64 = 64 << 20;

/// Whether `path` is a UFO folder, the only input that keeps a hash map.
pub fn is_ufo(path: &str) -> bool {
    let p = Path::new(path);
    p.is_dir() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ufo"))
}

/// Where the map of the UFO `ufo` lives.
pub fn path(ufo: &Path) -> PathBuf {
    ufo.join("data").join(FILE)
}

/// Deletes the map of `ufo`; whether there was one.
pub fn remove(ufo: &Path) -> Result<bool, Failure> {
    let file = path(ufo);
    if !file.exists() {
        return Ok(false);
    }
    glyphcraft_engine::format::output::remove_file(&file).map_err(|e| Failure::Failed(format!("cannot delete {}: {e}", file.display())))?;
    Ok(true)
}

/// One glyph's entry: the hash of its outline and the programs that examined it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    hash: String,
    programs: Vec<String>,
}

/// The entries of a hash map file.
#[derive(Debug, Default)]
pub struct Cache {
    entries: BTreeMap<String, Entry>,
}

impl Cache {
    /// The map of `ufo`; empty when it has none or one of an older version. A newer version or a
    /// file that cannot be read is an error, so that the file is not overwritten.
    pub fn read(ufo: &Path) -> Result<Cache, String> {
        use std::io::Read as _;
        let file = path(ufo);
        if !file.exists() {
            return Ok(Cache::default());
        }
        let mut bytes = Vec::new();
        std::fs::File::open(&file)
            .and_then(|f| f.take(MAX_BYTES + 1).read_to_end(&mut bytes))
            .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(format!("{} is larger than {MAX_BYTES} bytes", file.display()));
        }
        let text = String::from_utf8(bytes).map_err(|_| format!("{} is not UTF-8 text", file.display()))?;
        Cache::parse(&text).map_err(|why| format!("{}: {why}", file.display()))
    }

    fn parse(text: &str) -> Result<Cache, String> {
        let mut entries = BTreeMap::new();
        let mut older = false;
        for line in text.lines() {
            let line = line.trim().trim_end_matches(',');
            let Some(rest) = line.strip_prefix('\'') else { continue };
            let Some((name, value)) = rest.split_once("': ") else { continue };
            if name == VERSION_KEY {
                let major = value.trim_start_matches('(').split(',').next().and_then(|n| n.trim().parse::<u32>().ok());
                match major {
                    Some(m) if m > VERSION.0 => return Err("the hash map is of a newer version than this program reads".into()),
                    Some(m) if m == VERSION.0 => {}
                    _ => older = true,
                }
                continue;
            }
            if entries.len() >= MAX_ENTRIES {
                return Err(format!("more than {MAX_ENTRIES} entries"));
            }
            let mut quoted = quoted_strings(value).into_iter();
            if let Some(hash) = quoted.next() {
                entries.insert(name.to_string(), Entry { hash, programs: quoted.collect() });
            }
        }
        // A map of an older version is not used, as the reference does.
        Ok(Cache { entries: if older { BTreeMap::new() } else { entries } })
    }

    /// The glyphs, among those of `hashes` (name to hash), that an earlier run examined unchanged.
    /// Nothing is left out with `all`.
    pub fn unchanged(&self, hashes: &serde_json::Map<String, serde_json::Value>, all: bool) -> Vec<String> {
        if all {
            return Vec::new();
        }
        self.entries
            .iter()
            .filter(|(name, entry)| {
                entry.programs.iter().any(|p| p == PROGRAM)
                    && hashes.get(name.as_str()).and_then(serde_json::Value::as_str) == Some(entry.hash.as_str())
            })
            .map(|(name, _)| name.clone())
            .collect()
    }

    /// Notes that this run examined `glyph` as it is now, with `hash`.
    pub fn record(&mut self, glyph: &str, hash: &str) {
        match self.entries.get_mut(glyph) {
            Some(entry) if entry.hash == hash => {
                if !entry.programs.iter().any(|p| p == PROGRAM) {
                    entry.programs.push(PROGRAM.to_string());
                }
            }
            _ => {
                self.entries.insert(glyph.to_string(), Entry { hash: hash.to_string(), programs: vec![PROGRAM.to_string()] });
            }
        }
    }

    /// The file's text. An entry whose names hold a quote or a line break cannot be written in
    /// the format and is left out.
    fn text(&self) -> String {
        let plain = |s: &str| !s.contains(['\'', '\n', '\r']);
        let mut lines: Vec<(String, String)> = vec![(VERSION_KEY.to_string(), format!("'{VERSION_KEY}': ({}, {}),", VERSION.0, VERSION.1))];
        for (name, entry) in &self.entries {
            if !plain(name) || !plain(&entry.hash) || !entry.programs.iter().all(|p| plain(p)) {
                continue;
            }
            let programs: Vec<String> = entry.programs.iter().map(|p| format!("'{p}'")).collect();
            lines.push((name.clone(), format!("'{name}': ['{}', [{}]],", entry.hash, programs.join(", "))));
        }
        lines.sort();
        let mut text = String::from("{\n");
        for (_, line) in lines {
            text.push_str(&line);
            text.push('\n');
        }
        text.push_str("}\n");
        text
    }

    /// Writes the map into the UFO `ufo`.
    pub fn write(&self, ufo: &Path) -> Result<(), Failure> {
        let file = path(ufo);
        if let Some(dir) = file.parent() {
            glyphcraft_engine::format::output::create_dir_all(dir).map_err(|e| Failure::Failed(format!("cannot create {}: {e}", dir.display())))?;
        }
        glyphcraft_engine::format::write_atomic(&file, self.text().as_bytes()).map_err(|e| Failure::Failed(e.to_string()))
    }
}

/// The text between each pair of single quotes in `text`, in order.
fn quoted_strings(text: &str) -> Vec<String> {
    text.split('\'').skip(1).step_by(2).map(str::to_string).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_file_round_trips_and_keeps_other_programs() {
        let text =
            "{\n'A': ['w500l00', ['checkoutlinesufo', 'autohint']],\n'B': ['xyz', ['glyphcraft check outlines']],\n'hashMapVersion': (1, 0),\n}\n";
        let cache = Cache::parse(text).unwrap();
        let hashes = json!({"A": "w500l00", "B": "xyz", "C": "q"});
        let hashes = hashes.as_object().unwrap();
        assert_eq!(cache.unchanged(hashes, false), ["B"], "A was examined by other programs only");
        assert!(cache.unchanged(hashes, true).is_empty(), "--all leaves nothing out");
        assert_eq!(cache.text(), text);
    }

    #[test]
    fn a_changed_hash_is_examined_again_and_a_newer_map_is_refused() {
        let mut cache = Cache::parse("{\n'B': ['old', ['glyphcraft check outlines']],\n}\n").unwrap();
        let hashes = json!({"B": "new"});
        assert!(cache.unchanged(hashes.as_object().unwrap(), false).is_empty());
        cache.record("B", "new");
        cache.record("A", "a");
        assert_eq!(cache.unchanged(json!({"A": "a", "B": "new"}).as_object().unwrap(), false), ["A", "B"]);
        assert!(Cache::parse("{\n'hashMapVersion': (2, 0),\n}\n").is_err());
        assert!(Cache::parse("{\n'hashMapVersion': (0, 9),\n'A': ['h', ['glyphcraft check outlines']],\n}\n").unwrap().entries.is_empty());
    }
}
