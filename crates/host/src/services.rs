//! The services a host runs beside its session: [`Host::tick`], once per frame or wake-up.
//!
//! | Service | On with | What a tick does |
//! |---|---|---|
//! | settings folder | always | takes changed settings and writes them once they have been unchanged for a moment |
//! | recovery copies | [`Options::recovery`] | copies unsaved documents on the engine's schedule, and all of them as the focus is lost |
//! | extension folders | [`Options::extensions`] | reads the Modules and Macros folders again on the first tick, as the focus is gained and every [`FOLDER_POLL_MS`] with it |
//! | files changed on disk | [`Options::watch_files`] | as the focus is gained, reports each open document whose file changed, once per state of the file |
//! | External Preview | [`Options::external_preview`] | runs the server while its setting is on ([`crate::external_preview`]) |
//!
//! A tick returns what the person should hear about ([`Notice`]) and how long the host may sleep. [`Host::finish`] ends
//! the run once the person has answered for every document; a host dropped without it leaves its recovery copies for
//! the next start.
//!
//! Rows: `io.watchSourceOnDisk`, `script.menu.mirrorsFolder`, `app.recoverDocuments`, `sharing.*`.
//!
//! A host without a window passes `focused: true` always.

use std::ffi::OsString;
use std::time::Duration;

use glyphcraft_engine::cmd::external_changes::{DiskChange, changed_on_disk};
use glyphcraft_engine::extensions::{self, FOLDER_POLL_MS};
use glyphcraft_engine::recovery::{self, Copies};
use glyphcraft_engine::settings_file::{Place, SettingsFolder, system_info_dir};
use glyphcraft_engine::{Session, crash_reports, versions};
use serde_json::{Value, json};

use crate::Scope;
use crate::external_preview::{ExternalPreview, Tab, Wake};

/// Where the feature code snippets are kept inside the settings folder.
pub const SNIPPETS_FOLDER: &str = "snippets";

/// Which services a host runs. The default is the settings folder alone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// The settings folder in place of the one `GLYPHCRAFT_SETTINGS_DIR` or the platform names; empty keeps the settings
    /// in memory.
    pub settings_dir: Option<OsString>,
    /// Writes no settings, recovery copies, crash reports or earlier versions.
    pub dry_run: bool,
    /// Keeps copies of unsaved documents and local crash reports, and lists those an earlier run left.
    pub recovery: bool,
    /// Uses the snippets, Modules and Macros folders of the settings folder.
    pub extensions: bool,
    /// Lists the extension modules but runs none until `app.loadExtensions`.
    pub safe_mode: bool,
    /// Reports open documents whose files another program changed. They are compared when the focus is gained, so a host
    /// that always has it compares them at its first tick only; it asks `file.changedOnDisk` when it wants to know.
    pub watch_files: bool,
    /// Serves External Preview to this scope while `sharing.enableExternalPreview` is on; `None` never does.
    pub external_preview: Option<Scope>,
}

impl Options {
    /// Every service, as a desktop app runs them.
    pub fn desktop() -> Options {
        Options { recovery: true, extensions: true, watch_files: true, external_preview: Some(Scope::LocalNetwork), ..Options::default() }
    }
}

/// Something the person should hear about.
#[derive(Clone, Debug, PartialEq)]
pub enum Notice {
    /// The settings folder could not be read or written.
    Settings(String),
    /// Unsaved work could not be copied; the first of a run of failures.
    Recovery(String),
    /// The folder of copies could not be put in order; no unsaved work is without a copy for it.
    Copies(String),
    /// A module or macro file failed, or a new module was found.
    Extensions(String),
    /// Another program changed the file of an open document. `report` is the reply of `file.reviewExternalChanges`,
    /// which lists what changed and takes the answer.
    ChangedOnDisk { document: u64, title: String, report: Value },
    /// The file of an open document changed and could not be read.
    ChangedUnreadable { document: u64, title: String, problem: String },
    /// External Preview runs at this address.
    PreviewAddress(String),
    /// External Preview is on and could not start.
    PreviewProblem(String),
    /// A device asks to see External Preview; `sharing.answerDevice` answers it.
    DeviceAsks(String),
}

/// What a [`Host::tick`] found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tick {
    pub notices: Vec<Notice>,
    /// How long until a service needs the next tick; `None`: only after something changes.
    pub next: Option<Duration>,
}

