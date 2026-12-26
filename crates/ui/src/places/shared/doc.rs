//! The font as places read it: what is worked out once per change and shared by every place in the window.

use std::cell::OnceCell;
use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::finished::Finished;
use glyphcraft_engine::interp::Designspace;
use glyphcraft_engine::interp_cache::SessionInterpExt as _;
use glyphcraft_engine::spacing_state::SessionSpacingExt as _;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Axes, Font, Instance, Master, axes};
use glyphcraft_spacing::kerning::KernIndex;
use glyphcraft_textlayout::text::{Charmap, Item, parse_prefix};

use super::order::{Kind, Order, blank};
use super::weights::{self, Beside, Held, Row, Scale, Weight};
use crate::control::OWN;
use crate::places::tokens::{font, size};

/// Most letters a text of a place has.
pub const MAX_TEXT: usize = 2_000;

/// What the font has, for choosing what its places offer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    /// More than one weight can be shown.
    pub weights: bool,
}

/// The font at one revision.
pub struct Doc {
    pub id: u64,
    pub revision: u64,
    /// Stands for the files its feature code includes, and [`Doc::files`] for its image and SVG files: another number, and
    /// one of them changed on disk (`glyphcraft_engine::kept_files`).
    pub includes: u64,
    pub files: u64,
    pub font: Arc<Font>,
    /// The document's glyph data; `None` when it cannot be read.
    pub data: Option<Arc<GlyphData>>,
    pub title: String,
    pub modified: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub weights: Rc<Vec<Weight>>,
    /// The place in `weights` of the one the font starts from; where the row stands elsewhere, of the one as heavy.
    pub start: usize,
    /// What the row calls each weight: its name without the width and whatever else is the same for the whole row.
    pub names: Rc<Vec<String>>,
    /// The axis the row runs along, by its place among the font's axes.
    pub along: Option<usize>,
    /// The place in `weights` of one that is there only while it is held, between the styles and the drawings.
    pub passing: Option<usize>,
    /// The other axes there are drawings along, with the place of the row on each.
    pub scales: Rc<Vec<Scale>>,
    /// What the rows are blended in, as the masters and axes are here; `None` where they give none.
    space: Option<Arc<Designspace>>,
    beside: Beside,
    /// The place the row has whatever else is there ([`super::rows`]).
    held: Option<Held>,
    pub order: Rc<Order>,
    pub kerning: Option<Arc<KernIndex>>,
    pub facts: Facts,
    map: Rc<Charmap>,
    /// What [`Doc::finished`] shows, worked out once for every row of this font.
    finished: Rc<Outcome>,
    /// The window that shows it, whose own font says which characters a name can be written with.
    pub window: OnceCell<egui::Context>,
}

/// The finished font, once somebody asked for it, and that of the state before, which it is made from.
#[derive(Default)]
struct Outcome {
    now: OnceCell<Finished>,
    before: Option<Finished>,
}

/// A row of weights, as every state of the font shares it that has the same masters, axes and styles.
#[derive(Clone)]
struct Shared {
    weights: Rc<Vec<Weight>>,
    start: usize,
    names: Rc<Vec<String>>,
    along: Option<usize>,
    passing: Option<usize>,
    scales: Rc<Vec<Scale>>,
}

impl Shared {
    fn new(row: Row) -> Shared {
        let Row { weights, names, start, along, passing, scales } = row;
        Shared { weights: Rc::new(weights), start, names: Rc::new(names), along, passing, scales: Rc::new(scales) }
    }

    fn of(doc: &Doc) -> Shared {
        let Doc { weights, start, names, along, passing, scales, .. } = doc;
        Shared { weights: Rc::clone(weights), start: *start, names: Rc::clone(names), along: *along, passing: *passing, scales: Rc::clone(scales) }
    }
}

/// A row of weights by itself, with what it was made from.
pub struct Made {
    document: u64,
    masters: Arc<Vec<Master>>,
    axes: Axes,
    instances: Arc<Vec<Instance>>,
    beside: Beside,
    held: Option<Held>,
    row: Shared,
}

