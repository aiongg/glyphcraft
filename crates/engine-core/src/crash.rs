//! Local crash reports: the record a caught panic leaves in a folder of the app's own.
//!
//! [`crate::guard::catch_panic`] writes one report per caught panic when a folder is set
//! ([`set_folder`]). Nothing is sent anywhere. The next run lists what an earlier run left
//! (`app.crashReportOnNextLaunch`, `app.crashReports`). Reports come from this app's own process
//! but the folder is untrusted when read: names are checked, sizes are capped and a report that
//! does not parse is skipped.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// Most reports kept; writing one more removes the oldest.
pub const MAX_REPORTS: usize = 20;
/// Longest panic message kept, in characters.
pub const MAX_MESSAGE: usize = 4_000;
/// Longest backtrace kept, in characters.
pub const MAX_BACKTRACE: usize = 16_000;
/// Largest report file read.
const MAX_FILE: u64 = 1 << 20;
/// Most entries of the folder looked at.
const MAX_ENTRIES: usize = 10_000;
/// Every report's name starts with this.
const PREFIX: &str = "crash-";

static FOLDER: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Sets the folder reports are written to; `None` writes none. Process-wide: a panic is caught on whatever thread ran
/// the work.
pub fn set_folder(dir: Option<PathBuf>) {
    *FOLDER.lock().unwrap_or_else(PoisonError::into_inner) = dir;
}

/// The folder reports are written to.
pub fn folder() -> Option<PathBuf> {
    FOLDER.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// What one caught panic left.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    /// The file stem; set when the report is written or read.
    #[serde(skip)]
    pub key: String,
    /// Seconds since 1970-01-01 UTC.
    pub time: u64,
    /// What was running: a command id, or empty.
    pub context: String,
    pub message: String,
    /// `file:line` of the panic, when the hook of [`crate::guard::install_hook`] saw it.
    #[serde(default)]
    pub location: Option<String>,
    #[serde(default)]
    pub backtrace: Option<String>,
    /// The app version that wrote it.
    pub version: String,
    pub os: String,
}

impl Report {
    /// A report for a panic caught now.
    pub fn new(context: &str, message: &str, location: Option<String>, backtrace: Option<String>) -> Report {
        Report {
            key: String::new(),
            time: SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()),
            context: truncate(context, 200),
            message: truncate(message, MAX_MESSAGE),
            location: location.map(|l| truncate(&l, 500)),
            backtrace: backtrace.map(|b| truncate(&b, MAX_BACKTRACE)),
            version: env!("CARGO_PKG_VERSION").to_string(),
            os: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        }
    }
}

fn truncate(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// Whether `key` is a name this module gives a report.
fn our_key(key: &str) -> bool {
    key.starts_with(PREFIX) && key.len() <= 80 && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn file_of(dir: &Path, key: &str) -> PathBuf {
    dir.join(format!("{key}.json"))
}

/// Writes `report` into `dir` (made if missing) and returns its key. The oldest reports past [`MAX_REPORTS`] go.
pub fn write(dir: &Path, report: &Report) -> std::io::Result<String> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    std::fs::create_dir_all(dir)?;
    let key = format!("{PREFIX}{}-{}-{}", report.time, std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed));
    let bytes = serde_json::to_vec_pretty(report).map_err(std::io::Error::other)?;
    let target = file_of(dir, &key);
    let temp = dir.join(format!("{key}.tmp"));
    std::fs::write(&temp, bytes)?;
    if let Err(e) = std::fs::rename(&temp, &target) {
        let _ = std::fs::remove_file(&temp);
        return Err(e);
    }
    let all = list(dir);
    for old in all.iter().skip(MAX_REPORTS) {
        let _ = remove(dir, &old.key);
    }
    Ok(key)
}

/// The report `key`, if it is one.
pub fn read(dir: &Path, key: &str) -> Option<Report> {
    if !our_key(key) {
        return None;
    }
    let path = file_of(dir, key);
    std::fs::symlink_metadata(&path).ok().filter(|m| m.is_file() && m.len() <= MAX_FILE)?;
    let mut report: Report = serde_json::from_slice(&std::fs::read(&path).ok()?).ok()?;
    report.key = key.to_string();
    Some(report)
}

/// Every report in `dir`, newest first.
pub fn list(dir: &Path) -> Vec<Report> {
    let Ok(read_dir) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut reports: Vec<Report> = read_dir
        .flatten()
        .take(MAX_ENTRIES)
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            read(dir, name.strip_suffix(".json")?)
        })
        .collect();
    reports.sort_by(|a, b| b.time.cmp(&a.time).then_with(|| b.key.cmp(&a.key)));
    reports
}

/// Removes the report `key`. A name that is not a report's is refused.
pub fn remove(dir: &Path, key: &str) -> std::io::Result<()> {
    if !our_key(key) {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not the name of a crash report"));
    }
    match std::fs::remove_file(file_of(dir, key)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_round_trip_and_the_oldest_go() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-crash-unit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut keys = Vec::new();
        for i in 0..MAX_REPORTS + 3 {
            let mut r = Report::new("cmd.x", &format!("boom {i}"), Some("a.rs:1".into()), None);
            r.time = 1_000 + i as u64;
            keys.push(write(&dir, &r).unwrap());
        }
        let all = list(&dir);
        assert_eq!(all.len(), MAX_REPORTS);
        assert_eq!(all[0].message, format!("boom {}", MAX_REPORTS + 2));
        assert!(read(&dir, &keys[0]).is_none());
        assert_eq!(read(&dir, &all[0].key).unwrap(), all[0]);
        assert!(read(&dir, "../etc").is_none());
        assert!(remove(&dir, "../x").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
