//! Part of `crash_reports`: what no area uses of it.

pub use glyphcraft_engine_base::crash_reports::*;

use std::path::{Path, PathBuf};

/// The folder name beside the recovery folder.
pub const FOLDER: &str = "CrashReports";

/// The folder of crash reports: beside the folder of recovery copies ([`crate::recovery::folder`]), same arguments.
#[cfg(not(target_arch = "wasm32"))]
pub fn folder(settings_dir: Option<&Path>, own: bool, env: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
    Some(crate::recovery::folder(settings_dir, own, env)?.with_file_name(FOLDER))
}
