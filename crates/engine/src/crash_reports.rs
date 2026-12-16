//! Local crash reports in the session: the folder, the reports an earlier run left, and the answers for them.
//!
//! A panic caught by [`crate::guard`] is written as a report ([`crate::crash`]) into the folder
//! [`Session::crash_start`] sets. Nothing is uploaded. At the next start the session lists what the earlier runs left;
//! `app.crashReportOnNextLaunch` offers those once and `app.crashReports` browses and removes any (`cmd/crash_reports.rs`).

use std::path::{Path, PathBuf};

use crate::Session;
use crate::crash::Report;

/// The folder name beside the recovery folder.
pub const FOLDER: &str = "CrashReports";

/// The folder of crash reports: beside the folder of recovery copies ([`crate::recovery::folder`]), same arguments.
#[cfg(not(target_arch = "wasm32"))]
pub fn folder(settings_dir: Option<&Path>, own: bool, env: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
    Some(crate::recovery::folder(settings_dir, own, env)?.with_file_name(FOLDER))
}

/// What the session keeps of the reports.
#[derive(Default)]
pub struct State {
    dir: Option<PathBuf>,
    /// The reports earlier runs left that were not answered for yet.
    pending: Vec<String>,
    /// Every key that was left by an earlier run.
    earlier: Vec<String>,
}

impl Session {
    /// Sets the folder reports are written to (`None`: none are) and lists what earlier runs left. Also installs the
    /// hook that lets a report say where the panic happened. The folder is process-wide, as the panics it catches are.
    pub fn crash_start(&mut self, dir: Option<PathBuf>) {
        let found: Vec<String> = dir.as_deref().map(|d| crate::crash::list(d).into_iter().map(|r| r.key).collect()).unwrap_or_default();
        crate::crash::set_folder(dir.clone());
        if dir.is_some() {
            crate::guard::install_hook();
        }
        self.crash = State { dir, pending: found.clone(), earlier: found };
    }

    /// The folder reports go to.
    pub fn crash_folder(&self) -> Option<&Path> {
        self.crash.dir.as_deref()
    }

    /// The reports of earlier runs not answered for yet, newest first.
    pub fn crash_pending(&self) -> Vec<Report> {
        let Some(dir) = self.crash.dir.as_deref() else { return Vec::new() };
        self.crash.pending.iter().filter_map(|key| crate::crash::read(dir, key)).collect()
    }

    /// Whether the report `key` was left by an earlier run.
    pub fn crash_is_earlier(&self, key: &str) -> bool {
        self.crash.earlier.iter().any(|k| k == key)
    }

    /// The reports of earlier runs stop being offered (`later`), or are removed too (`discard`). `key` limits it to one.
    pub(crate) fn crash_answer(&mut self, key: Option<&str>, discard: bool) -> std::io::Result<usize> {
        let taken: Vec<String> = match key {
            Some(key) => {
                let at = self.crash.pending.iter().position(|k| k == key);
                at.map(|at| self.crash.pending.remove(at)).into_iter().collect()
            }
            None => std::mem::take(&mut self.crash.pending),
        };
        if discard && let Some(dir) = self.crash.dir.as_deref() {
            for key in &taken {
                crate::crash::remove(dir, key)?;
            }
        }
        Ok(taken.len())
    }

    /// The reports in the folder: leave the offer of each as it is.
    pub(crate) fn crash_forget(&mut self, key: &str) {
        self.crash.pending.retain(|k| k != key);
        self.crash.earlier.retain(|k| k != key);
    }
}
