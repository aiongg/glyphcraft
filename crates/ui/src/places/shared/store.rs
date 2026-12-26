//! Letters at a weight: outline, width and sides, kept until the letter changes.
//!
//! A kept letter remembers the glyphs it was made of by address, so a change to one letter costs that letter and what
//! is made of it, at the weights in view, and nothing else.
//!
//! A drawn weight is read straight from its master. A weight between masters is interpolated by the engine, many
//! letters at once: [`View::get`] answers with what it has (the letter before the change, or an empty one) and notes
//! the wish; [`Store::fulfil`] works the wishes off after the pass, and the frame runs the pass again. A letter that was
//! asked for before and changed since is made ahead of the pass ([`Store::renew`]), and so are the letters of a weight one
//! holds as it moves along its axes: a drag, or an axis that runs by itself, lays out the window once in a frame.
//!
//! A letter with another form for a range of weights ([`switches_at`]) is made by the engine at a drawn weight in that
//! range too, so that every place shows the form a font has there. [`View::own`] gives the drawing of the master, for
//! what reads or sets its numbers.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use craft::behavior::kurbo::{BezPath, Rect, Shape as _};
use glyphcraft_engine::Session;
use glyphcraft_engine::cmd::stroke::shown_outline;
use glyphcraft_engine::interp_cache::{SessionInterpExt as _, parts_read, unblended};
use glyphcraft_model::alternates::switches_at;
use glyphcraft_model::{Axes, Font, Glyph, Master, axes, metric};
use glyphcraft_spacing::outline_sidebearings;

use super::doc::Doc;
use super::weights::Weight;

/// Most letters kept; past it the store starts afresh.
const MAX_KEPT: usize = 60_000;
/// Most letters interpolated in one go.
const BATCH: usize = 400;

/// Why a letter has no picture at a weight.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lacks {
    /// The drawings of this letter do not blend: the letter itself, or a part it is made of.
    Blend(Arc<str>),
    /// It has no drawing at a weight that is drawn.
    Drawing,
}

/// A letter at a weight.
#[derive(Debug)]
pub struct Drawn {
    /// Differs for every letter ever made: what kept meshes go by.
    pub id: u64,
    pub outline: BezPath,
    pub width: f64,
    /// The outline's box; `None` for an empty letter.
    pub bounds: Option<Rect>,
    /// The room left and right of the outline; `None` for an empty letter. In a slanted letter that is not where the box ends.
    pub sides: Option<(f64, f64)>,
    /// Why there is nothing to show, or less than the whole letter. An empty letter lacks nothing.
    pub lacks: Option<Lacks>,
}

impl Drawn {
    /// An upright letter with this outline, whatever font it comes from.
    pub fn new(outline: BezPath, width: f64) -> Drawn {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let bounds = (!outline.elements().is_empty()).then(|| outline.bounding_box()).filter(|b| b.is_finite());
        let sides = bounds.map(|b| (b.x0, width - b.x1));
        Drawn { id: NEXT.fetch_add(1, Ordering::Relaxed), outline, width, bounds, sides, lacks: None }
    }

    /// `glyph` as `master` draws it, for a font no place shows: nothing keeps it.
    pub fn of(font: &Font, glyph: &Glyph, master: &str) -> Drawn {
        let Some(layer) = glyph.layer(master) else {
            return Drawn::new(shown_outline(font, glyph, master).unwrap_or_default(), 0.0);
        };
        let drawn = Drawn::new(shown_outline(font, glyph, master).unwrap_or_default(), layer.width);
        // Measured as the commands that set a side measure it, along the italic angle.
        let sides = outline_sidebearings(font, glyph, layer, &drawn.outline).ok().flatten();
        Drawn { sides: sides.or(drawn.sides), ..drawn }
    }

    /// The room left of the outline.
    pub fn left(&self) -> f64 {
        self.sides.map_or(0.0, |(left, _)| left)
    }

    /// The room right of the outline.
    pub fn right(&self) -> f64 {
        self.sides.map_or(self.width, |(_, right)| right)
    }
}

/// A place on the axes, as a key.
type At = Vec<u64>;

/// What a weight stands for: its place on the axes, its drawing and the masters it blends. What a place remembers of the
/// weight one looks at is kept with it and holds while it is equal. The place in the row, [`View::weight`], does not do for
/// that: once the row stands elsewhere on a further axis, another weight has it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WeightKey {
    location: At,
    drawn: Option<String>,
    blend: Vec<(String, u64)>,
}

