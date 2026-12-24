//! The other font: where it comes from, reading and comparing it on a thread of its own, and how the window sees it.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use craft::behavior::kurbo::{BezPath, Shape as _};
use glyphcraft_engine::pathops::{BoolOp, binary};
use glyphcraft_engine::{Session, io};
use glyphcraft_model::Font;
use serde_json::json;

use super::found::{Found, compare};
use crate::places::release::work::Desk;
use crate::places::shared::doc::Doc;
use crate::places::shared::store::{Drawn, Store, View};
use crate::places::shared::weights::Weight;

/// How many letters are compared between two reports of how far it is.
const REPORT: usize = 256;
/// How many letters are laid over each other in one pass; the rest follow in the next ones.
const EACH_PASS: usize = 12;
/// Most of them kept.
const MAX_OVERS: usize = 4_000;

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
}

/// What a job gives.
pub struct Compared {
    pub read: Read,
    pub found: Found,
}

fn load(with: &With, path: &Path, em: u16) -> Result<Read, String> {
    let (font, _) = io::open(path, None).map_err(|e| e.to_string())?;
    let had = font.units_per_em;
    if had == em {
        return Ok(Read { with: with.clone(), font: Arc::new(font), scaled: None });
    }
    let mut session = Session::new();
    session.add_document(font, None).map_err(|e| e.to_string())?;
    session.execute("font.info.scaleToUnitsPerEm", &json!({ "unitsPerEm": em })).map_err(|e| e.to_string())?;
    let font = session.doc().map(|d| Arc::clone(&d.font)).map_err(|e| e.to_string())?;
    Ok(Read { with: with.clone(), font, scaled: Some(had) })
}

/// Reads the other font, unless `read` is it, and compares. The error is empty when it was stopped.
pub fn work(now: &Font, with: &With, saved: &Arc<Font>, read: Option<Read>, desk: &Desk) -> Result<Compared, String> {
    desk.begin(0, 1);
    let read = match (read, with) {
        (Some(read), _) => read,
        (None, With::Saved) => Read { with: With::Saved, font: Arc::clone(saved), scaled: None },
        (None, With::Version { file: path, .. } | With::File(path)) => load(with, path, now.units_per_em)?,
    };
    let goes = |done: usize, total: usize| {
        if done.is_multiple_of(REPORT) {
            desk.begin(done, total);
        }
        !desk.stopped()
    };
    let found = compare(now, &read.font, &goes).ok_or_else(String::new)?;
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
            return Some(Weight { name, location: master.location.clone(), drawn: Some(id.clone()), along: 0.0, blend: vec![(id, 1.0)] });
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

/// Two letters laid over each other.
pub struct Over {
    /// The black both have; `None` when they are the same.
    pub both: Option<Drawn>,
    /// The part of the black that only one of them has, 0 to 1.
    pub off: f64,
}

/// Two letters laid over each other; `None` where there is nothing to lay.
type Laid = Option<Rc<Over>>;

/// The letters laid over each other so far.
#[derive(Default)]
pub struct Overs {
    kept: RefCell<HashMap<(u64, u64), Laid>>,
    made: Cell<usize>,
    /// Some letter waits for the next pass.
    waits: Cell<bool>,
}

fn joined(paths: Vec<BezPath>) -> BezPath {
    let mut out = BezPath::new();
    for path in paths {
        out.extend(path);
    }
    out
}

fn lay(then: &Drawn, now: &Drawn) -> Option<Over> {
    if then.outline == now.outline {
        return Some(Over { both: None, off: 0.0 });
    }
    let (a, b) = (std::slice::from_ref(&then.outline), std::slice::from_ref(&now.outline));
    let both = joined(binary(a, b, BoolOp::Intersection).ok()?);
    let whole = joined(binary(a, b, BoolOp::Union).ok()?).area().abs();
    let off = if whole > 0.0 { (1.0 - both.area().abs() / whole).clamp(0.0, 1.0) } else { 0.0 };
    Some(Over { both: Some(Drawn::new(both, now.width)), off })
}

impl Overs {
    /// A new pass begins.
    pub fn begin(&self) {
        self.made.set(0);
        self.waits.set(false);
    }

    /// Whether this pass left something out, which the next one makes.
    pub fn waiting(&self) -> bool {
        self.waits.get()
    }

    /// `then` and `now` over each other. `None` when their shapes cannot be, or not in this pass; `at_once` waits for
    /// nothing.
    pub fn of(&self, then: &Drawn, now: &Drawn, at_once: bool) -> Option<Rc<Over>> {
        let key = (then.id, now.id);
        if let Some(kept) = self.kept.borrow().get(&key) {
            return kept.clone();
        }
        if !at_once && self.made.get() >= EACH_PASS {
            self.waits.set(true);
            return None;
        }
        self.made.set(self.made.get() + 1);
        let over = lay(then, now).map(Rc::new);
        let mut kept = self.kept.borrow_mut();
        if kept.len() >= MAX_OVERS {
            kept.clear();
        }
        kept.insert(key, over.clone());
        over
    }
}

#[cfg(test)]
mod tests {
    use craft::behavior::kurbo::Rect;

    use super::*;

    #[test]
    fn the_part_that_differs_is_counted_of_all_the_black() {
        let square = |x: f64| Drawn::new(Rect::new(x, 0.0, x + 100.0, 100.0).to_path(0.1), 100.0);
        let off = |a: &Drawn, b: &Drawn| lay(a, b).map(|o| (o.off * 100.0).round());
        assert_eq!(off(&square(0.0), &square(0.0)), Some(0.0));
        // 50 of 150 in both.
        assert_eq!(off(&square(0.0), &square(50.0)), Some(67.0));
        assert_eq!(off(&square(0.0), &square(200.0)), Some(100.0));
    }
}
