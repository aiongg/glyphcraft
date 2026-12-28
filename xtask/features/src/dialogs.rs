//! What a dialog is built from (docs/window.md › A window or a dialog): a file of `crates/dialogs` holds content and what
//! happens, and puts it together from the blocks of `crates/widgets`. It draws nothing itself and has no color and no size of
//! its own.

use std::path::Path;

const FOLDER: &str = "crates/dialogs/src";

/// What only a block or the frame uses, and what a dialog uses instead.
const DRAWS: &[(&str, &str)] = &[
    (".painter(", "a painter: use a block of crates/widgets"),
    ("Painter", "a painter: use a block of crates/widgets"),
    ("allocate_exact_size", "allocate_exact_size: use a block of crates/widgets"),
    ("Color32::from_", "a color from numbers: use `Look`"),
];
const SIZES: &[&str] = &[": f32 =", ": [f32;", ": Vec2 =", ": egui::Vec2 ="];

/// The files that are not built from blocks yet. One that is leaves the list; none is added.
const NOT_CONVERTED: &[&str] = &[
    "app/about.rs",
    "app/version.rs",
    "files/drawings.rs",
    "files/languages.rs",
    "files/versions.rs",
    "glyphs/add.rs",
    "glyphs/already.rs",
    "glyphs/delete.rs",
    "glyphs/filters/list.rs",
    "glyphs/filters/mod.rs",
    "glyphs/glyph_sets.rs",
    "glyphs/missing.rs",
    "glyphs/part.rs",
    "glyphs/paste.rs",
    "glyphs/rename.rs",
    "glyphs/replace.rs",
    "glyphs/same_change/mod.rs",
    "shapes/assign.rs",
    "shapes/at_export.rs",
    "shapes/filter/mod.rs",
    "shapes/reorder.rs",
    "shapes/size.rs",
    "spacing/auto_kern/mod.rs",
    "spacing/auto_space.rs",
    "spacing/clean_up.rs",
    "spacing/groups/mod.rs",
    "spacing/groups/panes.rs",
    "spacing/merge.rs",
    "spacing/other_form/mod.rs",
    "spacing/pairs.rs",
    "spacing/preview.rs",
    "spacing/sample_text.rs",
    "spacing/scale.rs",
    "spacing/suggest.rs",
    "spacing/there.rs",
];

/// What `line` has that a dialog doesn't.
fn found(line: &str) -> Option<&'static str> {
    let line = line.trim_start();
    if line.starts_with("//") {
        return None;
    }
    if line.contains("const ") && SIZES.iter().any(|size| line.contains(size)) {
        return Some("a size constant: the sizes are in crates/kit and in the blocks");
    }
    DRAWS.iter().find(|(what, _)| line.contains(what)).map(|(_, why)| *why)
}

fn sources(folder: &Path, files: &mut Vec<std::path::PathBuf>) -> Result<(), String> {
    for entry in std::fs::read_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))? {
        let path = entry.map_err(|e| format!("{}: {e}", folder.display()))?.path();
        if path.is_dir() {
            sources(&path, files)?;
        } else if path.extension().is_some_and(|ending| ending == "rs") {
            files.push(path);
        }
    }
    Ok(())
}

/// What is wrong in the dialogs, one line each.
pub fn check(root: &Path) -> Result<Vec<String>, String> {
    let folder = root.join(FOLDER);
    let mut files = Vec::new();
    sources(&folder, &mut files)?;
    files.sort();
    let mut wrong = Vec::new();
    let mut open: Vec<&str> = NOT_CONVERTED.to_vec();
    for path in files {
        let name = path.strip_prefix(&folder).unwrap_or(&path).to_string_lossy().replace('\\', "/");
        let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let lines: Vec<(usize, &str)> = text.lines().enumerate().filter_map(|(at, line)| Some((at + 1, found(line)?))).collect();
        if NOT_CONVERTED.contains(&name.as_str()) {
            if !lines.is_empty() {
                open.retain(|file| *file != name);
            }
            continue;
        }
        wrong.extend(lines.iter().map(|(at, why)| format!("{FOLDER}/{name}:{at}: {why}")));
    }
    wrong.extend(open.iter().map(|file| format!("{FOLDER}/{file} is converted or gone: take it out of NOT_CONVERTED in xtask/src/dialogs.rs")));
    Ok(wrong)
}