/// The services of one run.
pub struct Host {
    folder: SettingsFolder,
    extensions: bool,
    watch_files: bool,
    preview: Option<ExternalPreview>,
    /// The focus at the last tick.
    focused: bool,
    /// When the extension folders were last read, in the host's seconds.
    polled: Option<f64>,
    /// The focus was gained and the files are not compared yet.
    check_files: bool,
    /// The file states already reported, one per document.
    reported: Vec<DiskChange>,
}

impl Host {
    /// Reads the settings folder into `session` and starts the services of `options`; the problems found. `wake` asks
    /// for a tick from another thread, when a new device asks for External Preview.
    pub fn open(session: &mut Session, options: &Options, wake: Wake) -> (Host, Vec<Notice>) {
        let given = options.settings_dir.as_deref();
        let mut folder = SettingsFolder::new(Place::locate(given)).with_system_info(system_info_dir());
        if options.dry_run {
            folder = folder.without_writes();
        }
        let mut notices: Vec<Notice> = folder.load(session).into_iter().map(Notice::Settings).collect();
        let dir = folder.place().dir();
        if !options.dry_run {
            let own = recovery::settings_dir_is_own(given);
            let env = |name: &str| std::env::var_os(name);
            session.set_versions_dir(recovery::folder(dir, own, env).as_deref().and_then(versions::folder_beside));
            if options.recovery
                && let Some(copies) = Copies::open(dir, own)
            {
                session.crash_start(crash_reports::folder(dir, own, env));
                session.recovery_start(Some(Box::new(copies)));
            }
        }
        if options.extensions {
            session.set_snippets_dir(dir.map(|d| d.join(SNIPPETS_FOLDER)));
            let started = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok();
            session.extensions_mut().started_at = started.and_then(|d| i64::try_from(d.as_secs()).ok());
            let problems = extensions::open_folders(session.extensions_mut(), dir, options.safe_mode);
            notices.extend(problems.into_iter().map(Notice::Extensions));
        }
        let host = Host {
            extensions: options.extensions,
            watch_files: options.watch_files,
            preview: options.external_preview.map(|scope| ExternalPreview::new(scope, wake)),
            focused: false,
            polled: None,
            check_files: false,
            reported: Vec::new(),
            folder,
        };
        (host, notices)
    }

    /// [`tick_with`](Self::tick_with) for a host whose tab is the engine's showing Edit View tab.
    pub fn tick(&mut self, session: &mut Session, now: f64, focused: bool) -> Tick {
        self.tick_with(session, now, focused, |session| Tab::read(session, None, None))
    }

    /// Runs every service. `now` is in seconds on a steady clock of the host's; `focused` whether its window has the
    /// focus. `tab` reads the active tab for External Preview, called only while a trusted device may see it.
    pub fn tick_with(&mut self, session: &mut Session, now: f64, focused: bool, tab: impl FnOnce(&mut Session) -> Option<Tab>) -> Tick {
        let gained = focused && !self.focused;
        let lost = self.focused && !focused;
        self.focused = focused;
        let mut out = Tick::default();
        let mut waits: Vec<Duration> = Vec::new();

        if self.extensions {
            waits.extend(self.poll_folders(session, now, gained, &mut out.notices));
        }
        self.check_files |= gained && self.watch_files;
        // A running drag or preview holds the document; the files are compared once it ends.
        if self.check_files && session.interaction().is_none() {
            self.check_files = false;
            self.compare_files(session, &mut out.notices);
        }
        if let Some(preview) = &mut self.preview {
            let before = session.sharing().clone();
            waits.extend(preview.sync(session, tab));
            let after = session.sharing();
            if after.address != before.address {
                out.notices.extend(after.address.clone().map(Notice::PreviewAddress));
            }
            if after.problem != before.problem {
                out.notices.extend(after.problem.clone().map(Notice::PreviewProblem));
            }
            let asking = after.pending.iter().filter(|d| !before.pending.contains(d));
            out.notices.extend(asking.cloned().map(Notice::DeviceAsks));
        }
        let copies = session.recovery_tick(now, lost);
        out.notices.extend(copies.failure.map(Notice::Recovery));
        out.notices.extend(copies.trouble.map(Notice::Copies));
        waits.extend(copies.next);

        self.folder.take(session);
        let (problem, again) = self.folder.tick();
        out.notices.extend(problem.map(Notice::Settings));
        waits.extend(again);

        out.next = waits.into_iter().min();
        out
    }

