//! Part of `cmd::export_setup`: what more than one area uses of it.

use std::path::PathBuf;

use super::*;

/// Where the design apps of the best known vendor look for fonts that need no installing. Public documentation of
/// those apps names these; none of it is current, and no app was watched.
pub fn system_folder() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        return Some(PathBuf::from("/Library/Application Support/Adobe/Fonts")); // brand-ok
    }
    if cfg!(windows) {
        let common = std::env::var_os("CommonProgramFiles")?;
        return Some(PathBuf::from(common).join("Adobe").join("Fonts")); // brand-ok
    }
    None
}
