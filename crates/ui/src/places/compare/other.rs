//! The other font: where it comes from, reading and comparing it on a thread of its own, and how the window sees it.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::other_font::{OtherFont, at_units_per_em};
use glyphcraft_model::Font;
use glyphcraft_model::glyphdata::GlyphData;

use super::found::{Found, compare};
use crate::places::release::work::Desk;
use crate::places::shared::doc::Doc;
use crate::places::shared::store::{Drawn, Store, View};
use crate::places::shared::weights::Weight;

/// How many letters are compared between two reports of how far it is.
const REPORT: usize = 256;

/// What the font is compared with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum With {
    /// The font as it was last saved or opened.
    Saved,
    /// A version kept when it was saved: its id, its file, and when, in seconds since 1970.
    Version {
        id: String,
        file: PathBuf,
        at: u64,
    },
    File(PathBuf),
}

impl With {
    /// It is the same font at another time.
    pub fn kin(&self) -> bool {
        !matches!(self, With::File(_))
    }
}

/// A font as it was read.
#[derive(Clone)]
pub struct Read {
    pub with: With,
    pub font: Arc<Font>,
    /// The units per em it had, when it was brought to those of the open font.
    pub scaled: Option<u16>,
    /// The file it is from, which a command that takes from it need not read again.
    pub file: Option<OtherFont>,
}

/// What a job gives.
pub struct Compared {
    pub read: Read,
    pub found: Found,
}

fn load(with: &With, path: &Path, em: u16) -> Result<Read, String> {
    let file = OtherFont::read(path, em).map_err(|e| e.to_string())?;
    Ok(Read { with: with.clone(), font: Arc::clone(&file.font), scaled: file.scaled, file: Some(file) })
}

/// Reads the other font, unless `read` is it, and compares. The error is empty when it was stopped.
pub fn work(now: &Font, data: &GlyphData, with: &With, saved: &Arc<Font>, read: Option<Read>, desk: &Desk) -> Result<Compared, String> {
    desk.begin(0, 1);
    let read = match (read, with) {
        (Some(read), _) => read,
        (None, With::Saved) => {
            let (font, scaled) = at_units_per_em(Arc::clone(saved), now.units_per_em).map_err(|e| e.to_string())?;
            Read { with: With::Saved, font, scaled, file: None }
        }
        (None, With::Version { file: path, .. } | With::File(path)) => load(with, path, now.units_per_em)?,
    };
    let goes = |done: usize, total: usize| {
        if done.is_multiple_of(REPORT) {
            desk.begin(done, total);
        }
        !desk.stopped()
    };
    let found = compare(now, &read.font, data, &goes).ok_or_else(String::new)?;
    Ok(Compared { read, found })
}

/// The other font as the window reads it.
pub struct Other {
    session: Session,
    pub read: Read,
    pub doc: Rc<Doc>,
    store: Rc<Store>,
}

impl Other {
    pub fn new(read: Read) -> Result<Other, String> {
        let mut session = Session::new();
        session.add_document(Font::clone(&read.font), None).map_err(|e| e.to_string())?;
        let doc = Doc::read(&mut session, None).ok_or_else(String::new)?;
        Ok(Other { session, read, doc, store: Rc::default() })
    }

    /// Makes the letters between two drawings that were asked for. `true` when there were any.
    pub fn fulfil(&mut self) -> bool {
        self.store.fulfil(&mut self.session)
    }

    /// The weight of the other font that goes with the weight `at` of the open one.
    pub fn weight(&self, at: &Weight, masters: &[(String, String)]) -> Option<Weight> {
        let there = |here: &str| masters.iter().find(|(a, _)| a == here).map(|(_, b)| b.clone());
        if let Some(id) = &at.drawn {
            let id = there(id)?;
            let master = self.doc.font.masters.iter().find(|m| m.id == id)?;
            let name = self.doc.font.master_name(master).to_string();
            return Some(Weight {
                name,
                location: master.location.in_order(&self.doc.font.axes).into_owned(),
                drawn: Some(id.clone()),
                along: 0.0,
                blend: vec![(id, 1.0)],
            });
        }
        if at.location.is_empty() || at.location.len() != self.doc.font.axes.len() {
            return None;
        }
        let blend = at.blend.iter().map(|(id, part)| Some((there(id)?, *part))).collect::<Option<Vec<_>>>()?;
        Some(Weight { blend, ..at.clone() })
    }

    /// The letter `name` at a weight [`Other::weight`] gave.
    pub fn letter(&self, at: &Weight, name: &str) -> Rc<Drawn> {
        View { doc: Rc::clone(&self.doc), weight: self.doc.start, store: Rc::clone(&self.store) }.letter_at(at, name)
    }
}
