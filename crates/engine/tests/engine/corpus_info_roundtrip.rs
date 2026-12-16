//! M7 plan § 5, "Field round trip": for every corpus `.glyphs` and `.glyphspackage` source,
//! `font.info.get` at each scope followed by `font.info.set` with the same values leaves the
//! font as it was, so it saves to the same text as the source's plain round trip. Ignored by
//! default; run it with `cargo test -p glyphcraft-engine --test engine corpus_info_roundtrip --
//! --ignored` after `cargo xtask corpus --fetch` (`GLYPHCRAFT_CORPUS` names another folder).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};

use glyphcraft_engine::Session;
use glyphcraft_engine::model::Font;
use serde_json::{Map, Value, json};

fn corpus() -> PathBuf {
    std::env::var_os("GLYPHCRAFT_CORPUS").map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus"), PathBuf::from)
}

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.file_name().is_some_and(|n| n == ".git" || n == "GlyphsFileFormatv2.glyphs") {
            continue;
        }
        let ext = p.extension().and_then(|x| x.to_str());
        if (p.is_file() && ext == Some("glyphs")) || (p.is_dir() && ext == Some("glyphspackage")) {
            out.push(p);
        } else if p.is_dir() {
            sources(&p, out);
        }
    }
}

fn read(path: &Path) -> Option<Font> {
    if path.is_dir() {
        let mut files = glyphcraft_io_glyphs::Files::new();
        collect(path, path, &mut files);
        glyphcraft_io_glyphs::read_package(&files).ok()
    } else {
        glyphcraft_io_glyphs::read(&std::fs::read_to_string(path).ok()?).ok()
    }
}

fn collect(root: &Path, dir: &Path, files: &mut glyphcraft_io_glyphs::Files) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect(root, &p, files);
        } else if let (Ok(rel), Ok(bytes)) = (p.strip_prefix(root), std::fs::read(&p)) {
            files.insert(rel.to_string_lossy().replace('\\', "/"), bytes);
        }
    }
}

fn write(font: &Font, package: bool) -> String {
    if package {
        let files = glyphcraft_io_glyphs::write_package(font).unwrap();
        files.iter().map(|(name, bytes)| format!("== {name}\n{}", String::from_utf8_lossy(bytes))).collect()
    } else {
        glyphcraft_io_glyphs::write(font).unwrap()
    }
}

/// The values `font.info.set` takes, from what `font.info.get` returned at one target.
fn settable(scope: &str, got: &Value) -> Map<String, Value> {
    let builtin: &[&str] = match scope {
        "font" => &["familyName", "unitsPerEm", "versionMajor", "versionMinor", "date"],
        "master" => &["name"],
        _ => &["name", "weightClass", "widthClass"],
    };
    let mut values = Map::new();
    for key in builtin {
        if let Some(v) = got.get(*key).filter(|v| !v.is_null()) {
            values.insert((*key).to_string(), v.clone());
        }
    }
    for field in got["fields"].as_array().into_iter().flatten() {
        if let (Some(key), Some(v)) = (field["key"].as_str(), field.get("value")) {
            values.insert(key.to_string(), v.clone());
        }
    }
    values
}

#[test]
#[ignore = "needs the corpus: cargo xtask corpus --fetch"]
fn info_get_then_set_changes_nothing_in_every_corpus_source() {
    let mut all = Vec::new();
    sources(&corpus(), &mut all);
    assert!(!all.is_empty(), "no corpus sources: run cargo xtask corpus --fetch");
    let (mut checked, mut failures) = (0, Vec::new());
    for path in &all {
        let Some(font) = read(path) else { continue };
        let package = path.is_dir();
        let plain = write(&font, package);
        let mut s = Session::new();
        s.add_document(font, None).unwrap();
        let scopes: Vec<(&str, usize)> = {
            let f = s.font().unwrap();
            std::iter::once(("font", 0))
                .chain((0..f.masters.len()).map(|i| ("master", i)))
                .chain((0..f.instances.len()).map(|i| ("instance", i)))
                .collect()
        };
        let mut refused = Vec::new();
        for (scope, i) in scopes {
            let got = match s.execute("font.info.get", &json!({"scope": scope, "target": i})) {
                Ok(v) => v,
                Err(e) => {
                    refused.push(format!("get {scope} {i}: {e}"));
                    continue;
                }
            };
            let values = settable(scope, &got);
            if values.is_empty() {
                continue;
            }
            if let Err(e) = s.execute("font.info.set", &json!({"scope": scope, "targets": [i], "values": values})) {
                refused.push(format!("set {scope} {i}: {e}"));
            }
        }
        checked += 1;
        let after = write(s.font().unwrap(), package);
        if after != plain || !refused.is_empty() {
            let line = after.lines().zip(plain.lines()).position(|(a, b)| a != b).map_or(0, |n| n + 1);
            failures.push(format!("{}: differs at line {line}; {}", path.display(), refused.join("; ")));
        }
    }
    assert!(checked >= 20, "only {checked} sources read");
    assert!(failures.is_empty(), "{} of {checked} sources changed:\n{}", failures.len(), failures.join("\n"));
}
