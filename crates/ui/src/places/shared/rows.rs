//! The font at any place on its axes ([`Rows::view`]), for everything in the window that stands at one.
//!
//! What is read of the font at a place goes through a [`Doc`] whose row of weights has that place in it. Such a row costs a
//! look at every style and master, so there is one store for the whole window: all lines at one optical size share a row
//! whatever their weight, and what is kept by the address of a row stays good from pass to pass.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_engine::interp::Designspace;

use super::doc::{Doc, Made};
use super::stand::{Stand, same};
use super::store::{Store, View};
use super::weights::{Beside, Held};

/// Most rows kept. A canvas has up to 40 lines, whose rows can have places of their own. Past it the one that was asked for
/// longest ago goes, so what a drag along an axis leaves behind goes before the row of a line that shows.
const MOST: usize = 128;

/// The rows of weights that something in the window stands in.
#[derive(Default)]
pub struct Rows {
    kept: RefCell<Kept>,
}

#[derive(Default)]
struct Kept {
    /// The font as it is now with each of these rows; the row asked for last at the end. A font from before is not held on to.
    docs: Vec<Rc<Doc>>,
    /// The rows themselves, which outlast a change of the letters.
    rows: Vec<Made>,
}

impl Rows {
    /// The font of `now` at the place `stand`, which is made one the font can show ([`Stand::fitted`]). The row always has that
    /// place in it. Where the masters do not blend there, the weight is made of none: its letters say so, and nothing can be
    /// written. `space` is asked only for a row that is not there yet. Of a font without masters the view is empty.
    pub fn view(&self, now: &Rc<Doc>, store: &Rc<Store>, stand: &Stand, space: impl Fn() -> Option<Arc<Designspace>>) -> View {
        let stand = stand.clone().fitted(&now.font);
        let beside = now.beside(stand.values());
        let of = |doc: Rc<Doc>, weight: usize| View { doc, weight, store: Rc::clone(store) };
        // Where another axis has the tag of the row's own, `beside` says nothing of either.
        let own = now.along.and_then(|along| now.font.axes.get(along));
        if !own.is_some_and(|axis| beside.contains_key(&axis.tag)) {
            let row = self.row(now, &beside, None, &space);
            if let Some(weight) = weight_at(&row, &stand) {
                return of(row, weight);
            }
        }
        let held = Held { place: stand.values().to_vec(), master: stand.master().map(str::to_string) };
        let row = self.row(now, &beside, Some(&held), &space);
        // Never another weight in its place: what is read and written would be of that one.
        let weight = weight_at(&row, &stand).unwrap_or(row.weights.len());
        of(row, weight)
    }

    /// The window read the font `now`: the rows of another one go, and so do the letters of this one as they were before. A row
    /// of masters from before may serve again, when a step is taken back.
    pub fn go_on(&self, now: &Rc<Doc>) {
        let kept = &mut *self.kept.borrow_mut();
        kept.docs.retain(|doc| doc.is_state_of(now));
        kept.rows.retain(|made| made.document() == now.id);
    }

    fn row(&self, now: &Rc<Doc>, beside: &Beside, held: Option<&Held>, space: &impl Fn() -> Option<Arc<Designspace>>) -> Rc<Doc> {
        if now.is_row(beside, held) {
            return Rc::clone(now);
        }
        let kept = &mut *self.kept.borrow_mut();
        kept.docs.retain(|doc| doc.is_state_of(now));
        if let Some(at) = kept.docs.iter().position(|doc| doc.is_row(beside, held)) {
            // Its row is as old as it is: both go to the end.
            let doc = kept.docs.remove(at);
            kept.docs.push(Rc::clone(&doc));
            last(&mut kept.rows, |made| made.is_of(now, beside, held));
            return doc;
        }
        if !last(&mut kept.rows, |made| made.is_of(now, beside, held)) {
            kept.rows.push(Made::new(now, beside, held, space().as_deref()));
            if kept.rows.len() > MOST {
                kept.rows.remove(0);
            }
        }
        let Some(made) = kept.rows.last() else { return Rc::clone(now) };
        let doc = Rc::new(now.with(made));
        kept.docs.push(Rc::clone(&doc));
        if kept.docs.len() > MOST {
            kept.docs.remove(0);
        }
        doc
    }
}

/// Puts the one of `rows` that `is` says to the end. `false` without one.
fn last(rows: &mut Vec<Made>, is: impl Fn(&Made) -> bool) -> bool {
    let Some(at) = rows.iter().position(is) else { return false };
    let made = rows.remove(at);
    rows.push(made);
    true
}

/// The place in the row of `doc` of the weight that stands at `stand`, drawn by its master where it has one.
fn weight_at(doc: &Doc, stand: &Stand) -> Option<usize> {
    doc.weights.iter().position(|weight| {
        let drawn = stand.master().is_none() || weight.drawn.as_deref() == stand.master();
        drawn && same(&weight.location, stand.values())
    })
}

#[cfg(test)]
mod tests;