    /// Writes the settings that changed now instead of at a later tick.
    pub fn flush(&mut self, session: &Session) -> Option<Notice> {
        self.folder.take(session);
        self.folder.flush().map(Notice::Settings)
    }

    /// Ends the run: writes the settings, closes External Preview and removes this run's recovery copies. Only for a run
    /// whose documents were all saved or left unsaved on purpose.
    pub fn finish(mut self, session: &mut Session) -> Option<Notice> {
        let problem = self.flush(session);
        if let Some(preview) = &mut self.preview {
            preview.close(session);
        }
        session.recovery_finish();
        problem
    }

    /// Reads the extension folders when they are due; the time until the next read, which waits for the focus.
    fn poll_folders(&mut self, session: &mut Session, now: f64, gained: bool, notices: &mut Vec<Notice>) -> Option<Duration> {
        let every = Duration::from_millis(FOLDER_POLL_MS);
        // A clock that went back counts as due.
        let left = self.polled.map(|at| every.as_secs_f64() - (now - at)).filter(|left| *left > 0.0 && *left <= every.as_secs_f64());
        if self.polled.is_none() || gained || (self.focused && left.is_none()) {
            self.polled = Some(now);
            notices.extend(extensions::poll_folders(session.extensions_mut()).into_iter().map(Notice::Extensions));
            return self.focused.then_some(every);
        }
        left.filter(|_| self.focused).map(Duration::from_secs_f64)
    }

