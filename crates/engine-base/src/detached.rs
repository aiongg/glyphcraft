//! The active document away from its session, for a query or an export on a thread of its own: a window goes on while
//! a large font is written.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use glyphcraft_model::{Font, Shape, SourceFormat};

use crate::{Clock, DocState, EngineError, Result, SavedAs, Session, glyph_data, include_files, settings};

/// A document and what queries and exports of it read ([`Session::detached`]). Installed modules stay behind: a font
/// whose filters need one is refused as without the module.
pub struct Detached {
    font: Arc<Font>,
    ids: glyphcraft_model::Ids,
    path: Option<PathBuf>,
    /// The format of the file at `path`, which decides where bare image names are looked up.
    format: SourceFormat,
    title: String,
    /// The included feature files changed here, which stand for the files.
    includes: include_files::IncludeState,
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
    facts: Arc<crate::links::KeptFacts>,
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

    /// Makes `made` the open document `id` in one step named `label`: what a session of a [detached](Session::detached_from)
    /// copy made of `was`, the font the document still has. What was added there is numbered anew here.
    pub fn take_over(&mut self, id: u64, label: &str, was: &Arc<Font>, made: &Font) -> Result<()> {
        self.edit_in(id, label, |font| {
            if !std::ptr::eq(font.glyphs.as_arcs(), was.glyphs.as_arcs()) {
                return Err(EngineError::Interaction("the font was changed meanwhile".into()));
            }
            *font = made.clone();
            let changed = made.glyphs.as_arcs().iter().filter(|g| was.glyph(&g.name).is_none_or(|old| !Arc::ptr_eq(old, g)));
            for glyph in changed {
                let old: HashSet<_> = was.glyph(&glyph.name).into_iter().flat_map(|g| &g.layers).flat_map(|l| &l.shapes).map(Shape::id).collect();
                for shape in font.glyph_mut(&glyph.name)?.layers.iter_mut().flat_map(|l| &mut l.shapes) {
                    if !old.contains(&shape.id()) {
                        *shape = shape.clone().anew();
                    }
                }
            }
            Ok(())
        })
    }

    fn detach(&self, doc: &DocState) -> Detached {
        Detached {
            font: Arc::clone(&doc.font),
            ids: doc.ids,
            path: doc.path.clone(),
            format: doc.file_format(),
            title: doc.title.clone(),
            includes: doc.includes.clone(),
            glyph_data: doc.glyph_data.clone(),
            settings: self.settings.clone(),
            user_glyph_data: self.user_glyph_data.clone(),
            user_groups: self.user_groups.clone(),
            clock: self.clock.clone(),
            export_outside: self.export_outside,
            memory: self.assets.memory.clone(),
            written: self.assets.looks.written(),
            facts: std::sync::Arc::clone(&self.assets.facts),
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
        s.assets.facts = self.facts;
        s.push_numbered_document(Arc::unwrap_or_clone(self.font), self.ids, None);
        if let Ok(doc) = s.doc_mut() {
            doc.path = self.path;
            doc.set_ext(SavedAs(self.format));
            doc.title = self.title;
            doc.includes = self.includes;
            doc.glyph_data = self.glyph_data;
        }
        s
    }
}
