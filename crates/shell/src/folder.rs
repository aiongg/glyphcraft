//! The folder in which the window keeps what outlives a run: settings, recent fonts, copies of unsaved work, the arrangement.
//! It is the window's own. The one in `glyphcraft_engine::settings_file` belongs to the earlier app, which can still be in
//! use on the same computer: it is read once, when the own folder is made, and never written.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

use glyphcraft_kit::engine::settings_file::{DIR_VARIABLE, settings_dir};

/// The name of the folder, beside the one of the earlier app.
const OWN: &str = if cfg!(any(target_os = "macos", windows)) { "GlyphCraft New" } else { "glyphcraft-new" };
/// What is taken over: the settings with the recent fonts, and the person's own glyph data.
const FILES: &[&str] = &["config.toml", "settings.json"];
const INFO: &str = "Info";
/// The most files of glyph data taken over.
const MAX_INFO: usize = 200;

/// The folder `given` names, else the one of [`DIR_VARIABLE`], else the window's own. `None` when one of them is empty: then
/// nothing is read or written.
pub fn find(given: Option<OsString>) -> Option<PathBuf> {
    if let Some(named) = given.or_else(|| std::env::var_os(DIR_VARIABLE)) {
        return if named.is_empty() { None } else { std::path::absolute(named).ok() };
    }
    let earlier = settings_dir()?;
    let own = earlier.with_file_name(OWN);
    if !own.exists()
        && let Err(e) = take_over(&earlier, &own)
    {
        log::warn!("the settings of the earlier app are not taken over: {e}");
    }
    Some(own)
}

/// Makes the folder `own` with a copy of the settings in `earlier`. It appears whole or not at all.
fn take_over(earlier: &Path, own: &Path) -> io::Result<()> {
    let making = own.with_extension(format!("{}.making", std::process::id()));
    std::fs::create_dir_all(&making)?;
    for name in FILES {
        copy(&earlier.join(name), &making.join(name))?;
    }
    if let Ok(entries) = std::fs::read_dir(earlier.join(INFO)) {
        std::fs::create_dir_all(making.join(INFO))?;
        for entry in entries.flatten().take(MAX_INFO) {
            copy(&entry.path(), &making.join(INFO).join(entry.file_name()))?;
        }
    }
    std::fs::rename(making, own)
}

/// Copies a file if it is there.
fn copy(from: &Path, to: &Path) -> io::Result<()> {
    if from.is_file() { std::fs::copy(from, to).map(|_| ()) } else { Ok(()) }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_earlier_settings_are_copied_and_stay_as_they_are() {
        let root = std::env::temp_dir().join(format!("glyphcraft-folder-{}", std::process::id()));
        let (earlier, own) = (root.join("earlier"), root.join("own"));
        std::fs::create_dir_all(earlier.join("Recovery")).unwrap();
        std::fs::write(earlier.join("config.toml"), "a = 1").unwrap();
        std::fs::write(earlier.join("Recovery").join("copy"), "work").unwrap();
        take_over(&earlier, &own).unwrap();
        std::fs::write(own.join("config.toml"), "a = 2").unwrap();
        assert_eq!(std::fs::read_to_string(earlier.join("config.toml")).unwrap(), "a = 1");
        assert!(!own.join("Recovery").exists(), "the copies of unsaved work belong to the earlier app");
        std::fs::remove_dir_all(root).unwrap();
    }
}
