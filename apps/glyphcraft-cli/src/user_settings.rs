//! The settings folder of the headless hosts (`run`, `mcp --headless`): the same settings, glyph data and groups as
//! the window's ([`glyphcraft_engine::settings_file`]). `--settings-dir DIR` names the folder, else
//! `GLYPHCRAFT_SETTINGS_DIR`, else the app's; an empty name keeps the settings in memory. Changed settings are written
//! after each command, and never in a dry run. Problems are warnings: the settings never stop a run.

use std::ffi::OsStr;

use glyphcraft_engine::Session;
use glyphcraft_engine::format::output;
use glyphcraft_engine::settings_file::{Place, SettingsFolder};
use glyphcraft_mcp::{Backend, Headless};
use serde_json::Value;

use crate::io;

/// Opens the settings folder `given` names, or the default one, and reads it into `session`.
pub fn open(session: &mut Session, given: Option<&str>) -> SettingsFolder {
    let mut folder = SettingsFolder::new(Place::locate(given.map(OsStr::new)));
    if output::dry_run() {
        folder = folder.without_writes();
    }
    for problem in folder.load(session) {
        io::warn(&format!("settings: {problem}"));
    }
    folder
}

/// Writes the session's settings when they changed.
pub fn save(folder: &mut SettingsFolder, session: &Session) {
    folder.take(session);
    if let Some(problem) = folder.flush() {
        io::warn(&format!("settings: {problem}"));
    }
}

/// A headless MCP session that keeps its settings in the settings folder.
pub struct KeptSettings {
    session: Headless,
    folder: SettingsFolder,
}

impl KeptSettings {
    /// `session` with the settings of the folder `given` names, or the default one.
    pub fn new(mut session: Headless, given: Option<&str>) -> KeptSettings {
        let folder = open(&mut session.0, given);
        KeptSettings { session, folder }
    }
}

impl Backend for KeptSettings {
    fn execute(&mut self, command: &str, params: &Value) -> Result<Value, String> {
        let result = self.session.execute(command, params);
        save(&mut self.folder, &self.session.0);
        result
    }

    fn commands(&mut self, pattern: Option<&str>) -> Result<Value, String> {
        self.session.commands(pattern)
    }

    fn inspect(&mut self) -> Result<Value, String> {
        self.session.inspect()
    }

    fn events(&mut self, since: u64) -> Result<Value, String> {
        self.session.events(since)
    }

    fn record_error(&mut self, message: &str) {
        self.session.record_error(message);
    }

    fn describe(&self) -> String {
        self.session.describe()
    }
}
