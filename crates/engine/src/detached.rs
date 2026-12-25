//! The active document away from its session, for a query or an export on a thread of its own: a window goes on while
//! a large font is written.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use glyphcraft_model::{Font, SourceFormat};

use crate::{Clock, DocState, EngineError, Result, SavedAs, Session, glyph_data, settings};

/// A document and what queries and exports of it read ([`Session::detached`]). Installed modules stay behind: a font
/// whose filters need one is refused as without the module.
pub struct Detached {
    font: Arc<Font>,
    ids: glyphcraft_model::Ids,
    path: Option<PathBuf>,
    /// The format of the file at `path`, which decides where bare image names are looked up.
    format: SourceFormat,
    title: String,
    glyph_data: glyph_data::CustomData,
    settings: settings::UserSettings,
    user_glyph_data: glyph_data::CustomData,
    user_groups: Option<Arc<glyphcraft_glyphquery::Groups>>,
    clock: Option<Clock>,
    export_outside: bool,
    /// The files the session holds in memory; the bytes are shared.
    memory: glyphcraft_color::MemoryAssets,
    /// Tells the session of the files that are written here.
    written: Arc<AtomicU64>,
}

impl Session {
    /// The active document as it is now.
    pub fn detached(&self) -> Result<Detached> {
        Ok(self.detach(self.doc()?))
    }

    /// The open document `id` as it is now, active or not.
    pub fn detached_from(&self, id: u64) -> Result<Detached> {
        self.docs.iter().find(|doc| doc.id == id).map(|doc| self.detach(doc)).ok_or(EngineError::NoDocument)
    }

    /// [`Session::edit`] in the open document `id`, active or not, for what was worked out in one that was
    /// [detached](Session::detached_from). The active document stays the active one.
    pub fn edit_in<T>(&mut self, id: u64, label: &str, f: impl FnOnce(&mut Font) -> Result<T>) -> Result<T> {
        let at = self.position_of(id).ok_or(EngineError::NoDocument)?;
        let active = self.active.replace(at);
        let out = self.edit(label, f);
        self.active = active;
        out
    }

    fn detach(&self, doc: &DocState) -> Detached {
        Detached {
            font: Arc::clone(&doc.font),
            ids: doc.ids,
            path: doc.path.clone(),
            format: doc.file_format(),
            title: doc.title.clone(),
            glyph_data: doc.glyph_data.clone(),
            settings: self.settings.clone(),
            user_glyph_data: self.user_glyph_data.clone(),
            user_groups: self.user_groups.clone(),
            clock: self.clock.clone(),
            export_outside: self.export_outside,
            memory: self.assets.memory.clone(),
            written: self.assets.looks.written(),
        }
    }
}

impl Detached {
    /// The same document with `font`, what a session of an earlier copy made of it.
    pub fn with_font(self, font: Arc<Font>) -> Detached {
        Detached { font, ..self }
    }

    /// A session with this document alone. What it changes stays in it.
    pub fn session(self) -> Session {
        let mut s = Session::new();
        s.settings = self.settings;
        s.user_glyph_data = self.user_glyph_data;
        s.user_groups = self.user_groups;
        s.clock = self.clock;
        s.export_outside = self.export_outside;
        s.assets.memory = self.memory;
        s.assets.looks = crate::kept_files::KeptLooks::telling(self.written);
        s.push_numbered_document(Arc::unwrap_or_clone(self.font), self.ids, None);
        if let Ok(doc) = s.doc_mut() {
            doc.path = self.path;
            doc.set_ext(SavedAs(self.format));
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

    #[test]
    fn a_font_that_is_not_in_front_is_edited_in_one_step_and_the_other_stays() {
        let mut s = Session::with_document();
        let id = s.doc().unwrap().id;
        s.add_document(Font::new("Front"), None).unwrap();
        let front = s.doc().unwrap().id;
        assert!(s.detached_from(id).is_ok() && s.detached_from(u64::MAX).is_err());
        s.edit_in(id, "behind", |font| {
            font.family_name = "Behind".into();
            Ok(())
        })
        .unwrap();
        assert!(s.edit_in(u64::MAX, "nowhere", |_| Ok(())).is_err());
        assert_eq!((s.doc().unwrap().id, s.font().unwrap().family_name.as_str()), (front, "Front"));
        let behind = s.documents().iter().find(|doc| doc.id == id).unwrap();
        assert_eq!((behind.font.family_name.as_str(), behind.history.undo.len()), ("Behind", 1));
    }
}
