//! What the desktop app plugs into the UI for the web previews: a hook that runs each frame beside the UI (External
//! Preview's server, `apps/glyphcraft`), and the web server the TrueType preview page needs.
//!
//! The UI crate opens no network ports and starts no threads; the app supplies these.

use std::time::Duration;

pub use glyphcraft_host::Scope;
pub use glyphcraft_host::hinting_preview::{FONT_FILE, PreviewHost, Site};

use super::GlyphCraftApp;

/// Work the app does once per frame, before the UI pass (after the control channel's requests ran).
pub trait FrameHook: Send {
    /// Runs the hook; returns how long until it needs the next frame, when it waits for something.
    fn frame(&mut self, app: &mut GlyphCraftApp) -> Option<Duration>;
}
