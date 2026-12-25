//! What a desktop front end or a headless server runs beside an engine session, without a UI toolkit (L6).
//!
//! | Module | What it does |
//! |---|---|
//! | [`agents`] | what a person lets agents do in the open window, and the folders they have |
//! | [`services`] | [`Host`](services::Host): one call per frame or wake-up for the settings folder, the recovery copies, the extension folders, files changed on disk and External Preview |
//! | [`launch`] | what a start opens: a file, a `glyphcraft://` URL or nothing, with the Start Window rule |
//! | [`external_preview`] | External Preview: the page a trusted device opens to watch the active tab |
//! | [`hinting_preview`] | the TrueType preview page: its sample text, font and HTML |
//! | [`server`] | the web server behind both previews |
//!
//! The browser build has the types and the pages of [`hinting_preview`] and [`launch`]; it opens no port and has no
//! settings folder.
//!
//! The clipboard's PDF, the print queue, the app's icon and the window's layout are the app's own: they are platform
//! calls or view state.
#![forbid(unsafe_code)]

#[cfg(not(target_arch = "wasm32"))]
pub mod agents;
#[cfg(not(target_arch = "wasm32"))]
pub mod external_preview;
pub mod hinting_preview;
pub mod launch;
#[cfg(not(target_arch = "wasm32"))]
pub mod server;
#[cfg(not(target_arch = "wasm32"))]
pub mod services;

/// Who may open a preview page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    /// Every device on the local network (all of this computer's network interfaces).
    #[default]
    LocalNetwork,
    /// This computer only (the loopback interface).
    ThisComputer,
}

impl Scope {
    pub fn name(self) -> &'static str {
        match self {
            Scope::LocalNetwork => "localNetwork",
            Scope::ThisComputer => "thisComputer",
        }
    }
}

/// `text` with the characters HTML gives a meaning written as references.
pub(crate) fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}
