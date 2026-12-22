//! The settings folder of the headless hosts (`run`, `mcp --headless`): the same settings, glyph data and groups as
//! the window's ([`glyphcraft_engine::settings_file`]). `--settings-dir DIR` names the folder, else
//! `GLYPHCRAFT_SETTINGS_DIR`, else the app's; an empty name keeps the settings in memory. Changed settings are written
//! after each command, and never in a dry run. Problems are warnings: the settings never stop a run.

use std::ffi::OsStr;
use std::time::Instant;

use glyphcraft_engine::Session;
use glyphcraft_engine::events::ListQuery;
use glyphcraft_engine::format::output;
use glyphcraft_engine::recovery::{self, Copies};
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
    /// Set with `--recovery`: the start of the run, whose clock times the copies.
    copies: Option<Instant>,
}

impl KeptSettings {
    /// `session` with the settings of the folder `given` names, or the default one. With `recovery` it also keeps copies
    /// of its unsaved documents ([`glyphcraft_engine::recovery`]); never in a dry run.
    pub fn new(mut session: Headless, given: Option<&str>, recovery: bool) -> KeptSettings {
        let folder = open(&mut session.0, given);
        let own = recovery::settings_dir_is_own(given.map(OsStr::new));
        if !output::dry_run() {
            let kept = recovery::folder(folder.place().dir(), own, |name| std::env::var_os(name));
            session.0.set_versions_dir(kept.as_deref().and_then(glyphcraft_engine::versions::folder_beside));
        }
        let host = if recovery && !output::dry_run() { Copies::open(folder.place().dir(), own) } else { None };
        let copies = host.map(|host| {
            // The reports of panics go beside the copies, and an earlier run's are offered by app.crashReportOnNextLaunch.
            let reports = glyphcraft_engine::crash_reports::folder(folder.place().dir(), own, |name| std::env::var_os(name));
            session.0.crash_start(reports);
            session.0.recovery_start(Some(Box::new(host)));
            Instant::now()
        });
        KeptSettings { session, folder, copies }
    }

    /// After a request that may have changed something: writes changed settings and, when due, the recovery copies.
    fn keep(&mut self) {
        save(&mut self.folder, &self.session.0);
        if let Some(start) = self.copies {
            let tick = self.session.0.recovery_tick(start.elapsed().as_secs_f64(), false);
            if let Some(problem) = tick.failure {
                io::warn(&format!("recovery: {problem}"));
            }
        }
    }
}

impl Backend for KeptSettings {
    fn execute(&mut self, command: &str, params: &Value) -> Result<Value, String> {
        let result = self.session.execute(command, params);
        self.keep();
        result
    }

    fn query(&mut self, command: &str, params: &Value) -> Result<Value, String> {
        self.session.query(command, params)
    }

    fn commands(&mut self, pattern: Option<&str>) -> Result<Value, String> {
        self.session.commands(pattern)
    }

    fn inspect(&mut self) -> Result<Value, String> {
        self.session.inspect()
    }

    fn events(&mut self, query: &ListQuery) -> Result<Value, String> {
        self.session.events(query)
    }

    fn record_error(&mut self, message: &str) {
        self.session.record_error(message);
    }

    fn describe(&self) -> String {
        self.session.describe()
    }

    // Each method of the headless session is forwarded: a default of the trait answers for a running app.
    fn clear_events(&mut self) -> Result<Value, String> {
        self.session.clear_events()
    }

    fn has_edit(&self) -> bool {
        self.session.has_edit()
    }

    fn edit(&mut self, method: &str, params: &Value) -> Result<Value, String> {
        let result = self.session.edit(method, params);
        self.keep();
        result
    }

    fn interaction(&mut self, method: &str, params: &Value) -> Result<Value, String> {
        let result = self.session.interaction(method, params);
        self.keep();
        result
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_kept_session_answers_everything_a_headless_one_does() {
        // An empty folder name keeps the settings in memory.
        let mut kept = KeptSettings::new(Headless::with_document(), Some(""), false);
        assert!(kept.has_edit(), "the pointer tools run in this process");
        assert_eq!(kept.edit("edit.tool.select", &json!({"tool": "rectangle"})).unwrap()["tool"], "rectangle");
        kept.execute("glyph.newGlyph", &json!({"name": "A.alt"})).unwrap();
        assert!(kept.query("glyph.newGlyph", &json!({"name": "B.alt"})).is_err(), "a command is no query");
        assert_eq!(kept.interaction("interaction.state", &json!({})).unwrap()["running"], false);
        assert!(kept.clear_events().unwrap()["cleared"].as_u64().unwrap() >= 1);
    }
}