impl WeightKey {
    pub fn of(weight: &Weight) -> WeightKey {
        // 0 and -0 are one place.
        let bits = |v: f64| (v + 0.0).to_bits();
        WeightKey {
            location: weight.location.iter().map(|v| bits(*v)).collect(),
            drawn: weight.drawn.clone(),
            blend: weight.blend.iter().map(|(master, part)| (master.clone(), bits(*part))).collect(),
        }
    }
}

struct Kept {
    drawn: Rc<Drawn>,
    made_of: Parts,
    /// The masters it was read with, and the em its [`Drawn::id`] is measured in: what is worked out from a letter is kept
    /// by that id, so another em is another letter.
    masters: Arc<Vec<Master>>,
    em: f64,
    /// The axes: the place it is kept by is a list in their order.
    axes: Axes,
}

/// A letter to make at a place on the axes. At a drawn weight, `master` is what draws it when it cannot be made there.
#[derive(Clone, PartialEq)]
struct Wish {
    location: Vec<f64>,
    name: Arc<str>,
    master: Option<String>,
}

/// The kept letters of one document.
#[derive(Default)]
pub struct Store {
    kept: RefCell<HashMap<(At, Arc<str>), Kept>>,
    wishes: RefCell<Vec<Wish>>,
    /// The letters between masters that were asked for since the last [`Store::renew`].
    asked: RefCell<HashSet<(At, Arc<str>)>>,
    /// Those that were asked for between the two calls of [`Store::renew`] before that: what a whole pass asks for.
    earlier: RefCell<HashSet<(At, Arc<str>)>>,
    /// A letter that a pass could not show was made in the middle of it, by [`Store::follow`].
    missed: Cell<bool>,
    /// Where the weights one holds stood at the last [`Store::renew`], one for each slot.
    held: RefCell<Vec<Vec<f64>>>,
    empty: RefCell<Option<Rc<Drawn>>>,
    /// The letters of the finished font ([`View::finished`]), whose glyphs are others than those of the document.
    finished: OnceCell<Rc<Store>>,
    /// In that store the finished font; `None` in the store of a document.
    of: RefCell<Option<Arc<Font>>>,
}

impl Kept {
    /// Whether the letter is still as `font` has it.
    fn holds(&self, font: &Font) -> bool {
        let made = Arc::ptr_eq(&self.masters, &font.masters) && self.em == f64::from(font.units_per_em) && self.axes.shares(&font.axes);
        made && self.made_of.stand_in(font)
    }
}

fn key(weight: &Weight) -> At {
    key_at(&weight.location, weight.drawn.as_deref())
}

/// What a letter at `location` is kept by. One a master draws goes by its id too: a font without axes, and one with two
/// masters at one spot, tell them apart by nothing else.
fn key_at(location: &[f64], drawn: Option<&str>) -> At {
    location.iter().map(|v| v.to_bits()).chain(drawn.into_iter().flat_map(str::bytes).map(u64::from)).collect()
}

/// What a picture of a glyph was drawn from.
#[derive(Default)]
pub struct Parts {
    /// The glyph, then every glyph it is made of, in any of its layers, with the corners, caps and brushes on them.
    pub glyphs: Vec<Arc<Glyph>>,
    /// Those of them the font lacks.
    lacks: Vec<String>,
}

impl Parts {
    pub fn of(font: &Font, glyph: &Glyph) -> Parts {
        let mut parts = Parts::default();
        for name in parts_read(font, std::slice::from_ref(&glyph.name)) {
            match font.glyph(&name) {
                Some(part) => parts.glyphs.push(Arc::clone(part)),
                None => parts.lacks.push(name),
            }
        }
        parts
    }

    /// Whether all of it is in `font` as it was.
    pub fn stand_in(&self, font: &Font) -> bool {
        self.glyphs.iter().all(|g| font.glyph(&g.name).is_some_and(|now| Arc::ptr_eq(now, g))) && self.lacks.iter().all(|n| font.glyph(n).is_none())
    }
}

/// `glyph` as `master` has it, or what it lacks there.
fn own(font: &Font, glyph: &Glyph, master: &str) -> Drawn {
    let lacks = glyph.layer(master).is_none().then_some(Lacks::Drawing);
    Drawn { lacks, ..Drawn::of(font, glyph, master) }
}

