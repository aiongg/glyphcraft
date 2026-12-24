//! The user's files in GlyphCraft's settings folder: the settings store and custom glyph data
//! ([`glyphcraft_engine::settings_file`], shared with the headless hosts) and the window's layout. [`UserFiles`] is the
//! window's `UserStore`: it reads them when the window opens and writes the settings and the layout whenever they
//! change.
//!
//! The folder also holds `ui.json` (the window's layout, [`layout_file`](crate::layout_file)) and `window.json` (the
//! window's size and place, which `glyphcraft_ui::run` keeps). A missing file means the defaults; one that cannot be
//! read is reported and kept. Nothing here may stop the app.

use std::time::Duration;

use glyphcraft_engine::Session;
pub use glyphcraft_engine::settings_file::settings_dir;
use glyphcraft_engine::settings_file::{Place, SettingsFolder, system_info_dir};
use serde_json::Value;

use crate::layout_file::LayoutFile;

/// The settings folder's files, open once the window has asked for them.
pub struct UserFiles {
    folder: SettingsFolder,
    layout: LayoutFile,
}

impl UserFiles {
    /// The files of the settings folder; nothing is read until the window asks.
    pub fn in_settings_folder() -> UserFiles {
        UserFiles { folder: SettingsFolder::new(Place::locate(None)).with_system_info(system_info_dir()), layout: LayoutFile::default() }
    }
}

impl glyphcraft_ui::app::user_store::UserStore for UserFiles {
    fn load(&mut self, session: &mut Session) -> Vec<String> {
        self.folder.load(session)
    }

    fn load_layout(&mut self) -> (Option<Value>, Vec<String>) {
        let (file, layout, problems) = LayoutFile::open(self.folder.place().dir());
        self.layout = file;
        (layout, problems)
    }

    fn save_if_changed(&mut self, session: &Session) -> Option<String> {
        self.folder.take(session);
        None
    }

    fn keep_layout(&mut self, layout: Value) {
        self.layout.take(layout);
    }

    fn tick(&mut self) -> (Option<String>, Option<Duration>) {
        let (settings, settings_due) = self.folder.tick();
        let (layout, layout_due) = self.layout.tick();
        (both(settings, layout), [settings_due, layout_due].into_iter().flatten().min())
    }

    fn flush(&mut self) -> Option<String> {
        let settings = self.folder.flush();
        let layout = self.layout.flush();
        both(settings, layout)
    }
}

/// Both messages in one: each is given only once.
fn both(one: Option<String>, other: Option<String>) -> Option<String> {
    one.into_iter().chain(other).reduce(|one, other| format!("{one}; {other}"))
}

impl Drop for UserFiles {
    fn drop(&mut self) {
        // The window writes everything as it closes; this is for an app that ends another way. Nobody is left to tell.
        let _ = glyphcraft_ui::app::user_store::UserStore::flush(self);
    }
}

/// An empty settings folder for the test `tag`.
#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub fn test_folder(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-user-files-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("Info")).unwrap();
    dir
}