impl Made {
    /// The row of the font of `doc` at `beside`, with `held` in it.
    pub fn new(doc: &Doc, beside: &Beside, held: Option<&Held>, space: Option<&Designspace>) -> Made {
        let font = &doc.font;
        Made {
            document: doc.id,
            masters: Arc::clone(&font.masters),
            axes: font.axes.clone(),
            instances: Arc::clone(&font.instances),
            beside: beside.clone(),
            held: held.cloned(),
            row: Shared::new(weights::of(font, space, beside, held)),
        }
    }

    /// The document it is a row of.
    pub fn document(&self) -> u64 {
        self.document
    }

    /// Whether it is what [`Made::new`] makes of the same.
    pub fn is_of(&self, doc: &Doc, beside: &Beside, held: Option<&Held>) -> bool {
        let font = &doc.font;
        self.document == doc.id
            && self.beside == *beside
            && self.held.as_ref() == held
            && Arc::ptr_eq(&self.masters, &font.masters)
            && self.axes.shares(&font.axes)
            && Arc::ptr_eq(&self.instances, &font.instances)
    }
}

impl Doc {
    /// [`Doc::read_at`] with the row of weights where the font starts from.
    pub fn read(session: &mut Session, old: Option<&Rc<Doc>>) -> Option<Rc<Doc>> {
        Doc::read_at(session, old, &Beside::default())
    }

    /// The active document with its row of weights at `beside`, keeping from `old` what the change left alone. `None`
    /// without a document.
    pub fn read_at(session: &mut Session, old: Option<&Rc<Doc>>, beside: &Beside) -> Option<Rc<Doc>> {
        let doc = session.active()?;
        let (id, revision, font) = (doc.id, doc.revision, Arc::clone(&doc.font));
        let data = session.glyph_data_of(doc).ok();
        let (title, modified) = (doc.title.clone(), doc.modified());
        let (includes, files) = OWN.run(|| (session.includes_seen(doc).key, session.files_seen().number()));
        let (can_undo, can_redo) = (!doc.history.undo.is_empty(), !doc.history.redo.is_empty());
        let old = old.filter(|o| o.id == id);
        let same_data = |o: &Rc<Doc>| o.data.as_ref().map(Arc::as_ptr) == data.as_ref().map(Arc::as_ptr);
        if let Some(o) = old
            && (o.revision, o.includes, o.files) == (revision, includes, files)
            && Arc::ptr_eq(&o.font, &font)
            && same_data(o)
            && (o.modified, o.can_undo, o.can_redo) == (modified, can_undo, can_redo)
            && o.title == title
            && o.is_row(beside, None)
        {
            return Some(Rc::clone(o));
        }
        // The family name can say which script the font is made for, which what is kept by the order was made with.
        let kept = old.filter(|o| o.font.family_name == font.family_name).filter(|o| {
            let (a, b) = (o.font.glyphs.as_arcs(), font.glyphs.as_arcs());
            same_data(o) && a.len() == b.len() && a.iter().zip(b).all(|(a, b)| Arc::ptr_eq(a, b) || Order::same(a, b))
        });
        let (order, map) = match kept {
            Some(o) => (Rc::clone(&o.order), Rc::clone(&o.map)),
            None => {
                let props = session.effective_props().ok()?;
                (Rc::new(Order::of(&font, &props, data.as_deref())), Rc::new(Charmap::new(&font)))
            }
        };
        let same_masters = old.filter(|o| o.has_row_of(&font));
        let space = match same_masters {
            Some(o) => o.space.clone(),
            None => (!font.axes.is_empty()).then(|| session.designspace().ok()).flatten(),
        };
        let Shared { weights, start, names, along, passing, scales } = match same_masters.filter(|o| o.is_row(beside, None)) {
            Some(o) => Shared::of(o),
            None => Shared::new(weights::of(&font, space.as_deref(), beside, None)),
        };
        let kerning = session.kern_index().ok();
        let finished = match old {
            Some(o) if Arc::ptr_eq(&o.font, &font) && same_data(o) => Rc::clone(&o.finished),
            Some(o) => Rc::new(Outcome { now: OnceCell::new(), before: o.finished.now.get().cloned() }),
            None => Rc::default(),
        };
        let facts = Facts { weights: weights.len() > 1 || !scales.is_empty() };
        Some(Rc::new(Doc {
            id,
            revision,
            includes,
            files,
            font,
            data,
            title,
            modified,
            can_undo,
            can_redo,
            weights,
            start,
            names,
            along,
            passing,
            scales,
            space,
            beside: beside.clone(),
            held: None,
            order,
            kerning,
            facts,
            map,
            finished,
            window: OnceCell::new(),
        }))
    }