    /// Reports each open document whose file changed and was not reported in that state. A file that was only touched
    /// is not reported: the review finds no difference and takes its new stamp.
    fn compare_files(&mut self, session: &mut Session, notices: &mut Vec<Notice>) {
        self.reported.retain(|r| session.documents().iter().any(|d| d.id == r.doc));
        for change in changed_on_disk(session) {
            if self.reported.iter().any(|r| r.same_state(&change)) {
                continue;
            }
            let (document, title) = (change.doc, change.title.clone());
            match session.execute("file.reviewExternalChanges", &json!({ "font": change.index })) {
                Ok(report) if report.get("changed").and_then(Value::as_bool) == Some(true) => {
                    notices.push(Notice::ChangedOnDisk { document, title, report });
                }
                Ok(_) => {}
                Err(e) => notices.push(Notice::ChangedUnreadable { document, title, problem: e.to_string() }),
            }
            self.reported.retain(|r| r.doc != document);
            self.reported.push(change);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use super::*;

    /// An empty settings folder for the test `tag`.
    fn folder(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("glyphcraft-host-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Macros")).unwrap();
        dir
    }

    fn open(session: &mut Session, dir: &Path, options: Options) -> Host {
        let options = Options { settings_dir: Some(dir.into()), ..options };
        let (host, notices) = Host::open(session, &options, Arc::new(|| {}));
        assert!(notices.is_empty(), "{notices:?}");
        host
    }

    fn add_macro(dir: &Path, name: &str) {
        let text = r#"{"format": "glyphcraft.macro", "version": 1, "steps": []}"#;
        std::fs::write(dir.join("Macros").join(name), text).unwrap();
    }

    fn macros(session: &Session) -> usize {
        session.extensions().macros.len()
    }

    #[test]
    fn folders_are_read_first_on_focus_and_when_due_but_not_in_the_background() {
        let dir = folder("folders");
        let mut s = Session::with_document();
        let mut host = open(&mut s, &dir, Options { extensions: true, ..Options::default() });
        add_macro(&dir, "One.fcmacro");
        assert_eq!(host.tick(&mut s, 0.0, false).next, None, "the background waits for nothing");
        assert_eq!(macros(&s), 1, "the first tick reads them");
        add_macro(&dir, "Two.fcmacro");
        host.tick(&mut s, 60.0, false);
        assert_eq!(macros(&s), 1, "not in the background");
        assert_eq!(host.tick(&mut s, 61.0, true).next, Some(Duration::from_secs(5)));
        assert_eq!(macros(&s), 2, "the focus was gained");
        add_macro(&dir, "Three.fcmacro");
        assert_eq!(host.tick(&mut s, 63.0, true).next, Some(Duration::from_secs(3)));
        assert_eq!(macros(&s), 2, "not due yet");
        host.tick(&mut s, 66.0, true);
        assert_eq!(macros(&s), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_changed_twice_is_reported_once_per_state() {
        let dir = folder("disk");
        let path = dir.join("Font.glyphcraft").to_string_lossy().into_owned();
        let mut s = Session::with_document();
        s.execute("file.saveAs", &json!({ "path": path })).unwrap();
        let mut other = Session::new();
        other.execute("file.open", &json!({ "path": path })).unwrap();
        let mut host = open(&mut s, &dir, Options { watch_files: true, ..Options::default() });
        let mut change = |name: &str| {
            other.execute("glyph.newGlyph", &json!({ "name": name })).unwrap();
            other.execute("file.save", &json!({})).unwrap();
        };
        let mut now = 0.0;
        let mut focus = |s: &mut Session, host: &mut Host| {
            now += 10.0;
            host.tick(s, now, false);
            let notices = host.tick(s, now + 1.0, true).notices;
            assert!(notices.iter().all(|n| matches!(n, Notice::ChangedOnDisk { .. })), "{notices:?}");
            notices.len()
        };
        assert_eq!(focus(&mut s, &mut host), 0);
        change("A.first");
        assert_eq!(focus(&mut s, &mut host), 1);
        assert_eq!(focus(&mut s, &mut host), 0, "the same state");
        s.execute("glyph.newGlyph", &json!({ "name": "B.mine" })).unwrap();
        assert_eq!(focus(&mut s, &mut host), 0, "an edit here is no change of the file");
        change("A.second");
        assert_eq!(focus(&mut s, &mut host), 1, "the file changed once more");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_reach_the_folder_and_the_next_run_and_a_dry_run_writes_none() {
        let dir = folder("settings");
        let set = |s: &mut Session, on: bool| {
            s.execute("settings.set", &json!({ "id": "start.showAtLaunch", "value": on })).unwrap();
        };
        let mut s = Session::new();
        let mut host = open(&mut s, &dir, Options { dry_run: true, recovery: true, ..Options::default() });
        set(&mut s, false);
        assert_eq!(host.flush(&s), None);
        assert!(!dir.join("config.toml").exists());

        let mut s = Session::new();
        let mut host = open(&mut s, &dir, Options::default());
        set(&mut s, false);
        assert!(host.tick(&mut s, 0.0, true).next.is_some(), "a write waits");
        assert_eq!(host.finish(&mut s), None);
        let mut s = Session::new();
        let _host = open(&mut s, &dir, Options::default());
        assert_eq!(s.settings().get_bool("start.showAtLaunch"), Some(false));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unsaved_work_is_copied_as_the_focus_is_lost_and_offered_to_the_next_run() {
        let dir = folder("recovery");
        let options = Options { recovery: true, ..Options::default() };
        let mut s = Session::with_document();
        let mut host = open(&mut s, &dir, options.clone());
        s.execute("glyph.newGlyph", &json!({ "name": "A.unsaved" })).unwrap();
        assert!(host.tick(&mut s, 0.0, true).next.is_some_and(|d| d <= recovery::INTERVAL), "a copy is due");
        host.tick(&mut s, 1.0, false);
        // The run ends without an answer for its document.
        drop((host, s));
        let mut next = Session::new();
        let host = open(&mut next, &dir, options);
        assert_eq!(next.recovery_pending().len(), 1);
        host.finish(&mut next);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn external_preview_reports_its_address_once_and_closes_with_the_run() {
        let dir = folder("preview");
        let mut s = Session::with_document();
        let options = Options { external_preview: Some(Scope::ThisComputer), ..Options::default() };
        let mut host = open(&mut s, &dir, options);
        assert!(host.tick(&mut s, 0.0, true).notices.is_empty());
        s.execute("settings.set", &json!({ "id": "sharing.enableExternalPreview", "value": true })).unwrap();
        let notices = host.tick(&mut s, 1.0, true).notices;
        let status = s.query("sharing.status", &json!({})).unwrap();
        assert_eq!(notices, [Notice::PreviewAddress(status["address"].as_str().unwrap().into())]);
        assert!(host.tick(&mut s, 2.0, true).notices.is_empty(), "said once");
        host.finish(&mut s);
        assert!(s.query("sharing.status", &json!({})).unwrap()["address"].is_null());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