/// Whether `glyph` has another form at the drawn weight `weight` than its master has.
fn switches(font: &Font, glyph: &Glyph, weight: &Weight) -> bool {
    weight.drawn.is_some() && !weight.location.is_empty() && switches_at(font, glyph, &weight.location)
}

/// Where a letter asked for at `location` is asked for once a held weight went from `from` to `to`; `None` when that does not
/// move it.
fn gone_on(location: &[f64], from: &[f64], to: &[f64]) -> Option<Vec<f64>> {
    if from.len() != location.len() || to.len() != location.len() {
        return None;
    }
    let there: Vec<f64> = location.iter().zip(from.iter().zip(to)).map(|(at, (from, to))| if at == from { *to } else { *at }).collect();
    (there != location).then_some(there)
}

impl Store {
    /// Makes the letters between masters that a pass will ask for before it does: those the last one asked for that changed
    /// since, and the same letters where a held weight stands now. `held` is where they stand, one place for each slot. What
    /// was asked for at the old value of an axis goes along on it, such as the letter at the ends of another axis.
    pub fn renew(&self, session: &mut Session, held: Vec<Vec<f64>>) {
        let asked = std::mem::take(&mut *self.asked.borrow_mut());
        if let Some(finished) = self.finished.get() {
            finished.renew(session, held.clone());
        }
        self.go_along(session, &asked, held);
        self.earlier.replace(asked);
    }

    /// The document is now as `doc` has it. Goes before [`Store::renew`], which makes the letters of the finished font too.
    pub fn read(&self, doc: &Rc<Doc>) {
        let Some(finished) = self.finished.get() else { return };
        // Nothing showed it in the last pass: whoever shows it next brings its font along.
        if finished.asked.borrow().is_empty() {
            return;
        }
        let there = doc.finished();
        if Rc::ptr_eq(&there, doc) {
            // Nothing is left out any more.
            finished.asked.take();
            finished.earlier.take();
        } else {
            finished.of.replace(Some(Arc::clone(&there.font)));
        }
    }

    /// The font whose letters it keeps.
    fn font(&self, session: &Session) -> Option<Arc<Font>> {
        let own = self.of.borrow().clone();
        own.or_else(|| session.doc().ok().map(|d| Arc::clone(&d.font)))
    }

    /// [`Store::renew`] for a held weight that moves in the middle of a pass: what is drawn after it finds its letters, and the
    /// pass need not run again.
    pub fn follow(&self, session: &mut Session, held: Vec<Vec<f64>>) {
        // They are made here with the others, but what asked for them has been drawn without them. Two places can each move
        // their weight in one pass.
        let missed = self.missed.get() || !self.wishes.borrow().is_empty();
        if let Some(finished) = self.finished.get() {
            finished.follow(session, held.clone());
        }
        let mut asked = self.asked.borrow().clone();
        asked.extend(self.earlier.borrow().iter().cloned());
        self.go_along(session, &asked, held);
        if missed {
            self.missed.set(true);
        }
    }

    fn go_along(&self, session: &mut Session, asked: &HashSet<(At, Arc<str>)>, held: Vec<Vec<f64>>) {
        let before = self.held.replace(held.clone());
        if asked.is_empty() {
            return;
        }
        let Some(font) = self.font(session) else { return };
        {
            let kept = self.kept.borrow();
            let mut wishes = self.wishes.borrow_mut();
            for key in asked {
                let (at, name) = key;
                let location: Vec<f64> = at.iter().copied().map(f64::from_bits).collect();
                for there in before.iter().zip(&held).filter_map(|(from, to)| gone_on(&location, from, to)) {
                    let key: (At, Arc<str>) = (there.iter().map(|v| v.to_bits()).collect(), Arc::clone(name));
                    let same = |i: usize, master: &[f64]| axes::design_value(master, i) == axes::design_value(&there, i);
                    // A drawn weight is read from its master.
                    let drawn = font.masters.iter().any(|m| (0..there.len()).all(|i| same(i, &m.location.in_order(&font.axes))));
                    if !drawn && !kept.get(&key).is_some_and(|k| k.holds(&font)) {
                        wishes.push(Wish { location: there, name: Arc::clone(name), master: None });
                    }
                }
                if kept.get(key).is_some_and(|k| !k.holds(&font)) {
                    wishes.push(Wish { location, name: Arc::clone(name), master: None });
                }
            }
        }
        self.make(session);
    }