    /// The font as its styles come out: a drawing that is left out of the interpolation gives way to what the others make
    /// there. Itself where nothing is left out. For what shows the finished font ([`super::store::View::finished`]), never for
    /// what one draws in or writes.
    pub(super) fn finished(self: &Rc<Doc>) -> Rc<Doc> {
        let Outcome { now, before } = &*self.finished;
        match now.get_or_init(|| Finished::of(&self.font, self.data.as_ref(), before.as_ref())).font() {
            Some(font) => {
                let there = self.on(Shared::of(self), &self.beside, self.held.as_ref());
                let itself = Outcome { now: OnceCell::from(Finished::itself(font)), before: None };
                Rc::new(Doc { font: Arc::clone(font), finished: Rc::new(itself), ..there })
            }
            None => Rc::clone(self),
        }
    }

    /// Whether the row of weights comes from the same masters, axes and styles as one of `font`.
    fn has_row_of(&self, font: &Font) -> bool {
        Arc::ptr_eq(&self.font.masters, &font.masters) && self.font.axes.shares(&font.axes) && Arc::ptr_eq(&self.font.instances, &font.instances)
    }

    /// The same font with its row of weights at `beside`: what a line reads that stands at another place on the axes than
    /// the window. All but the row is shared. The row, and where nothing changed since the whole, is that of one of `known`
    /// which stands there; else it is made.
    pub fn standing(self: &Rc<Doc>, beside: &Beside, known: &[Rc<Doc>]) -> Rc<Doc> {
        if self.is_row(beside, None) {
            return Rc::clone(self);
        }
        let there = known.iter().find(|doc| doc.id == self.id && doc.is_row(beside, None) && doc.has_row_of(&self.font));
        if let Some(there) = there.filter(|doc| doc.is_state_of(self)) {
            return Rc::clone(there);
        }
        let row = there.map_or_else(|| Shared::new(weights::of(&self.font, self.space.as_deref(), beside, None)), |doc| Shared::of(doc));
        Rc::new(self.on(row, beside, None))
    }

    /// The same font with the row `made`, which is one of it ([`Made::is_of`]).
    pub fn with(&self, made: &Made) -> Doc {
        self.on(made.row.clone(), &made.beside, made.held.as_ref())
    }

    /// The same font with another row of weights. All else is shared.
    fn on(&self, row: Shared, beside: &Beside, held: Option<&Held>) -> Doc {
        let Shared { weights, start, names, along, passing, scales } = row;
        Doc {
            id: self.id,
            revision: self.revision,
            includes: self.includes,
            files: self.files,
            font: Arc::clone(&self.font),
            data: self.data.clone(),
            title: self.title.clone(),
            modified: self.modified,
            can_undo: self.can_undo,
            can_redo: self.can_redo,
            facts: Facts { weights: weights.len() > 1 || !scales.is_empty() },
            weights,
            start,
            names,
            along,
            passing,
            scales,
            space: self.space.clone(),
            beside: beside.clone(),
            held: held.cloned(),
            order: Rc::clone(&self.order),
            kerning: self.kerning.clone(),
            map: Rc::clone(&self.map),
            finished: Rc::clone(&self.finished),
            window: self.window.clone(),
        }
    }

    /// What a row of this font is blended in ([`Made::new`]).
    pub fn space(&self) -> Option<Arc<Designspace>> {
        self.space.clone()
    }

    /// Whether its row stands at `beside` and has `held` in it.
    pub fn is_row(&self, beside: &Beside, held: Option<&Held>) -> bool {
        self.beside == *beside && self.held.as_ref() == held
    }

    /// Whether it is the font as `other` has it, whatever row of weights each has.
    pub fn is_state_of(&self, other: &Doc) -> bool {
        let state = |doc: &Doc| (doc.id, doc.revision, doc.includes, doc.files, doc.modified, doc.can_undo, doc.can_redo);
        state(self) == state(other) && Arc::ptr_eq(&self.font, &other.font) && self.title == other.title
    }

