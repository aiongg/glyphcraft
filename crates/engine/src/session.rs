//! The session the hosts create: the one of `glyphcraft_engine_base`, with every command installed.

use std::ops::{Deref, DerefMut};

/// The open documents and everything commands act on: a [`glyphcraft_engine_base::Session`] whose creation installs the
/// command tables ([`crate::cmd::install`]). Every method of that one works on it, and `&mut Session` passes where a
/// command takes the other.
pub struct Session(glyphcraft_engine_base::Session);

impl Session {
    pub fn new() -> Self {
        crate::cmd::ensure_installed();
        Session(glyphcraft_engine_base::Session::new())
    }

    /// A session with one new, untitled font open.
    pub fn with_document() -> Self {
        crate::cmd::ensure_installed();
        Session(glyphcraft_engine_base::Session::with_document())
    }
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

impl From<glyphcraft_engine_base::Session> for Session {
    fn from(session: glyphcraft_engine_base::Session) -> Self {
        crate::cmd::ensure_installed();
        Session(session)
    }
}

impl Deref for Session {
    type Target = glyphcraft_engine_base::Session;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for Session {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}