    /// Makes the letters [`View::get`] could not answer. `true` when there were any: the pass is worth running again.
    pub fn fulfil(&self, session: &mut Session) -> bool {
        let finished = self.finished.get().is_some_and(|finished| finished.make(session));
        self.make(session) || finished
    }

    fn make(&self, session: &mut Session) -> bool {
        let missed = self.missed.take();
        let mut wishes = std::mem::take(&mut *self.wishes.borrow_mut());
        if wishes.is_empty() {
            return missed;
        }
        let Some(font) = self.font(session) else { return missed };
        wishes.sort_by(|a, b| {
            a.location
                .partial_cmp(&b.location)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.name.cmp(&b.name))
                .then_with(|| a.master.cmp(&b.master))
        });
        wishes.dedup();
        for same in wishes.chunk_by(|a, b| a.location == b.location) {
            let Some(Wish { location, .. }) = same.first() else { continue };
            for batch in same.chunks(BATCH) {
                let names: Vec<String> = batch.iter().map(|wish| wish.name.to_string()).collect();
                let view = session.location_drawings(location, &names).ok();
                // One letter that cannot be interpolated must not keep the others from showing.
                let alone = |session: &mut Session, name: &String| session.location_drawings(location, std::slice::from_ref(name)).ok();
                for (name, wish) in names.iter().zip(batch) {
                    let from = view.clone().or_else(|| alone(session, name));
                    self.keep(&font, wish, from.as_deref());
                }
            }
        }
        true
    }

    fn keep(&self, font: &Font, Wish { location, name, master }: &Wish, view: Option<&Font>) {
        let Some(glyph) = font.glyph(name) else { return };
        let made = view.and_then(|view| {
            let master = view.masters.first()?;
            let there = view.glyph(name)?;
            there.layer(&master.id)?;
            Some(Drawn::of(view, there, &master.id))
        });
        let made_of = Parts::of(font, glyph);
        let lacks = unblended(font, view, name).map(Lacks::Blend);
        let drawn = match master {
            Some(master) if made.is_none() || lacks.is_some() => own(font, glyph, master),
            _ => Drawn { lacks, ..made.unwrap_or_else(|| Drawn::new(BezPath::new(), 0.0)) },
        };
        let drawn = Rc::new(drawn);
        let at = key_at(location, master.as_deref());
        let mut kept = self.kept.borrow_mut();
        if kept.len() > MAX_KEPT {
            kept.clear();
        }
        kept.insert(
            (at, Arc::clone(name)),
            Kept { drawn, made_of, masters: Arc::clone(&font.masters), em: f64::from(font.units_per_em), axes: font.axes.clone() },
        );
    }

    fn get(&self, font: &Font, weight: &Weight, name: &str) -> Rc<Drawn> {
        let Some(glyph) = font.glyph(name) else { return self.nothing() };
        let short: Arc<str> = name.into();
        let at = (key(weight), short);
        let mut kept = self.kept.borrow_mut();
        let old = kept.get(&at);
        if weight.drawn.is_none() {
            self.asked.borrow_mut().insert(at.clone());
        }
        if let Some(old) = old.filter(|old| old.holds(font)) {
            return Rc::clone(&old.drawn);
        }
        let Some(master) = &weight.drawn else {
            self.wishes.borrow_mut().push(Wish { location: weight.location.clone(), name: Arc::clone(&at.1), master: None });
            return old.map_or_else(|| self.nothing(), |k| Rc::clone(&k.drawn));
        };
        if switches(font, glyph, weight) {
            let wish = Wish { location: weight.location.clone(), name: Arc::clone(&at.1), master: Some(master.clone()) };
            self.wishes.borrow_mut().push(wish);
            return old.map_or_else(|| Rc::new(own(font, glyph, master)), |k| Rc::clone(&k.drawn));
        }
        if kept.len() > MAX_KEPT {
            kept.clear();
        }
        let drawn = Rc::new(own(font, glyph, master));
        let made_of = Parts::of(font, glyph);
        kept.insert(
            at,
            Kept { drawn: Rc::clone(&drawn), made_of, masters: Arc::clone(&font.masters), em: f64::from(font.units_per_em), axes: font.axes.clone() },
        );
        drawn
    }

    /// Whether [`Store::get`] has the letter as the font has it now. One it does not have yet is made after the pass.
    fn ready(&self, font: &Font, weight: &Weight, name: &str) -> bool {
        let Some(glyph) = font.glyph(name) else { return true };
        (weight.drawn.is_some() && !switches(font, glyph, weight))
            || self.kept.borrow().get(&(key(weight), Arc::from(name))).is_some_and(|kept| kept.holds(font))
    }

    fn nothing(&self) -> Rc<Drawn> {
        Rc::clone(self.empty.borrow_mut().get_or_insert_with(|| Rc::new(Drawn::new(BezPath::new(), 0.0))))
    }
}