    /// Where the row stands that has a weight at `location`, a place on every axis in design units: on the further axes, and on
    /// its own where that weight lies between the others. `None` where the font has no such place: no axes, or others.
    pub fn stand_at(&self, location: &[f64], row: impl FnOnce(&Beside) -> Rc<Doc>) -> Option<(Beside, Rc<Doc>)> {
        let along = self.along.filter(|_| location.len() == self.font.axes.len() && location.iter().all(|v| v.is_finite()))?;
        let mut beside = self.beside(location);
        let there = row(&beside);
        let v = axes::design_value(location, along);
        if weights::between(&there.weights, v, along) {
            beside.insert(self.font.axes.get(along)?.tag.clone(), v);
        }
        Some((beside, there))
    }

    /// What stands for a font where none is open: no letters, no weights.
    pub fn none() -> Doc {
        let mut font = Font::new("");
        font.glyphs = Default::default();
        Doc {
            id: 0,
            revision: 0,
            includes: 0,
            files: 0,
            map: Rc::new(Charmap::new(&font)),
            font: Arc::new(font),
            data: None,
            title: String::new(),
            modified: false,
            can_undo: false,
            can_redo: false,
            weights: Rc::default(),
            start: 0,
            names: Rc::default(),
            along: None,
            passing: None,
            scales: Rc::default(),
            space: None,
            beside: Beside::default(),
            held: None,
            order: Rc::default(),
            kerning: None,
            facts: Facts::default(),
            finished: Rc::default(),
            window: OnceCell::new(),
        }
    }

    /// Where the row stands when it goes through `location`, a place on every axis.
    pub fn beside(&self, location: &[f64]) -> Beside {
        weights::beside(&self.font, self.along, location)
    }

    /// Where the row of weights stands on the other axes.
    pub fn stands(&self) -> &Beside {
        &self.beside
    }

    /// Whether the row of weights stands at the same place on the other axes as in `other`.
    pub fn stands_as(&self, other: &Doc) -> bool {
        self.beside == other.beside && self.held == other.held
    }

    /// Whether `weight` is the drawing the font starts from, which cannot go.
    pub fn is_origin(&self, weight: &Weight) -> bool {
        let origin = axes::origin(&self.font).or(self.font.masters.first());
        weight.drawn.is_some() && weight.drawn.as_deref() == origin.map(|m| m.id.as_str())
    }

    /// The letters of `text`: characters, and `/name` for a glyph without one. What the font lacks is left out.
    pub fn letters(&self, text: &str) -> Vec<Arc<str>> {
        let Ok((items, _)) = parse_prefix(&self.map, text, MAX_TEXT) else { return Vec::new() };
        items
            .iter()
            .filter_map(|item| match item {
                Item::Glyph { name, .. } => Some(Arc::from(&**name)),
                _ => None,
            })
            .filter(|n: &Arc<str>| self.font.glyph(n).is_some())
            .collect()
    }

    /// The items of `text`, at most `limit`: characters, `/name` for a glyph without one, and line breaks. A character the
    /// font lacks stays in as [`Item::Missing`].
    pub fn items(&self, text: &str, limit: usize) -> Vec<Item> {
        parse_prefix(&self.map, text, limit).map(|(items, _)| items).unwrap_or_default()
    }

    /// The letters by their characters, for what reads a text by itself.
    pub fn charmap(&self) -> &Charmap {
        &self.map
    }

    /// The letter for one character.
    pub fn letter(&self, c: char) -> Option<&Arc<str>> {
        self.map.glyph(c)
    }

    /// The character of `name`, or the name itself where the window's font has no such character, for one that shows
    /// nothing, and for a mark, which would sit on the word before it: how a letter is called in words.
    pub fn show(&self, name: &str) -> String {
        let code = self.order.entry(name).filter(|e| e.kind != Kind::Mark).and_then(|e| e.code).and_then(char::from_u32);
        code.filter(|c| !blank(u32::from(*c)) && self.writes(*c)).map_or_else(|| name.to_string(), |c| c.to_string())
    }

    /// Whether the window's font has `c`. Its Latin letters need no look.
    pub fn writes(&self, c: char) -> bool {
        u32::from(c) < 0x250 || self.window.get().is_none_or(|ctx| ctx.fonts_mut(|f| f.has_glyph(&font(size::TEXT), c)))
    }
}
