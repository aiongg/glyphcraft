//! The session the hosts create: the one of `glyphcraft_engine_base`, with every command installed.

use std::ops::{Deref, DerefMut};

use crate::Result;
use crate::cmd::export_settings;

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

    /// A copy for an export on another thread: this session goes on meanwhile. Fails in the middle of a command, a drag or a dialog.
    pub fn for_export(&self) -> Result<Session> {
        let mut copy = self.0.aside()?;
        export_settings::lend_kept(&self.0, &mut copy);
        Ok(Session(copy))
    }

    /// Takes over what the exports on a [copy](Session::for_export) leave here besides their files. Of those that were not `done`,
    /// as they failed or were stopped, only the log. Gives a warning when their choices can't be kept.
    pub fn end_export(&mut self, mut copy: Session, done: bool) -> Option<String> {
        self.0.end_aside(&mut copy.0, done);
        if done { export_settings::take_kept(&mut self.0, &copy.0) } else { None }
    }

    /// Whether `file.open` with `params` reads a font, which can take long: not a project, whose fonts open with it, and not one
    /// that is open already. What the command will refuse reads one, too.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn reads_a_font(&self, params: &serde_json::Value) -> bool {
        let Some(path) = params.get("path").and_then(serde_json::Value::as_str) else { return true };
        let path = crate::io::font_path(std::path::PathBuf::from(path));
        let face = params.get("face").and_then(serde_json::Value::as_u64).and_then(|face| u32::try_from(face).ok());
        let several = params.get("faces").is_some_and(|faces| !faces.is_null());
        !crate::project::is_project_file(&path) && (several || crate::cmd::shared::find_open_face(&self.0, &path, face).is_none())
    }

    /// A session to open a font in on another thread, which has none of the documents. Hand it to [`Session::end_opening`].
    pub fn for_opening(&self) -> Session {
        Session(self.0.for_opening())
    }

    /// Takes over the font that was opened in `copy`, as [`glyphcraft_engine_base::Session::end_opening`] says.
    pub fn end_opening(&mut self, copy: Session) -> Option<u64> {
        self.0.end_opening(copy.0)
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