/// The font at one weight: how a place reads letters. Cheap to clone.
#[derive(Clone)]
pub struct View {
    pub doc: Rc<Doc>,
    /// The place of the weight in [`Doc::weights`].
    pub weight: usize,
    pub store: Rc<Store>,
}

impl View {
    pub fn weight(&self) -> Option<&Weight> {
        self.doc.weights.get(self.weight)
    }

    /// What the weight stands for, to remember something with.
    pub fn key(&self) -> WeightKey {
        self.weight().map(WeightKey::of).unwrap_or_default()
    }

    /// The same font at another weight.
    pub fn at(&self, weight: usize) -> View {
        View { weight, ..self.clone() }
    }

    /// The font as its styles come out, at the same weight ([`Doc::finished`]): for a proof, a preview or a sample. Without a
    /// drawing that is left out of the interpolation it is this view. One draws and writes in the other one.
    pub fn finished(&self) -> View {
        let doc = self.doc.finished();
        if Rc::ptr_eq(&doc, &self.doc) {
            return self.clone();
        }
        let store = self.store.finished.get_or_init(Rc::default);
        store.of.replace(Some(Arc::clone(&doc.font)));
        View { doc, weight: self.weight, store: Rc::clone(store) }
    }

    /// The letter `name`; an empty one when the font has no such glyph.
    pub fn get(&self, name: &str) -> Rc<Drawn> {
        match self.weight() {
            Some(weight) => self.store.get(&self.doc.font, weight, name),
            None => self.store.nothing(),
        }
    }

    /// [`View::shown_at`] at the weight of this view.
    pub fn shown(&self, name: &str) -> (Rc<Drawn>, Option<Arc<str>>) {
        self.weight().map_or_else(|| (self.store.nothing(), None), |weight| self.shown_at(weight, name))
    }

    /// Whether [`View::get`] gives the letter `name` as the font has it now, and not one from before or an empty one.
    pub fn ready(&self, name: &str) -> bool {
        self.weight().is_none_or(|weight| self.ready_at(weight, name))
    }

    /// The same of [`View::letter_at`].
    pub fn ready_at(&self, weight: &Weight, name: &str) -> bool {
        self.store.ready(&self.doc.font, weight, name)
    }

    /// Whether [`View::get`] gives the letter `name` in another form than the master of this weight has.
    pub fn switches(&self, name: &str) -> bool {
        let glyph = self.weight().zip(self.doc.font.glyph(name));
        glyph.is_some_and(|(weight, glyph)| switches(&self.doc.font, glyph, weight))
    }

    /// The letter `name` as the master of this weight has it: what a change of its sides or its width changes. As
    /// [`View::get`] at a weight between masters.
    pub fn own(&self, name: &str) -> Rc<Drawn> {
        let master = self.weight().and_then(|weight| weight.drawn.as_deref());
        match (master, self.doc.font.glyph(name)) {
            (Some(master), Some(glyph)) if self.switches(name) => Rc::new(own(&self.doc.font, glyph, master)),
            _ => self.get(name),
        }
    }

    /// The letter `name` at a place that need not stand in the row: between two weights, or at a drawing beside the row.
    pub fn letter_at(&self, weight: &Weight, name: &str) -> Rc<Drawn> {
        self.store.get(&self.doc.font, weight, name)
    }

    /// The letter `name` at `weight` as a line, a list or a sample shows it, and the glyph whose drawings do not blend where
    /// it has no picture there. It then stands as the nearest master has it, so that it keeps its room; who draws it draws
    /// it pale. Without a drawing in that master it is what [`View::letter_at`] gives.
    pub fn shown_at(&self, weight: &Weight, name: &str) -> (Rc<Drawn>, Option<Arc<str>>) {
        let letter = self.letter_at(weight, name);
        let part = if let Some(Lacks::Blend(part)) = &letter.lacks { Some(Arc::clone(part)) } else { None };
        let near = part.as_ref().and_then(|_| self.nearest_to(weight)).map(|near| self.letter_at(&near, name));
        (near.filter(|near| near.bounds.is_some()).unwrap_or(letter), part)
    }

