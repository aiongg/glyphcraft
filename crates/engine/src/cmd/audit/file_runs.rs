//! The last `audit.run` of each file target (M12.84): what `audit.results` returns for a path and
//! what a `runId` is checked against.
//!
//! The runs live in a session slot, keyed by the resolved path, at most [`MAX_FILE_RUNS`] of
//! them. They hold the result document only; a file that changed on disk since makes every
//! result stale.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::super::file_io::resolved;
use super::checks_run::ChecksRun;
#[cfg(not(target_arch = "wasm32"))]
use crate::io::Stamp;
use crate::{Result, Session};

/// No file is read in the browser, so no run of one is kept there.
#[cfg(target_arch = "wasm32")]
type Stamp = ();

/// Most file targets whose last run is kept; the one audited longest ago is dropped first.
const MAX_FILE_RUNS: usize = 8;

/// The kept runs, the newest last.
#[derive(Default)]
struct FileRuns(Vec<FileRun>);

/// The last run of one file target.
pub(super) struct FileRun {
    path: PathBuf,
    /// The files as they were before the run read them.
    stamp: Option<Stamp>,
    pub(super) report: Value,
    pub(super) checks: ChecksRun,
    run_id: String,
}

#[cfg(not(target_arch = "wasm32"))]
fn stamp_of(path: &Path) -> Option<Stamp> {
    crate::io::stamp_unread(path)
}

#[cfg(target_arch = "wasm32")]
fn stamp_of(_: &Path) -> Option<Stamp> {
    None
}

impl FileRun {
    /// Reads the target `path` with `read`, and gives what it read with a run whose results come with
    /// [`FileRun::set_report`]. The files are stamped first: one that changes while it is read, or while the checks run,
    /// makes the results stale.
    pub(super) fn around<T>(path: &str, read: impl FnOnce() -> Result<T>) -> Result<(T, FileRun)> {
        let path = resolved(Path::new(path));
        let stamp = stamp_of(&path);
        let run = FileRun { path, stamp, report: Value::Null, checks: ChecksRun::default(), run_id: String::new() };
        Ok((read()?, run))
    }

    pub(super) fn set_report(&mut self, report: Value, checks: ChecksRun, run_id: String) {
        self.report = report;
        self.checks = checks;
        self.run_id = run_id;
    }

    /// Have the files changed since the run?
    pub(super) fn stale(&self) -> bool {
        stamp_of(&self.path) != self.stamp
    }
}

/// Keeps `run` in place of the one kept for the same path.
pub(super) fn keep(s: &mut Session, run: FileRun) {
    let runs = &mut s.slot_mut::<FileRuns>().0;
    runs.retain(|r| r.path != run.path);
    if runs.len() >= MAX_FILE_RUNS {
        runs.drain(..runs.len().saturating_sub(MAX_FILE_RUNS).saturating_add(1));
    }
    runs.push(run);
}

/// The run kept for `path`.
pub(super) fn find<'s>(s: &'s Session, path: &str) -> Option<&'s FileRun> {
    let path = resolved(Path::new(path));
    s.slot::<FileRuns>()?.0.iter().find(|r| r.path == path)
}

/// Drops the run kept for `path`; whether there was one.
pub(super) fn clear(s: &mut Session, path: &str) -> bool {
    let path = resolved(Path::new(path));
    let runs = &mut s.slot_mut::<FileRuns>().0;
    let before = runs.len();
    runs.retain(|r| r.path != path);
    runs.len() != before
}

/// The id of the run kept for `path`.
pub(super) fn run_id<'s>(s: &'s Session, path: &str) -> Option<&'s str> {
    find(s, path).map(|r| r.run_id.as_str())
}

/// The message when no run of `path` is kept.
pub(super) fn no_run(path: &str) -> String {
    format!("no audit of {path} is kept: run audit.run on it first")
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    /// A file saved while the run reads it, and a UFO of a designspace, make the run stale, and one that stays does not.
    #[test]
    fn a_file_that_changes_while_it_is_read_makes_the_run_stale() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-file-runs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("One.ufo")).unwrap();
        let (glyphs, ufo, family) = (dir.join("Font.glyphs"), dir.join("One.ufo/lib.plist"), dir.join("Family.designspace"));
        std::fs::write(&glyphs, "{}").unwrap();
        std::fs::write(&ufo, "one").unwrap();
        std::fs::write(&family, "<designspace format=\"4.1\"><sources><source filename=\"One.ufo\"/></sources></designspace>").unwrap();
        let stale = |target: &Path, change: Option<&Path>| {
            let read = || Ok(change.map(|file| std::fs::write(file, "changed and longer").unwrap()));
            FileRun::around(&target.to_string_lossy(), read).unwrap().1.stale()
        };
        assert!(!stale(&glyphs, None) && !stale(&family, None) && !stale(&family, Some(&glyphs)));
        assert!(stale(&family, Some(&ufo)), "a UFO the designspace names");
        assert!(stale(&dir.join("Missing.glyphs"), Some(&dir.join("Missing.glyphs"))), "one that was not there");
        std::fs::write(&glyphs, "{}").unwrap();
        assert!(stale(&glyphs, Some(&glyphs)));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
