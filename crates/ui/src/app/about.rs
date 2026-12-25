//! What a file window, or a question that follows one, was opened for: a font or a project.
//!
//! The person can change to another font, or close one, before the answer comes. So the answer goes as
//! [`Msg::For`](super::Msg::For): applied, it puts the font it is about in front and then runs on that one. When the
//! font or the project was closed meanwhile, nothing runs and the message says so.

use glyphcraft_engine::Session;

use super::GlyphCraftApp;

/// A font or a project by its session id, with the title it had when the question was asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum About {
    Font { id: u64, title: String },
    Project { id: u64, title: String },
}

impl About {
    /// The font in front.
    pub fn active(session: &Session) -> Option<About> {
        session.active().map(|doc| About::Font { id: doc.id, title: doc.title.clone() })
    }

    /// The open project `id`.
    pub fn project(session: &Session, id: u64) -> Option<About> {
        session.projects().iter().find(|p| p.id == id).map(|p| About::Project { id, title: p.title.clone() })
    }

    /// The id of the font; `None` for a project.
    pub(crate) fn font(&self) -> Option<u64> {
        match self {
            About::Font { id, .. } => Some(*id),
            About::Project { .. } => None,
        }
    }

    pub(crate) fn is_open(&self, session: &Session) -> bool {
        match self {
            About::Font { id, .. } => session.documents().iter().any(|d| d.id == *id),
            About::Project { id, .. } => session.projects().iter().any(|p| p.id == *id),
        }
    }

    /// What is said when it was closed before the answer came.
    pub(crate) fn closed(&self) -> String {
        let (About::Font { title, .. } | About::Project { title, .. }) = self;
        format!("“{title}” was closed meanwhile: nothing was written or changed")
    }

    /// Puts the font in front, wherever it stands among the open ones. A project only has to be open: its commands
    /// name it.
    pub(crate) fn show(&self, app: &mut GlyphCraftApp) -> Result<(), String> {
        if !self.is_open(&app.session) {
            return Err(self.closed());
        }
        match self {
            About::Font { id, .. } => super::close::activate(app, *id),
            About::Project { .. } => Ok(()),
        }
    }
}