    /// The place of the master nearest to `weight`: the weight of the row it is drawn at, or its own place beside the row.
    pub fn nearest_to(&self, weight: &Weight) -> Option<Weight> {
        let id = weight.nearest()?;
        if let Some(there) = self.doc.weights.iter().find(|w| w.drawn.as_deref() == Some(id)) {
            return Some(there.clone());
        }
        let font = &self.doc.font;
        let master = font.master(id).ok()?;
        Some(Weight {
            name: master.name.clone(),
            location: (0..font.axes.len()).map(|i| master.location.design(&font.axes, i)).collect(),
            drawn: Some(id.to_string()),
            blend: vec![(id.to_string(), 1.0)],
            ..weight.clone()
        })
    }

    /// The letter `name` as the master nearest to this weight has it, when that has something drawn.
    pub fn nearest(&self, name: &str) -> Option<Rc<Drawn>> {
        let near = self.nearest_to(self.weight()?)?;
        Some(self.letter_at(&near, name)).filter(|drawn| drawn.bounds.is_some())
    }

    /// The kerning between two letters that stand side by side, `left` being the left one. Letters read from right to
    /// left have the kerning of that direction.
    pub fn kern(&self, left: &str, right: &str) -> f64 {
        self.weight().map_or(0.0, |weight| self.kern_at(weight, left, right))
    }

    /// [`View::kern`] at a place that need not stand in the row.
    pub fn kern_at(&self, weight: &Weight, left: &str, right: &str) -> f64 {
        let Some(index) = &self.doc.kerning else { return 0.0 };
        let Some(reads) = self.doc.order.reads(left, right) else { return 0.0 };
        let of = |master: &str| index.lookup(reads.direction, master, reads.first, reads.second).ok().flatten().map_or(0.0, |a| a.value);
        weight.blended(of)
    }

    /// Font units per em, at least 1.
    pub fn em(&self) -> f64 {
        f64::from(self.doc.font.units_per_em.max(1))
    }

    /// A height of the font at this weight, in font units; without it `or` parts of the em.
    pub fn level(&self, kind: &str, or: f64) -> f64 {
        let font = &self.doc.font;
        let Some(weight) = self.weight() else { return or * self.em() };
        let of = |(id, part): &(String, f64)| font.master(id).ok().map(|m| font.metric_pos(m, kind, or * self.em()) * part);
        let sum: f64 = weight.blend.iter().filter_map(of).sum();
        if sum.is_finite() { sum } else { or * self.em() }
    }

