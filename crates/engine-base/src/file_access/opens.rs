//! Every file of the engine and the catalogs that opens files past [`super::open`] and its like, or writes them past
//! [`glyphcraft_format::output`], with the reason.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};

const OWN: &str = "one of the app's own folders";
const CHECKED: &str = "asks check_read for each file itself, to say more than an I/O error can";
const STAGED: &str = "temporary files beside a target that passed check_write";

/// The files, by path below `crates`, with the lines that open something. Look at a new one before you count it.
const LISTED: &[(&str, usize, &str)] = &[
    ("engine-core/src/crash.rs", 7, OWN),
    ("engine-automation/src/cmd/script.rs", 1, "the browser's write, which has no folders"),
    ("engine-automation/src/extensions.rs", 1, OWN),
    ("engine-base/src/assets.rs", 2, CHECKED),
    ("engine-base/src/cmd/compile.rs", 4, STAGED),
    ("engine-base/src/cmd/features_compile.rs", 1, CHECKED),
    ("engine-base/src/cmd/file_io.rs", 5, STAGED),
    ("engine-base/src/extensions.rs", 1, OWN),
    ("engine-base/src/external_autohint.rs", 4, "a scratch folder of its own, which no request reaches"),
    (
        "engine-base/src/folder_save.rs",
        2,
        "compares the designspace of a save with the one there, and looks whether a layer folder it emptied can go; the save's target passed check_write",
    ),
    ("engine-base/src/glyph_data.rs", 2, CHECKED),
    ("engine-base/src/image_carry.rs", 1, "compares what a write that passed check_write replaces"),
    ("engine-base/src/io.rs", 3, "stamps, the start of a source that is stamped, and whether the folder a save goes to is empty"),
    ("engine-base/src/macros.rs", 1, OWN),
    (
        "engine-base/src/own_pictures.rs",
        3,
        "the app's own folder for pictures; elsewhere the folder for new pictures whose places passed check_write, and those just written when one fails",
    ),
    ("engine-base/src/versions.rs", 1, OWN),
    ("engine-drawing/src/compare_fonts.rs", 2, "the fonts folders of the computer, which no parameter names; a reply tells nothing of the files"),
    ("engine-export/src/cmd/file_io.rs", 2, STAGED),
    ("engine-export/src/cmd/installed_elsewhere.rs", 2, "the names of installed fonts; a request needs the person's setting for Test Install"),
    ("engine-export/src/cmd/instance/source.rs", 3, STAGED),
    ("engine-export/src/cmd/test_install.rs", 10, "the fonts folder of the computer; a request needs the person's setting for it"),
    ("engine-fonttools/src/cmd/convert_file.rs", 8, STAGED),
    ("engine-fonttools/src/cmd/dump.rs", 4, STAGED),
    ("engine-layers/src/cmd/links.rs", 1, "the folder it made for copies, when it is empty again because one failed"),
    ("engine-spacing/src/versions.rs", 5, OWN),
    (
        "engine/src/cmd/file.rs",
        3,
        "removes a finished picture of the save before, whose place passed check_write, and lists the fonts beside the file that may name it",
    ),
    ("engine/src/cmd/test_install.rs", 1, "the fonts folder of the computer; a request needs the person's setting for it"),
    ("engine/src/extensions.rs", 2, OWN),
    ("engine/src/io/new_ufos.rs", 1, "the names of the designspaces beside a save's file and UFOs, so that it replaces no UFO of theirs"),
    ("engine/src/recovery/copies.rs", 2, OWN),
    ("engine/src/recovery/pictures.rs", 3, OWN),
    ("engine/src/recovery/store.rs", 17, OWN),
    ("engine/src/settings_file.rs", 4, OWN),
    ("i18n/src/tongue.rs", 1, "a catalog named on the command line, which no request reaches"),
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
    "fs::hard_link(",
    "fs::set_permissions(",
    "symlink(",
    "symlink_file(",
    "File::open(",
    "File::create",
    "File::options(",
    "OpenOptions::new(",
    "Command::new(",
    "craft_atomic::",
    "glyphcraft_format::stage(",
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

/// The lines without comments and without the modules for tests. One ends at a brace indented as its attribute is, with
/// nothing right behind it: the text of a sample file can hold such a brace too.
fn shipped(text: &str) -> Vec<&str> {
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    let mut at = 0;
    while at < lines.len() {
        let line = lines[at];
        let for_tests = ["#[cfg(test)", "#[cfg(all(test"].iter().any(|start| line.trim_start().starts_with(start));
        let module = (at + 1..lines.len().min(at + 5)).find(|next| lines[*next].contains("mod ") && lines[*next].ends_with('{'));
        if let Some(module) = module.filter(|_| for_tests) {
            let end = format!("{}}}", line.strip_suffix(line.trim_start()).unwrap_or_default());
            let ends = |last: usize| lines[last] == end && lines.get(last + 1).is_none_or(|next| matches!(next.trim(), "" | "}"));
            at = (module..lines.len()).find(|last| ends(*last)).unwrap_or(lines.len());
        } else if !line.trim_start().starts_with("//") {
            out.push(line);
        }
        at += 1;
    }
    out
}

/// Whether `line` calls `open`, and not something whose name ends the same way.
fn calls(line: &str, open: &str) -> bool {
    let whole = |at: usize| line.get(..at).is_some_and(|before| !before.ends_with(|c: char| c.is_alphanumeric() || c == '_'));
    line.match_indices(open).any(|(at, _)| whole(at))
}

#[test]
fn files_are_opened_where_the_roots_are_asked() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    for folder in std::fs::read_dir(crates).unwrap() {
        let name = folder.unwrap().file_name().to_string_lossy().into_owned();
        if name == "engine" || name.starts_with("engine-") || name == "i18n" {
            sources(&crates.join(name).join("src"), &mut files);
        }
    }
    let mut found = Vec::new();
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        let name = file.strip_prefix(crates).unwrap().to_string_lossy().replace('\\', "/");
        let opens = shipped(&text).iter().filter(|line| OPENS.iter().any(|open| calls(line, open))).count();
        if opens > 0 && !name.ends_with("file_access/opens.rs") {
            found.push((name, opens));
        }
    }
    let listed = |name: &str| LISTED.iter().find(|(listed, ..)| *listed == name).map_or(0, |(_, opens, _)| *opens);
    let other: Vec<_> = found.iter().filter(|(name, opens)| listed(name) != *opens).collect();
    assert!(
        other.is_empty(),
        "open files through `file_access`, or write them through `format::output`; these open more or less than listed: {other:?}"
    );
    for (listed, _, reason) in LISTED {
        assert!(found.iter().any(|(name, _)| name == listed), "{listed} opens nothing any more ({reason}): take it off the list");
    }
}
