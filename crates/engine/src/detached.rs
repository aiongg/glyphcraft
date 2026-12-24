//! The active document away from its session, for a query or an export on a thread of its own: a window goes on while
//! a large font is written.

use std::path::PathBuf;
use std::sync::Arc;

use glyphcraft_model::Font;

use crate::{Clock, Result, Session, glyph_data, settings};

/// A document and what queries and exports of it read ([`Session::detached`]). Installed modules stay behind: a font
/// whose filters need one is refused as without the module.
pub struct Detached {
    font: Arc<Font>,
    path: Option<PathBuf>,
    title: String,
    glyph_data: glyph_data::CustomData,
    settings: settings::UserSettings,
    user_glyph_data: glyph_data::CustomData,
    user_groups: Option<Arc<glyphcraft_glyphquery::Groups>>,
    clock: Option<Clock>,
    export_outside: bool,
}

impl Session {
    /// The active document as it is now.
    pub fn detached(&self) -> Result<Detached> {
        let doc = self.doc()?;
        Ok(Detached {
            font: Arc::clone(&doc.font),
            path: doc.path.clone(),
            title: doc.title.clone(),
            glyph_data: doc.glyph_data.clone(),
            settings: self.settings.clone(),
            user_glyph_data: self.user_glyph_data.clone(),
            user_groups: self.user_groups.clone(),
            clock: self.clock.clone(),
            export_outside: self.export_outside,
        })
    }
}

impl Detached {
    /// A session with this document alone. What it changes stays in it.
    pub fn session(self) -> Session {
        let mut s = Session::new();
        s.settings = self.settings;
        s.user_glyph_data = self.user_glyph_data;
        s.user_groups = self.user_groups;
        s.clock = self.clock;
        s.export_outside = self.export_outside;
        s.push_document(Arc::unwrap_or_clone(self.font), None);
        if let Ok(doc) = s.doc_mut() {
            doc.path = self.path;
            doc.title = self.title;
            doc.glyph_data = self.glyph_data;
        }
        s
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use serde_json::json;

    use super::*;

    #[test]
    fn a_detached_document_answers_on_another_thread_and_changes_nothing_here() {
        let mut s = Session::with_document();
        s.execute("font.info.set", &json!({ "values": { "familyName": "Away" } })).unwrap();
        let away = s.detached().unwrap();
        let there = std::thread::spawn(move || {
            let mut own = away.session();
            own.execute("font.info.set", &json!({ "values": { "familyName": "There" } })).unwrap();
            let plan = own.execute("font.compilePlan", &json!({ "formats": ["ttf"], "sections": ["outputs"] })).unwrap();
            (own.doc().unwrap().title.clone(), plan.to_string())
        });
        let (title, plan) = there.join().unwrap();
        assert_eq!(title, s.doc().unwrap().title);
        assert!(plan.contains("There"), "{plan}");
        assert_eq!(s.font().unwrap().family_name, "Away");
    }
}
