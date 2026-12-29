//! A look for a new version that a page shows in place. The look itself lives in a crate the page doesn't know, so the app
//! hands it over at the start.

use std::sync::OnceLock;

/// What a look came to.
pub enum Answer {
    UpToDate,
    /// There is a newer version; the window New Version shows it.
    Newer,
    Failed(String),
}

/// Looks now, on the thread that calls it; `true` counts test versions.
pub type Look = fn(bool) -> Answer;

static LOOK: OnceLock<Look> = OnceLock::new();

pub fn set_look(look: Look) {
    // The app hands it over once; a second time would give the same.
    let _ = LOOK.set(look);
}

pub fn look() -> Option<Look> {
    LOOK.get().copied()
}
