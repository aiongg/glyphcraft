//! Where the lines of a canvas stand on the axes of the font.
//!
//! Every line has a place of its own on every axis ([`At`]). The window reads the font with one row of weights ([`Doc`]), and
//! a line at another optical size, width or slant has a weight that this row lacks. So each line gets the font with the row at
//! its own place ([`Rows::view`]): all that is read of the line, its letters, sides, kerning and heights, is of that weight. The
//! window goes to the row of the line that comes into use ([`crate::places::PlaceCx::hold_view`]).

use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_model::{Font, Master, axes};

use super::texts::At;
use crate::places::PlaceCx;
use crate::places::shared::doc::Doc;
use crate::places::shared::store::View;
use crate::places::shared::weights::{APART, Beside, nearest_along};

/// Most rows kept: two for each of the 40 lines of a canvas, as one at a weight in passing takes two, and some for the strip.
const MOST: usize = 128;

/// The font with its row of weights at each place where a line stands.
#[derive(Default)]
pub struct Rows {
    docs: Vec<Rc<Doc>>,
}

impl Rows {
    /// The font at the weight of a line: the one that stands at its place, on every axis, else the one called so there. A place
    /// between the weights is one too. Beyond the last weight it is that one, and in a font without this place, such as one with
    /// other axes, the weight of the same name where the font starts from, else the one it starts from.
    pub fn view(&mut self, at: &At, cx: &mut PlaceCx<'_>) -> View {
        let window = Rc::clone(&cx.view.doc);
        let store = Rc::clone(&cx.view.store);
        let of = |doc: Rc<Doc>, weight: usize| View { doc, weight, store };
        let Some((beside, there)) = window.stand_at(&at.location, |beside| self.standing(beside, cx)) else {
            let home = self.standing(&Beside::default(), cx);
            let weight = at.find(&home.weights).unwrap_or(home.start);
            return of(home, weight);
        };
        if let Some(weight) = at.find(&there.weights) {
            return of(there, weight);
        }
        let there = if *there.stands() == beside { there } else { self.standing(&beside, cx) };
        let near = window.along.and_then(|along| nearest_along(&there.weights, axes::design_value(&at.location, along), along));
        let weight = near.unwrap_or(there.start);
        of(there, weight)
    }

    /// The font as it is now with its row at `beside`. The row is made once for each place.
    fn standing(&mut self, beside: &Beside, cx: &mut PlaceCx<'_>) -> Rc<Doc> {
        let doc = cx.standing(beside, &self.docs);
        match self.docs.iter_mut().find(|kept| kept.stands() == beside) {
            Some(kept) => *kept = Rc::clone(&doc),
            None => {
                if self.docs.len() >= MOST {
                    self.docs.remove(0);
                }
                self.docs.push(Rc::clone(&doc));
            }
        }
        doc
    }
}

/// Where a line at `at` stands once the masters or the axes went from those of `before` to those of `now`: a line at a master
/// goes with it, and one elsewhere keeps its place on the axes there still are. On a new axis it is where the font starts from.
/// `None` where nothing moves.
pub fn carried(at: &At, before: &Font, now: &Font) -> Option<At> {
    if at.location.len() != before.axes.len() {
        return None;
    }
    let place = |master: &Master, font: &Font| (0..font.axes.len()).map(|i| axes::design_value(&master.location, i)).collect::<Vec<f64>>();
    let here = |master: &&Master| {
        if before.axes.is_empty() {
            return before.master_name(master) == at.name;
        }
        place(master, before).iter().zip(&at.location).all(|(a, b)| (a - b).abs() < APART)
    };
    let master = before.masters.iter().find(here).and_then(|was| Some((was, now.master(&was.id).ok()?)));
    let new = match master {
        Some((was, master)) => {
            let called = before.master_name(was) == at.name;
            let name = if called { now.master_name(master).to_string() } else { at.name.clone() };
            At { name, location: place(master, now) }
        }
        None if Arc::ptr_eq(&before.axes, &now.axes) => return None,
        None => {
            let home = axes::origin(now).or(now.masters.first()).map(|origin| place(origin, now)).unwrap_or_default();
            let old = |tag: &str| before.axes.iter().position(|axis| axis.tag == tag).and_then(|i| at.location.get(i)).copied();
            let location = now.axes.iter().zip(home).map(|(axis, home)| old(&axis.tag).unwrap_or(home)).collect();
            At { name: at.name.clone(), location }
        }
    };
    (new != *at).then_some(new)
}