    /// How high the small letters of the font are, or its capitals, in font units: more than 0.
    pub fn letter_height(&self, small: bool) -> f64 {
        let (kind, or) = if small { (metric::X_HEIGHT, 0.5) } else { (metric::CAP_HEIGHT, 0.7) };
        let high = self.level(kind, or);
        if high > 0.0 { high } else { or * self.em() }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use glyphcraft_engine::interp::InterpOptions;
    use glyphcraft_engine::interp::instance::instance_font;
    use glyphcraft_model::corner::CornerHint;
    use glyphcraft_model::{Component, GlyphTable, Layer, Shape};

    use super::*;
    use crate::places::shared::weights::Beside;
    use crate::places::testing::{font, masters, two_axes};

    /// The numbers beside a letter are those the commands set, at a drawing and between two.
    #[test]
    fn the_sides_of_a_slanted_letter_are_measured_along_its_angle() {
        let mut s = font();
        s.edit("slanted", |font| {
            for id in font.masters.iter().map(|m| m.id.clone()).collect::<Vec<_>>() {
                font.set_metric_pos(&id, metric::ITALIC_ANGLE, 20.0)?;
            }
            Ok(())
        })
        .unwrap();
        for master in masters(&s) {
            s.execute("spacing.setLeftSidebearing", &serde_json::json!({"glyphs": ["o"], "layer": master, "value": 40})).unwrap();
            s.execute("spacing.setRightSidebearing", &serde_json::json!({"glyphs": ["o"], "layer": master, "value": 30})).unwrap();
        }
        let doc = Doc::read_at(&mut s, None, &Beside::default()).unwrap();
        let store = Rc::new(Store::default());
        let between = doc.weights.iter().position(|w| w.drawn.is_none()).unwrap();
        for weight in [0, between] {
            let view = View { doc: Rc::clone(&doc), weight, store: Rc::clone(&store) };
            view.get("o");
            store.fulfil(&mut s);
            let letter = view.get("o");
            assert_eq!((letter.left().round(), letter.right().round()), (40.0, 30.0), "{}", doc.weights[weight].name);
            assert_ne!(letter.bounds.unwrap().x0.round(), 40.0, "the box of the picture reaches elsewhere");
        }
    }

    /// What a style takes from the masters is what its export takes, also where it states the parts itself.
    #[test]
    fn a_style_with_parts_of_its_own_has_the_heights_of_its_export() {
        let mut s = font();
        let ids = masters(&s);
        s.edit("parts of its own", |font| {
            font.set_metric_pos(&ids[0], metric::CAP_HEIGHT, 700.0)?;
            font.set_metric_pos(&ids[1], metric::CAP_HEIGHT, 900.0)?;
            for style in Arc::make_mut(&mut font.instances).iter_mut().filter(|style| style.name == "Medium") {
                style.manual_interpolation = true;
                style.interpolation = vec![(ids[0].clone(), 0.25), (ids[1].clone(), 0.75)];
            }
            Ok(())
        })
        .unwrap();
        let doc = Doc::read_at(&mut s, None, &Beside::default()).unwrap();
        let weight = doc.weights.iter().position(|w| w.drawn.is_none()).unwrap();
        let view = View { doc: Rc::clone(&doc), weight, store: Rc::default() };
        let style = doc.font.instances.iter().position(|style| style.name == "Medium").unwrap();
        let made = instance_font(&doc.font, style, &InterpOptions::default()).unwrap();
        let exported = made.metric_pos(&made.masters[0], metric::CAP_HEIGHT, 0.0);
        assert_eq!((view.level(metric::CAP_HEIGHT, 0.0), exported), (850.0, 850.0));
    }

    /// The window keeps its map of characters through edits; the Export flag is one of the things it is made of.
    #[test]
    fn a_character_follows_the_export_flag_of_its_glyphs() {
        let mut s = font();
        for name in ["a.old", "a.new"] {
            s.execute("glyph.newGlyph", &serde_json::json!({"name": name, "unicodes": [0xE000]})).unwrap();
        }
        let first = Doc::read(&mut s, None).unwrap();
        assert_eq!(first.letter('\u{e000}').map(|n| n.as_ref()), Some("a.new"), "the first in the order of the font");
        s.execute("glyph.setExport", &serde_json::json!({"glyphs": ["a.new"], "export": false})).unwrap();
        let then = Doc::read(&mut s, Some(&first)).unwrap();
        assert_eq!(then.letter('\u{e000}').map(|n| n.as_ref()), Some("a.old"));
    }

    /// Light has the first place in the row at every breadth.
    #[test]
    fn a_weight_has_another_key_at_another_stop_and_keeps_it_through_an_edit() {
        let mut s = two_axes();
        let key = |s: &mut Session, breadth: f64| {
            let doc = Doc::read_at(s, None, &Beside::from([("wdth".to_string(), breadth)])).unwrap();
            View { doc, weight: 0, store: Rc::default() }.key()
        };
        let [wide, narrow] = [100.0, 75.0].map(|breadth| key(&mut s, breadth));
        assert_ne!(wide, narrow);
        s.execute("spacing.setWidth", &serde_json::json!({"glyphs": ["n"], "value": 600})).unwrap();
        assert_eq!([100.0, 75.0].map(|breadth| key(&mut s, breadth)), [wide, narrow]);
    }

    /// A held weight that moves along an axis has its letters before the pass, and the letters of the other weights in the row
    /// go along. Where it comes to a drawing, nothing is made in the place of that.
    #[test]
    fn the_letters_of_a_weight_that_moves_are_made_before_the_pass() {
        let mut s = two_axes();
        let store = Rc::new(Store::default());
        let at = |s: &mut Session, breadth: f64| {
            let doc = Doc::read_at(s, None, &Beside::from([("wdth".to_string(), breadth)])).unwrap();
            let last = doc.weights.len() - 1;
            store.renew(s, vec![doc.weights[0].location.clone()]);
            [0, last].map(|weight| View { doc: Rc::clone(&doc), weight, store: Rc::clone(&store) })
        };
        for view in at(&mut s, 95.0) {
            assert!(!view.ready("n"), "nobody asked for it yet");
            view.get("n");
        }
        store.fulfil(&mut s);
        for breadth in [90.0, 85.0, 80.0] {
            for view in at(&mut s, breadth) {
                assert!(view.ready("n"), "{breadth}");
                assert!(view.get("n").width > 0.0);
            }
            assert!(!store.fulfil(&mut s), "{breadth}: the pass runs once");
        }
        let made = store.kept.borrow().len();
        at(&mut s, 75.0);
        assert_eq!(store.kept.borrow().len(), made, "the drawings are read from their masters");
    }

    /// The row of weights moves the held one after it drew itself, and the canvas is drawn after the row: it finds its letters,
    /// those the row does not show too. A letter that was missing before the move has the pass run again all the same.
    #[test]
    fn the_letters_of_a_weight_that_moves_in_a_pass_are_made_before_the_canvas_asks() {
        let mut s = two_axes();
        let store = Rc::new(Store::default());
        let at = |s: &mut Session, breadth: f64| {
            let doc = Doc::read_at(s, None, &Beside::from([("wdth".to_string(), breadth)])).unwrap();
            let held = vec![doc.weights[0].location.clone()];
            (View { doc, weight: 0, store: Rc::clone(&store) }, held)
        };
        let (mut row, held) = at(&mut s, 95.0);
        store.renew(&mut s, held);
        row.get("n");
        row.get("o");
        assert!(store.fulfil(&mut s), "nobody asked for them yet");
        for breadth in [90.0, 85.0, 80.0] {
            store.renew(&mut s, vec![row.doc.weights[0].location.clone()]);
            row.get("n");
            let (canvas, held) = at(&mut s, breadth);
            store.follow(&mut s, held);
            for name in ["n", "o"] {
                assert!(canvas.get(name).width > 0.0, "{breadth}: {name}");
            }
            assert!(!store.fulfil(&mut s), "{breadth}: the pass runs once");
            row = canvas;
        }
        row.get("h");
        let (_, held) = at(&mut s, 78.0);
        store.follow(&mut s, held);
        let (_, held) = at(&mut s, 76.0);
        store.follow(&mut s, held);
        assert!(store.fulfil(&mut s), "h was drawn before it was made, and the second move does not forget it");
        assert!(!store.fulfil(&mut s));
    }

    /// A kept picture goes once anything it was drawn from changes: a part, a corner on the letter, one on a part.
    #[test]
    fn a_kept_letter_goes_with_its_parts_and_their_corners() {
        let glyph = |name: &str, part: Option<&str>, corner: Option<&str>| {
            let mut layer = Layer::new("m", 500.0);
            layer.shapes = part.map(|part| Shape::Component(Component::new(part, 0.0, 0.0))).into_iter().collect();
            layer.info.hints = corner.map(|corner| CornerHint::new(corner, 0, 0).to_hint()).into_iter().collect();
            let mut glyph = Glyph::new(name);
            glyph.layers = vec![layer];
            Arc::new(glyph)
        };
        let glyphs = vec![
            glyph("letter", Some("part"), Some("_corner.letter")),
            glyph("part", None, Some("_corner.part")),
            glyph("_corner.letter", None, None),
            glyph("_corner.part", None, None),
            glyph("other", None, None),
            glyph("bare", Some("absent"), Some("_corner.absent")),
        ];
        let font = Font { glyphs: GlyphTable::from_glyphs(glyphs), ..Font::new("Parts") };
        let kept = Kept {
            drawn: Rc::new(Drawn::new(BezPath::new(), 0.0)),
            made_of: Parts::of(&font, font.glyph("letter").unwrap()),
            masters: Arc::clone(&font.masters),
            em: f64::from(font.units_per_em),
            axes: font.axes.clone(),
        };
        assert!(kept.holds(&font));
        let mut finer = font.clone();
        finer.units_per_em *= 2;
        assert!(!kept.holds(&finer), "what is measured in the em goes by the letter");
        for (name, holds) in [("letter", false), ("part", false), ("_corner.letter", false), ("_corner.part", false), ("other", true)] {
            let mut edited = font.clone();
            edited.glyph_mut(name).unwrap().layers[0].width += 10.0;
            assert_eq!(kept.holds(&edited), holds, "{name}");
        }
        let made_of = Parts::of(&font, font.glyph("bare").unwrap());
        let kept = Kept { made_of, ..kept };
        for (name, holds) in [("absent", false), ("_corner.absent", false), ("new", true)] {
            let mut edited = font.clone();
            edited.glyphs.push(Arc::unwrap_or_clone(glyph(name, None, None)));
            assert_eq!(kept.holds(&edited), holds, "{name} comes in");
        }
    }
}
