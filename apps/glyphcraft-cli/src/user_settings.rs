//! The settings folder of the headless hosts (`run`, `mcp --headless`, `control`): the same settings, glyph data and
//! groups as the window's ([`glyphcraft_engine::settings_file`]). `--settings-dir DIR` names the folder, else
//! `GLYPHCRAFT_SETTINGS_DIR`, else the app's; an empty name keeps the settings in memory. Changed settings are written
//! after each command, and never in a dry run. Problems are warnings: the settings never stop a run.
//!
//! [`KeptSettings`] is the session of `mcp --headless` and `control`, with the services of [`glyphcraft_host`] beside it.

use std::ffi::OsStr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use glyphcraft_engine::Session;
use glyphcraft_engine::events::ListQuery;
use glyphcraft_engine::format::output;
use glyphcraft_engine::settings_file::{Place, SettingsFolder, system_info_dir};
use glyphcraft_host::Scope;
use glyphcraft_host::services::{Host, Notice, Options};
use glyphcraft_mcp::{Backend, Headless, Wake};
use serde_json::Value;

use crate::io;

/// Opens the settings folder `given` names, or the default one, and reads it into `session`.
pub fn open(session: &mut Session, given: Option<&str>) -> SettingsFolder {
    let mut folder = SettingsFolder::new(Place::locate(given.map(OsStr::new))).with_system_info(system_info_dir());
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

/// A headless session with the services of [`glyphcraft_host`] beside it.
pub struct KeptSettings {
    session: Headless,
    host: Host,
    /// The start of the run, whose clock times the services.
    start: Instant,
    /// The server calls [`Backend::idle`]; otherwise the services run after each request.
    timed: bool,
    /// What the server gave to wake it.
    wake: Arc<Mutex<Option<Wake>>>,
}

impl KeptSettings {
    /// `session` for a server that only answers requests: the settings of the folder `given` names, or the default one,
    /// and with `recovery` copies of its unsaved documents, made after a request.
    pub fn new(session: Headless, given: Option<&str>, recovery: bool) -> KeptSettings {
        Self::open(session, Options { recovery, ..options(given) }, false)
    }

    /// `session` for the control channel, whose server gives it time between the requests: also the extension folders,
    /// and External Preview to `preview` while its setting is on.
    pub fn timed(session: Headless, given: Option<&str>, recovery: bool, preview: Option<Scope>) -> KeptSettings {
        Self::open(session, Options { recovery, extensions: true, external_preview: preview, ..options(given) }, true)
    }

    fn open(mut session: Headless, options: Options, timed: bool) -> KeptSettings {
        let wake: Arc<Mutex<Option<Wake>>> = Arc::default();
        let slot = Arc::clone(&wake);
        let call = move || {
            let given = slot.lock().unwrap_or_else(PoisonError::into_inner).clone();
            if let Some(given) = given {
                given();
            }
        };
        let (host, notices) = Host::open(&mut session.0, &options, Arc::new(call));
        notices.iter().for_each(say);
        KeptSettings { session, host, start: Instant::now(), timed, wake }
    }

    /// Runs the services once; how long until they need it again.
    fn tick(&mut self) -> Option<Duration> {
        let tick = self.host.tick(&mut self.session.0, self.start.elapsed().as_secs_f64(), true);
        tick.notices.iter().for_each(say);
        tick.next
    }

    /// Runs `request`, then writes the settings it changed and, without a server that gives time, runs the services.
    fn after<T>(&mut self, request: impl FnOnce(&mut Headless) -> T) -> T {
        let result = request(&mut self.session);
        if let Some(problem) = self.host.flush(&self.session.0) {
            say(&problem);
        }
        if !self.timed {
            self.tick();
        }
        result
    }
}

fn options(given: Option<&str>) -> Options {
    Options { settings_dir: given.map(Into::into), dry_run: output::dry_run(), ..Options::default() }
}

/// Tells the person at the terminal.
fn say(notice: &Notice) {
    match notice {
        Notice::Settings(problem) => io::warn(&format!("settings: {problem}")),
        Notice::Recovery(problem) => io::warn(&format!("recovery: unsaved work has no copy: {problem}")),
        Notice::Copies(problem) => io::warn(&format!("recovery: the folder of copies could not be put in order: {problem}")),
        Notice::Extensions(problem) => io::warn(&format!("extensions: {problem}")),
        Notice::ChangedOnDisk { title, .. } => io::warn(&format!("{title}: another program changed its file (file.reviewExternalChanges)")),
        Notice::ChangedUnreadable { title, problem, .. } => {
            io::warn(&format!("{title}: another program changed its file, which cannot be read: {problem}"));
        }
        Notice::PreviewAddress(address) => io::note(&format!("External Preview at {address}")),
        Notice::PreviewProblem(problem) => io::warn(&format!("External Preview: {problem}")),
        Notice::DeviceAsks(device) => io::note(&format!("External Preview: {device} asks to see the font (sharing.answerDevice)")),
    }
}

impl Backend for KeptSettings {
    fn execute(&mut self, command: &str, params: &Value) -> Result<Value, String> {
        self.after(|session| session.execute(command, params))
    }

    fn query(&mut self, command: &str, params: &Value) -> Result<Value, String> {
        self.after(|session| session.query(command, params))
    }

    fn commands(&mut self, pattern: Option<&str>) -> Result<Value, String> {
        self.session.commands(pattern)
    }

    fn inspect(&mut self) -> Result<Value, String> {
        self.session.inspect()
    }

    fn describe(&self) -> String {
        self.session.describe()
    }

    fn events(&mut self, query: &ListQuery) -> Result<Value, String> {
        self.session.events(query)
    }

    fn clear_events(&mut self) -> Result<Value, String> {
        self.session.clear_events()
    }

    fn has_edit(&self) -> bool {
        self.session.has_edit()
    }

    fn edit(&mut self, method: &str, params: &Value) -> Result<Value, String> {
        self.after(|session| session.edit(method, params))
    }

    fn interaction(&mut self, method: &str, params: &Value) -> Result<Value, String> {
        self.after(|session| session.interaction(method, params))
    }

    fn folders(&mut self) -> Result<Value, String> {
        self.session.folders()
    }

    fn record_error(&mut self, message: &str) {
        self.session.record_error(message);
    }

    fn idle(&mut self) -> Option<Duration> {
        self.tick()
    }

    fn on_wake(&mut self, wake: Wake) {
        *self.wake.lock().unwrap_or_else(PoisonError::into_inner) = Some(wake);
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
