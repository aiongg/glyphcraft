//! Every file of the engine and the window that opens files past [`super::open`] and its like, or writes them past
//! [`glyphcraft_format::output`], with the reason.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};

const OWN: &str = "one of the app's own folders";
const CHECKED: &str = "asks check_read for each file itself, to say more than an I/O error can";
const STAGED: &str = "temporary files beside a target that passed check_write, and moving them there";

/// The files, by path below `crates`.
const LISTED: &[(&str, &str)] = &[
    ("engine/src/assets.rs", CHECKED),
    ("engine/src/cmd/compile.rs", STAGED),
    ("engine/src/cmd/convert_file.rs", STAGED),
    ("engine/src/cmd/features_compile.rs", CHECKED),
    ("engine/src/cmd/file_io.rs", STAGED),
    ("engine/src/cmd/instance/source.rs", STAGED),
    ("engine/src/cmd/script.rs", "the browser's write, which has no folders"),
    ("engine/src/cmd/test_install.rs", "the fonts folder of the computer; a request needs the person's setting for it"),
    ("engine/src/extensions.rs", OWN),
    ("engine/src/external_autohint.rs", "a scratch folder of its own, which no request reaches"),
    ("engine/src/glyph_data.rs", CHECKED),
    ("engine/src/image_carry.rs", "compares what a write that passed check_write replaces"),
    ("engine/src/io.rs", "stamps, and what stands where a save goes"),
    ("engine/src/macros.rs", OWN),
    ("engine/src/recovery/copies.rs", OWN),
    ("engine/src/recovery/store.rs", OWN),
    ("engine/src/settings_file.rs", OWN),
    ("engine/src/versions.rs", OWN),
];

const OPENS: &[&str] = &[
    "fs::read(",
    "fs::read_to_string(",
    "fs::read_dir(",
    "fs::write(",
    "fs::copy(",
    "fs::rename(",
    "fs::create_dir",
    "fs::remove_",
    "File::open(",
    "File::create",
    "OpenOptions::new(",
    "craft_atomic::",
];

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() {
            if name != "tests" {
                sources(&path, out);
            }
        } else if name.ends_with(".rs") && !["tests.rs", "test.rs", "testing.rs"].iter().any(|end| name.ends_with(end)) && !name.contains("fixtures")
        {
            out.push(path);
        }
    }
}

/// The lines before the file's test module, without comments.
fn shipped(text: &str) -> Vec<&str> {
    let lines: Vec<&str> = text.lines().collect();
    let begins = |at: usize| {
        let after = lines.iter().skip(at + 1).take(3);
        lines[at].trim() == "#[cfg(test)]" && after.into_iter().any(|line| line.contains("mod ") && line.ends_with('{'))
    };
    let end = (0..lines.len()).find(|at| begins(*at)).unwrap_or(lines.len());
    lines[..end].iter().copied().filter(|line| !line.trim_start().starts_with("//")).collect()
}

/// Whether `line` calls `open`, and not something whose name ends the same way.
fn calls(line: &str, open: &str) -> bool {
    let whole = |at: usize| !line[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_');
    line.match_indices(open).any(|(at, _)| whole(at))
}

#[test]
fn files_are_opened_where_the_roots_are_asked() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    for dir in ["engine/src", "ui/src"] {
        sources(&crates.join(dir), &mut files);
    }
    let mut found = Vec::new();
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        let name = file.strip_prefix(crates).unwrap().to_string_lossy().replace('\\', "/");
        let opens = shipped(&text).iter().any(|line| OPENS.iter().any(|open| calls(line, open)));
        if opens && !name.ends_with("file_access/opens.rs") {
            found.push(name);
        }
    }
    let new: Vec<&String> = found.iter().filter(|name| LISTED.iter().all(|(listed, _)| listed != name)).collect();
    assert!(new.is_empty(), "open files through `file_access`, or write them through `format::output`: {new:?}");
    for (listed, reason) in LISTED {
        assert!(found.iter().any(|name| name == listed), "{listed} opens nothing any more ({reason}): take it off the list");
    }
}
